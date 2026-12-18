#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use crate::binder::{log_msg, ANDROID_LOG_ERROR, ANDROID_LOG_INFO};

const STORE_PATH: &str = "/data/vendor_de/0/facedata";
const STORE_PATH_C: &[u8] = b"/data/vendor_de/0/facedata\0";
const MODEL_PATH_C: &[u8] = b"/vendor/etc/face/model_file\0";
const PANORAMA_PATH_C: &[u8] = b"/vendor/etc/face/panorama_mgb\0";
const EMPTY_C: &[u8] = b"\0";

const FEATURE_BUF_SIZE: usize = 10_000;
const FACE_DATA_BUF_SIZE: usize = 40_000;

const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

type FnInitMockTee = unsafe extern "C" fn(*const c_char);
type FnAddFeature = unsafe extern "C" fn(*const u8, *mut c_int) -> c_int;
type FnRemoveFeature = unsafe extern "C" fn(c_int) -> c_int;
type FnGetFeatureCount = unsafe extern "C" fn() -> c_int;
type FnInitDefaultConfig = unsafe extern "C" fn(*mut u8, u32, u32, u32, u32);
type FnMgInitHandle = unsafe extern "C" fn(*mut *mut c_void, *const c_char) -> c_int;
type FnMgSetConfigInternal = unsafe extern "C" fn(*mut c_void, *const u8) -> c_int;
type FnMgInitAllWithPath =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_char) -> c_int;
type FnMgPrepare = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnMgReset = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnMgCompare = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    *mut c_int,
) -> c_int;
type FnMgSaveFeature = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    c_int,
    c_int,
    c_int,
    c_int,
    *mut u8,
    *mut u8,
) -> c_int;

struct MegviiApi {
    handle: *mut c_void,
    mg_prepare: FnMgPrepare,
    mg_reset: FnMgReset,
    mg_compare: FnMgCompare,
    mg_save_feature: FnMgSaveFeature,
    ca_add_feature: FnAddFeature,
    ca_remove_feature: FnRemoveFeature,
    ca_get_feature_count: FnGetFeatureCount,
}

unsafe impl Send for MegviiApi {}

static ENGINE: OnceLock<Mutex<MegviiEngine>> = OnceLock::new();

pub fn engine() -> &'static Mutex<MegviiEngine> {
    ENGINE.get_or_init(|| Mutex::new(MegviiEngine::init()))
}

