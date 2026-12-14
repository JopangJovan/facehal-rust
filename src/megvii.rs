#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_void, CString};
use std::fs;
use std::path::PathBuf;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use crate::binder::{log_msg, ANDROID_LOG_ERROR, ANDROID_LOG_INFO, ANDROID_LOG_WARN};

const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type FnCreateHandle = unsafe extern "C" fn(*mut *mut c_void) -> c_int;
type FnInitHandle = unsafe extern "C" fn(*mut c_void, *const u8, usize, *const c_char) -> c_int;
type FnReleaseHandle = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSaveFeature = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    *mut u8,
    *mut c_int,
) -> c_int;
type FnCompare = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    c_int,
    c_int,
    c_int,
    c_int,
    *const u8,
    c_int,
    *mut f32,
) -> c_int;

struct MegviiApi {
    handle: *mut c_void,
    save_feature: Option<FnSaveFeature>,
    compare: Option<FnCompare>,
    release_handle: Option<FnReleaseHandle>,
}

unsafe impl Send for MegviiApi {}

static ENGINE: OnceLock<Mutex<MegviiEngine>> = OnceLock::new();

pub fn engine() -> &'static Mutex<MegviiEngine> {
    ENGINE.get_or_init(|| Mutex::new(MegviiEngine::init()))
}

pub struct MegviiEngine {
    api: Option<MegviiApi>,
    model_loaded: bool,
}

impl MegviiEngine {
    fn init() -> Self {
        unsafe {
            // Preload Megvii dependency chain globally
            for dep in [
                "/vendor/lib64/face/libmegface.so",
                "/vendor/lib64/face/libFaceDetectCA.so",
            ] {
                let c = CString::new(dep).unwrap();
                let _ = dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL);
            }

            let lib_path = CString::new("/vendor/lib64/face/libMegviiUnlock.so").unwrap();
            let lib = dlopen(lib_path.as_ptr(), RTLD_NOW | RTLD_GLOBAL);
            if lib.is_null() {
                log_msg(
                    ANDROID_LOG_WARN,
                    "libMegviiUnlock.so not found; face engine running in fallback mode",
                );
                return Self {
                    api: None,
                    model_loaded: false,
                };
            }

            let sym = |name: &str| -> *mut c_void {
                let cs = CString::new(name).unwrap();
                dlsym(lib, cs.as_ptr())
            };

            let create_p = sym("mg_unlock_create_handle");
            let init_p = sym("mg_unlock_init_handle");
            let save_p = sym("mg_unlock_save_feature");
            let cmp_p = sym("mg_unlock_compare");
            let rel_p = sym("mg_unlock_release_handle");

            let mut handle: *mut c_void = ptr::null_mut();
            let mut model_loaded = false;

            if !create_p.is_null() {
                let create_fn: FnCreateHandle = std::mem::transmute(create_p);
                if create_fn(&mut handle) == 0 && !handle.is_null() && !init_p.is_null() {
                    if let Ok(model_bytes) = fs::read("/vendor/etc/face/model_file") {
                        let init_fn: FnInitHandle = std::mem::transmute(init_p);
                        let cfg = CString::new("/vendor/etc/face").unwrap();
                        let rc = init_fn(handle, model_bytes.as_ptr(), model_bytes.len(), cfg.as_ptr());
                        if rc == 0 {
                            model_loaded = true;
                            log_msg(
                                ANDROID_LOG_INFO,
                                &format!(
                                    "Megvii Face++ initialized ({} byte model)",
                                    model_bytes.len()
                                ),
                            );
                        } else {
                            log_msg(
                                ANDROID_LOG_WARN,
                                &format!("mg_unlock_init_handle returned {}", rc),
                            );
                        }
                    } else {
                        log_msg(ANDROID_LOG_ERROR, "Missing /vendor/etc/face/model_file");
                    }
                }
            }

            Self {
                api: Some(MegviiApi {
                    handle,
                    save_feature: if save_p.is_null() { None } else { Some(std::mem::transmute(save_p)) },
                    compare: if cmp_p.is_null() { None } else { Some(std::mem::transmute(cmp_p)) },
                    release_handle: if rel_p.is_null() { None } else { Some(std::mem::transmute(rel_p)) },
                }),
                model_loaded,
            }
        }
    }

    pub fn is_ready(&self) -> bool {
        self.model_loaded && self.api.is_some()
    }

    fn user_dir(user_id: i32) -> PathBuf {
        PathBuf::from(format!("/data/vendor_de/{}/facehal-rust", user_id))
    }

    fn template_path(user_id: i32, face_id: i32) -> PathBuf {
        Self::user_dir(user_id).join(format!("face_{}.tpl", face_id))
    }

    pub fn list_enrollments(&self, user_id: i32) -> Vec<i32> {
        let mut ids = Vec::new();
        if let Ok(entries) = fs::read_dir(Self::user_dir(user_id)) {
            for e in entries.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    if let Some(rest) = name.strip_prefix("face_").and_then(|s| s.strip_suffix(".tpl")) {
                        if let Ok(id) = rest.parse::<i32>() {
                            ids.push(id);
                        }
                    }
                }
            }
        }
        ids.sort();
        ids
    }

    pub fn remove_enrollment(&self, user_id: i32, face_id: i32) {
        let _ = fs::remove_file(Self::template_path(user_id, face_id));
    }

    /// Extract a face feature template from an NV21 frame and persist it.
    pub fn enroll_frame(
        &self,
        user_id: i32,
        face_id: i32,
        nv21: &[u8],
        width: i32,
        height: i32,
        rotation: i32,
    ) -> Result<(), i32> {
        let Some(api) = &self.api else {
            return Err(-1);
        };
        let Some(save_fn) = api.save_feature else {
            return Err(-2);
        };
        if api.handle.is_null() || !self.model_loaded {
            return Err(-3);
        }

        let mut feature = vec![0u8; 65536];
        let mut feat_len: c_int = feature.len() as c_int;
        let rc = unsafe {
            save_fn(
                api.handle,
                nv21.as_ptr(),
                width,
                height,
                rotation,
                0,
                face_id,
                feature.as_mut_ptr(),
                &mut feat_len,
            )
        };
        if rc != 0 || feat_len <= 0 {
            return Err(rc);
        }
        feature.truncate(feat_len as usize);
        let dir = Self::user_dir(user_id);
        let _ = fs::create_dir_all(&dir);
        fs::write(Self::template_path(user_id, face_id), &feature).map_err(|_| -4)?;
        Ok(())
    }

    /// Compare an NV21 frame against all stored templates for `user_id`.
    /// Returns `Some(matching_face_id)` on match.
    pub fn authenticate_frame(
        &self,
        user_id: i32,
        nv21: &[u8],
        width: i32,
        height: i32,
        rotation: i32,
    ) -> Option<i32> {
        let api = self.api.as_ref()?;
        let cmp_fn = api.compare?;
        if api.handle.is_null() || !self.model_loaded {
            return None;
        }

        for face_id in self.list_enrollments(user_id) {
            if let Ok(tpl) = fs::read(Self::template_path(user_id, face_id)) {
                let mut score: f32 = 0.0;
                let rc = unsafe {
                    cmp_fn(
                        api.handle,
                        nv21.as_ptr(),
                        width,
                        height,
                        rotation,
                        0,
                        tpl.as_ptr(),
                        tpl.len() as c_int,
                        &mut score,
                    )
                };
                if rc == 0 && score >= 0.72 {
                    return Some(face_id);
                }
            }
        }
        None
    }
}