fn load_so_any(paths: &[&str]) -> Result<*mut c_void, String> {
    let mut last_err = String::new();
    for p in paths {
        let cs = CString::new(*p).unwrap();
        let h = unsafe { dlopen(cs.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
        if !h.is_null() {
            return Ok(h);
        }
        let err = unsafe {
            let ep = dlerror();
            if ep.is_null() { "unknown".to_string() } else { CStr::from_ptr(ep).to_string_lossy().into_owned() }
        };
        last_err = format!("dlopen({}) failed: {}", p, err);
    }
    Err(last_err)
}

unsafe fn sym(h: *mut c_void, name: &str) -> Result<*mut c_void, String> {
    let cs = CString::new(name).unwrap();
    let p = dlsym(h, cs.as_ptr());
    if p.is_null() {
        Err(format!("dlsym({}) failed", name))
    } else {
        Ok(p)
    }
}

unsafe fn vtable_fn<T>(base: *const u8, offset: usize) -> T {
    let fn_ptr = *(base.add(offset) as *const *const c_void);
    std::mem::transmute_copy(&fn_ptr)
}

pub struct MegviiEngine {
    api: Option<MegviiApi>,
    last_face_id: i32,
}

impl MegviiEngine {
    fn init() -> Self {
        let _ = fs::create_dir_all(STORE_PATH);
        let init_res = (|| -> Result<MegviiApi, String> {
            let _h_meg = load_so_any(&[
                "/vendor/lib64/face/libmegface.so",
                "/system_ext/lib64/face/libmegface.so",
            ])?;
            let h_ca = load_so_any(&[
                "/vendor/lib64/face/libFaceDetectCA.so",
                "/system_ext/lib64/face/libFaceDetectCA.so",
            ])?;
            let h_unlock = load_so_any(&[
                "/vendor/lib64/face/libMegviiUnlock.so",
                "/system_ext/lib64/face/libMegviiUnlock.so",
            ])?;

            unsafe {
                let ca_init_tee: FnInitMockTee = std::mem::transmute(sym(h_ca, "initMockTeeHandler")?);
                let ca_face_compare = sym(h_ca, "FaceCompare")?;
                let ca_add_feature: FnAddFeature = std::mem::transmute(sym(h_ca, "addFeature")?);
                let ca_remove_feature: FnRemoveFeature = std::mem::transmute(sym(h_ca, "removeFeature")?);
                let ca_get_feature_count: FnGetFeatureCount = std::mem::transmute(sym(h_ca, "getFeatureCount")?);

                let fn_init_cfg: FnInitDefaultConfig =
                    std::mem::transmute(sym(h_unlock, "_mg_face_unlock_init_default_config")?);
                let mg_unlock_base = sym(h_unlock, "mg_unlock")? as *const u8;
                let mg_internal_base = sym(h_unlock, "mg_unlock_internal")? as *const u8;

                let mg_init_handle: FnMgInitHandle = vtable_fn(mg_unlock_base, 0x00);
                let mg_init_all_path: FnMgInitAllWithPath = vtable_fn(mg_unlock_base, 0x10);
                let mg_prepare: FnMgPrepare = vtable_fn(mg_unlock_base, 0x48);
                let mg_reset: FnMgReset = vtable_fn(mg_unlock_base, 0x50);
                let mg_compare: FnMgCompare = vtable_fn(mg_unlock_base, 0x58);
                let mg_save_feature: FnMgSaveFeature = vtable_fn(mg_unlock_base, 0x60);
                let mg_set_cfg_internal: FnMgSetConfigInternal = vtable_fn(mg_internal_base, 0x08);

                ca_init_tee(STORE_PATH_C.as_ptr() as *const c_char);

                let mut handle: *mut c_void = ptr::null_mut();
                let r = mg_init_handle(&mut handle, STORE_PATH_C.as_ptr() as *const c_char);
                if r != 0 || handle.is_null() {
                    return Err(format!("mg_init_handle failed ret={}", r));
                }

                let mut cfg = [0u8; 0xe0];
                fn_init_cfg(cfg.as_mut_ptr(), 0xe0, 2, 0, 70);
                *(cfg.as_mut_ptr().add(0x50) as *mut *mut c_void) = ca_face_compare;
                let _ = mg_set_cfg_internal(handle, cfg.as_ptr());

                let rm = mg_init_all_path(
                    handle,
                    MODEL_PATH_C.as_ptr() as *const c_char,
                    PANORAMA_PATH_C.as_ptr() as *const c_char,
                    EMPTY_C.as_ptr() as *const c_char,
                );
                if rm != 0 {
                    return Err(format!("mg_init_all_with_path failed ret={}", rm));
                }

                let cnt = ca_get_feature_count();
                log_msg(
                    ANDROID_LOG_INFO,
                    &format!("Megvii Face++ initialized cleanly (enrolled={})", cnt),
                );
                Ok(MegviiApi {
                    handle,
                    mg_prepare,
                    mg_reset,
                    mg_compare,
                    mg_save_feature,
                    ca_add_feature,
                    ca_remove_feature,
                    ca_get_feature_count,
                })
            }
        })();

        match init_res {
            Ok(api) => Self { api: Some(api), last_face_id: 1 },
            Err(e) => {
                log_msg(ANDROID_LOG_ERROR, &format!("Megvii init error: {}", e));
                Self { api: None, last_face_id: 1 }
            }
        }
    }

    pub fn prepare(&self) {
        if let Some(api) = &self.api {
            unsafe {
                let _ = (api.mg_reset)(api.handle);
                let _ = (api.mg_prepare)(api.handle);
            }
        }
    }

    pub fn reset(&self) {
        if let Some(api) = &self.api {
            unsafe {
                let _ = (api.mg_reset)(api.handle);
            }
        }
    }

    pub fn list_enrollments(&self, _user_id: i32) -> Vec<i32> {
        if let Some(api) = &self.api {
            let cnt = unsafe { (api.ca_get_feature_count)() };
            if cnt > 0 {
                return vec![self.last_face_id.max(1)];
            }
        }
        if fs::metadata(format!("{}/feature", STORE_PATH)).map(|m| m.len() > 0).unwrap_or(false) {
            return vec![1];
        }
        Vec::new()
    }

    pub fn remove_enrollment(&self, _user_id: i32, face_id: i32) {
        if let Some(api) = &self.api {
            unsafe { let _ = (api.ca_remove_feature)(face_id); }
        }
        let _ = fs::remove_file(format!("{}/feature", STORE_PATH));
    }

    pub fn enroll_frame(
        &mut self,
        _user_id: i32,
        nv21: &[u8],
        width: i32,
        height: i32,
        rotation: i32,
    ) -> Result<i32, i32> {
        let api = self.api.as_ref().ok_or(-1)?;
        let mut feature = vec![0u8; FEATURE_BUF_SIZE];
        let mut face_data = vec![0u8; FACE_DATA_BUF_SIZE];
        let ret = unsafe {
            (api.mg_save_feature)(
                api.handle,
                nv21.as_ptr(),
                width,
                height,
                rotation,
                -1,
                feature.as_mut_ptr(),
                face_data.as_mut_ptr(),
            )
        };
        if ret == 0 {
            let mut fid: c_int = 0;
            let r_add = unsafe { (api.ca_add_feature)(feature.as_ptr(), &mut fid) };
            unsafe { let _ = (api.mg_reset)(api.handle); }
            if r_add == 0 {
                let final_id = if fid > 0 { fid } else { 1 };
                self.last_face_id = final_id;
                log_msg(ANDROID_LOG_INFO, &format!("Face enrolled! face_id={}", final_id));
                Ok(final_id)
            } else {
                Err(r_add)
            }
        } else {
            Err(ret)
        }
    }

    pub fn authenticate_frame(
        &self,
        _user_id: i32,
        nv21: &[u8],
        width: i32,
        height: i32,
        rotation: i32,
    ) -> Option<i32> {
        let api = self.api.as_ref()?;
        let mut scores = [0i32; 20];
        let ret = unsafe {
            (api.mg_compare)(
                api.handle,
                nv21.as_ptr(),
                width,
                height,
                rotation,
                -1,
                -1,
                scores.as_mut_ptr(),
            )
        };
        if ret == 0 {
            unsafe { let _ = (api.mg_reset)(api.handle); }
            log_msg(ANDROID_LOG_INFO, &format!("Face auth MATCH! scores={:?}", &scores[..3]));
            Some(self.last_face_id.max(1))
        } else {
            None
        }
    }
}
