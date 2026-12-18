#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use crate::binder::{log_msg, NativeHandleBuf, ANDROID_LOG_INFO, ANDROID_LOG_WARN};

pub const CAM_WIDTH: i32 = 640;
pub const CAM_HEIGHT: i32 = 480;
const AIMAGE_FORMAT_YUV_420_888: i32 = 0x23;
const ACAMERA_LENS_FACING: u32 = 0x0008_0005;
const ACAMERA_LENS_FACING_FRONT: u8 = 0;
const TEMPLATE_PREVIEW: c_int = 1;
const RTLD_NOW: c_int = 2;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[repr(C)] struct ACameraManager { _u: [u8; 0] }
#[repr(C)] struct ACameraDevice { _u: [u8; 0] }
#[repr(C)] struct ACameraMetadata { _u: [u8; 0] }
#[repr(C)] struct ACameraCaptureSession { _u: [u8; 0] }
#[repr(C)] struct ACaptureRequest { _u: [u8; 0] }
#[repr(C)] struct ACameraOutputTarget { _u: [u8; 0] }
#[repr(C)] struct ACaptureSessionOutput { _u: [u8; 0] }
#[repr(C)] struct ACaptureSessionOutputContainer { _u: [u8; 0] }
#[repr(C)] struct AImageReader { _u: [u8; 0] }
#[repr(C)] struct AImage { _u: [u8; 0] }

#[repr(C)]
struct ACameraIdList {
    num_cameras: c_int,
    camera_ids: *mut *const c_char,
}

#[repr(C)]
struct ACameraMetadata_const_entry {
    tag: u32,
    typ: u8,
    count: u32,
    data: *const u8,
}

#[repr(C)]
struct ACameraDevice_StateCallbacks {
    context: *mut c_void,
    on_disconnected: Option<unsafe extern "C" fn(*mut c_void, *mut ACameraDevice)>,
    on_error: Option<unsafe extern "C" fn(*mut c_void, *mut ACameraDevice, c_int)>,
}

#[repr(C)]
struct ACameraCaptureSession_stateCallbacks {
    context: *mut c_void,
    on_closed: Option<unsafe extern "C" fn(*mut c_void, *mut ACameraCaptureSession)>,
    on_ready: Option<unsafe extern "C" fn(*mut c_void, *mut ACameraCaptureSession)>,
    on_active: Option<unsafe extern "C" fn(*mut c_void, *mut ACameraCaptureSession)>,
}

#[repr(C)]
struct AImageReader_ImageListener {
    context: *mut c_void,
    on_image_available: Option<unsafe extern "C" fn(*mut c_void, *mut AImageReader)>,
}

/// Vendor-namespace Camera2 NDK API (`libcamera2ndk_vendor.so` + LLNDK `libmediandk.so`).
/// Accepts `const native_handle_t*` directly for both `AImageReader_getWindowNativeHandle`
/// and `ISession::enroll(..., previewSurface)`!
struct CamApi {
    mgr_create: unsafe extern "C" fn() -> *mut ACameraManager,
    mgr_delete: unsafe extern "C" fn(*mut ACameraManager),
    mgr_get_ids: unsafe extern "C" fn(*mut ACameraManager, *mut *mut ACameraIdList) -> c_int,
    mgr_del_ids: unsafe extern "C" fn(*mut ACameraIdList),
    mgr_get_chars: unsafe extern "C" fn(*mut ACameraManager, *const c_char, *mut *mut ACameraMetadata) -> c_int,
    meta_get_entry: unsafe extern "C" fn(*const ACameraMetadata, u32, *mut ACameraMetadata_const_entry) -> c_int,
    meta_free: unsafe extern "C" fn(*mut ACameraMetadata),
    mgr_open: unsafe extern "C" fn(*mut ACameraManager, *const c_char, *mut ACameraDevice_StateCallbacks, *mut *mut ACameraDevice) -> c_int,
    dev_close: unsafe extern "C" fn(*mut ACameraDevice) -> c_int,
    dev_create_req: unsafe extern "C" fn(*const ACameraDevice, c_int, *mut *mut ACaptureRequest) -> c_int,
    req_free: unsafe extern "C" fn(*mut ACaptureRequest),
    target_create: unsafe extern "C" fn(*const c_void, *mut *mut ACameraOutputTarget) -> c_int,
    target_free: unsafe extern "C" fn(*mut ACameraOutputTarget),
    req_add_target: unsafe extern "C" fn(*mut ACaptureRequest, *const ACameraOutputTarget) -> c_int,
    cont_create: unsafe extern "C" fn(*mut *mut ACaptureSessionOutputContainer) -> c_int,
    cont_free: unsafe extern "C" fn(*mut ACaptureSessionOutputContainer),
    out_create: unsafe extern "C" fn(*const c_void, *mut *mut ACaptureSessionOutput) -> c_int,
    out_free: unsafe extern "C" fn(*mut ACaptureSessionOutput),
    cont_add: unsafe extern "C" fn(*mut ACaptureSessionOutputContainer, *const ACaptureSessionOutput) -> c_int,
    dev_create_sess: unsafe extern "C" fn(*mut ACameraDevice, *const ACaptureSessionOutputContainer, *const ACameraCaptureSession_stateCallbacks, *mut *mut ACameraCaptureSession) -> c_int,
    sess_repeat: unsafe extern "C" fn(*mut ACameraCaptureSession, *mut c_void, c_int, *mut *mut ACaptureRequest, *mut c_int) -> c_int,
    sess_stop: unsafe extern "C" fn(*mut ACameraCaptureSession) -> c_int,
    sess_close: unsafe extern "C" fn(*mut ACameraCaptureSession),

    ir_new: unsafe extern "C" fn(i32, i32, i32, i32, *mut *mut AImageReader) -> c_int,
    ir_delete: unsafe extern "C" fn(*mut AImageReader),
    ir_get_nh: unsafe extern "C" fn(*mut AImageReader, *mut *mut c_void) -> c_int,
    ir_set_listener: unsafe extern "C" fn(*mut AImageReader, *mut AImageReader_ImageListener) -> c_int,
    ir_acquire: unsafe extern "C" fn(*mut AImageReader, *mut *mut AImage) -> c_int,
    img_delete: unsafe extern "C" fn(*mut AImage),
    img_plane_data: unsafe extern "C" fn(*const AImage, c_int, *mut *mut u8, *mut c_int) -> c_int,
    img_plane_rstride: unsafe extern "C" fn(*const AImage, c_int, *mut i32) -> c_int,
    img_plane_pstride: unsafe extern "C" fn(*const AImage, c_int, *mut i32) -> c_int,
}

unsafe impl Send for CamApi {}
unsafe impl Sync for CamApi {}

static CAM_API: OnceLock<Option<CamApi>> = OnceLock::new();

fn cam_api() -> Option<&'static CamApi> {
    CAM_API.get_or_init(|| unsafe {
        let open_any = |paths: &[&str]| -> *mut c_void {
            for p in paths {
                let cs = CString::new(*p).unwrap();
                let h = dlopen(cs.as_ptr(), RTLD_NOW);
                if !h.is_null() {
                    return h;
                }
            }
            ptr::null_mut()
        };
        let cam = open_any(&["libcamera2ndk_vendor.so", "/vendor/lib64/libcamera2ndk_vendor.so"]);
        let med = open_any(&["libmediandk.so"]);
        if cam.is_null() || med.is_null() {
            log_msg(ANDROID_LOG_WARN, "Failed to dlopen libcamera2ndk_vendor.so / libmediandk.so");
            return None;
        }
        macro_rules! load {
            ($lib:expr, $name:expr) => {{
                let cs = CString::new($name).unwrap();
                let p = dlsym($lib, cs.as_ptr());
                if p.is_null() {
                    log_msg(ANDROID_LOG_WARN, &format!("Missing camera symbol: {}", $name));
                    return None;
                }
                std::mem::transmute(p)
            }};
        }
        Some(CamApi {
            mgr_create: load!(cam, "ACameraManager_create"),
            mgr_delete: load!(cam, "ACameraManager_delete"),
            mgr_get_ids: load!(cam, "ACameraManager_getCameraIdList"),
            mgr_del_ids: load!(cam, "ACameraManager_deleteCameraIdList"),
            mgr_get_chars: load!(cam, "ACameraManager_getCameraCharacteristics"),
            meta_get_entry: load!(cam, "ACameraMetadata_getConstEntry"),
            meta_free: load!(cam, "ACameraMetadata_free"),
            mgr_open: load!(cam, "ACameraManager_openCamera"),
            dev_close: load!(cam, "ACameraDevice_close"),
            dev_create_req: load!(cam, "ACameraDevice_createCaptureRequest"),
            req_free: load!(cam, "ACaptureRequest_free"),
            target_create: load!(cam, "ACameraOutputTarget_create"),
            target_free: load!(cam, "ACameraOutputTarget_free"),
            req_add_target: load!(cam, "ACaptureRequest_addTarget"),
            cont_create: load!(cam, "ACaptureSessionOutputContainer_create"),
            cont_free: load!(cam, "ACaptureSessionOutputContainer_free"),
            out_create: load!(cam, "ACaptureSessionOutput_create"),
            out_free: load!(cam, "ACaptureSessionOutput_free"),
            cont_add: load!(cam, "ACaptureSessionOutputContainer_add"),
            dev_create_sess: load!(cam, "ACameraDevice_createCaptureSession"),
            sess_repeat: load!(cam, "ACameraCaptureSession_setRepeatingRequest"),
            sess_stop: load!(cam, "ACameraCaptureSession_stopRepeating"),
            sess_close: load!(cam, "ACameraCaptureSession_close"),
            ir_new: load!(med, "AImageReader_new"),
            ir_delete: load!(med, "AImageReader_delete"),
            ir_get_nh: load!(med, "AImageReader_getWindowNativeHandle"),
            ir_set_listener: load!(med, "AImageReader_setImageListener"),
            ir_acquire: load!(med, "AImageReader_acquireLatestImage"),
            img_delete: load!(med, "AImage_delete"),
            img_plane_data: load!(med, "AImage_getPlaneData"),
            img_plane_rstride: load!(med, "AImage_getPlaneRowStride"),
            img_plane_pstride: load!(med, "AImage_getPlanePixelStride"),
        })
    }).as_ref()
}

struct FrameSlot {
    latest: Mutex<Option<Vec<u8>>>,
    cv: Condvar,
}

unsafe extern "C" fn on_image_cb(ctx: *mut c_void, reader: *mut AImageReader) {
    let Some(api) = cam_api() else { return };
    let slot = &*(ctx as *const FrameSlot);
    let mut img: *mut AImage = ptr::null_mut();
    if (api.ir_acquire)(reader, &mut img) != 0 || img.is_null() {
        return;
    }

    let w = CAM_WIDTH as usize;
    let h = CAM_HEIGHT as usize;
    let mut nv21 = vec![0u8; w * h * 3 / 2];

    let (mut y_ptr, mut y_len, mut y_stride) = (ptr::null_mut(), 0, 0);
    let (mut u_ptr, mut u_len, mut u_stride, mut u_pstride) = (ptr::null_mut(), 0, 0, 1);
    let (mut v_ptr, mut v_len, mut v_stride, mut v_pstride) = (ptr::null_mut(), 0, 0, 1);

    let ok = (api.img_plane_data)(img, 0, &mut y_ptr, &mut y_len) == 0
        && (api.img_plane_rstride)(img, 0, &mut y_stride) == 0
        && (api.img_plane_data)(img, 1, &mut u_ptr, &mut u_len) == 0
        && (api.img_plane_rstride)(img, 1, &mut u_stride) == 0
        && (api.img_plane_pstride)(img, 1, &mut u_pstride) == 0
        && (api.img_plane_data)(img, 2, &mut v_ptr, &mut v_len) == 0
        && (api.img_plane_rstride)(img, 2, &mut v_stride) == 0
        && (api.img_plane_pstride)(img, 2, &mut v_pstride) == 0;

    if ok && !y_ptr.is_null() && !u_ptr.is_null() && !v_ptr.is_null() {
        let y_s = y_stride as usize;
        for row in 0..h {
            let src = std::slice::from_raw_parts(y_ptr.add(row * y_s), w);
            nv21[row * w..(row + 1) * w].copy_from_slice(src);
        }
        let uv_off = w * h;
        let u_s = u_stride as usize;
        let v_s = v_stride as usize;
        let u_ps = u_pstride.max(1) as usize;
        let v_ps = v_pstride.max(1) as usize;
        for row in 0..(h / 2) {
            for col in 0..(w / 2) {
                let dst = uv_off + row * w + col * 2;
                nv21[dst] = *v_ptr.add(row * v_s + col * v_ps);
                nv21[dst + 1] = *u_ptr.add(row * u_s + col * u_ps);
            }
        }
        if let Ok(mut g) = slot.latest.lock() {
            *g = Some(nv21);
            slot.cv.notify_all();
        }
    }
    (api.img_delete)(img);
}

/// Capture front-camera NV21 frames via vendor Camera2 NDK, optionally rendering live preview
/// directly onto `preview_nh` (`native_handle_t*` from `ISession::enroll`).
pub fn run_front_camera_loop<F>(
    cancel: &Arc<AtomicBool>,
    timeout: Duration,
    preview_nh: Option<&NativeHandleBuf>,
    mut on_frame: F,
) -> bool
where
    F: FnMut(&[u8], i32, i32, i32) -> bool,
{
    let Some(api) = cam_api() else {
        return false;
    };
    unsafe {
        let mgr = (api.mgr_create)();
        if mgr.is_null() {
            return false;
        }

        let mut id_list: *mut ACameraIdList = ptr::null_mut();
        let mut front_id: Option<String> = None;
        if (api.mgr_get_ids)(mgr, &mut id_list) == 0 && !id_list.is_null() {
            let ids = std::slice::from_raw_parts((*id_list).camera_ids, (*id_list).num_cameras as usize);
            for &id_ptr in ids {
                let mut meta: *mut ACameraMetadata = ptr::null_mut();
                if (api.mgr_get_chars)(mgr, id_ptr, &mut meta) == 0 && !meta.is_null() {
                    let mut entry = ACameraMetadata_const_entry { tag: 0, typ: 0, count: 0, data: ptr::null() };
                    if (api.meta_get_entry)(meta, ACAMERA_LENS_FACING, &mut entry) == 0
                        && !entry.data.is_null()
                        && *entry.data == ACAMERA_LENS_FACING_FRONT
                    {
                        front_id = Some(CStr::from_ptr(id_ptr).to_string_lossy().into_owned());
                    }
                    (api.meta_free)(meta);
                }
                if front_id.is_some() { break; }
            }
            (api.mgr_del_ids)(id_list);
        }

        let Some(cam_id_str) = front_id else {
            log_msg(ANDROID_LOG_WARN, "No front-facing camera found");
            (api.mgr_delete)(mgr);
            return false;
        };

        let mut reader: *mut AImageReader = ptr::null_mut();
        if (api.ir_new)(CAM_WIDTH, CAM_HEIGHT, AIMAGE_FORMAT_YUV_420_888, 3, &mut reader) != 0 || reader.is_null() {
            (api.mgr_delete)(mgr);
            return false;
        }

        let slot = Box::new(FrameSlot { latest: Mutex::new(None), cv: Condvar::new() });
        let slot_ptr = (&*slot as *const FrameSlot) as *mut c_void;
        let mut listener = AImageReader_ImageListener { context: slot_ptr, on_image_available: Some(on_image_cb) };
        let _ = (api.ir_set_listener)(reader, &mut listener);

        let mut reader_nh: *mut c_void = ptr::null_mut();
        if (api.ir_get_nh)(reader, &mut reader_nh) != 0 || reader_nh.is_null() {
            log_msg(ANDROID_LOG_WARN, "AImageReader_getWindowNativeHandle failed");
            (api.ir_delete)(reader);
            (api.mgr_delete)(mgr);
            return false;
        }

        let mut dev: *mut ACameraDevice = ptr::null_mut();
        let mut dev_cb = ACameraDevice_StateCallbacks { context: ptr::null_mut(), on_disconnected: None, on_error: None };
        let c_id = CString::new(cam_id_str.as_str()).unwrap();
        if (api.mgr_open)(mgr, c_id.as_ptr(), &mut dev_cb, &mut dev) != 0 || dev.is_null() {
            log_msg(ANDROID_LOG_WARN, "Failed to open front camera");
            (api.ir_delete)(reader);
            (api.mgr_delete)(mgr);
            return false;
        }
        log_msg(
            ANDROID_LOG_INFO,
            &format!("Opened front camera id={} (preview={})", cam_id_str, preview_nh.is_some()),
        );

        let (mut req, mut target_ir, mut out_c, mut s_out_ir, mut sess) = (
            ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()
        );
        let (mut target_prev, mut s_out_prev) = (ptr::null_mut(), ptr::null_mut());

        let _ = (api.dev_create_req)(dev, TEMPLATE_PREVIEW, &mut req);
        let _ = (api.target_create)(reader_nh, &mut target_ir);
        if !req.is_null() && !target_ir.is_null() {
            let _ = (api.req_add_target)(req, target_ir);
        }
        let _ = (api.cont_create)(&mut out_c);
        let _ = (api.out_create)(reader_nh, &mut s_out_ir);
        if !out_c.is_null() && !s_out_ir.is_null() {
            let _ = (api.cont_add)(out_c, s_out_ir);
        }

        // Attach Settings' live preview Surface (native_handle_t*) as a second Camera2 target!
        if let Some(pnh) = preview_nh {
            let p_ptr = pnh.as_ptr();
            if (api.out_create)(p_ptr, &mut s_out_prev) == 0 && !s_out_prev.is_null()
                && (api.target_create)(p_ptr, &mut target_prev) == 0 && !target_prev.is_null()
            {
                let _ = (api.cont_add)(out_c, s_out_prev);
                let _ = (api.req_add_target)(req, target_prev);
                log_msg(ANDROID_LOG_INFO, "Attached live previewSurface target to Camera2 session");
            }
        }

        let sess_cb = ACameraCaptureSession_stateCallbacks { context: ptr::null_mut(), on_closed: None, on_ready: None, on_active: None };
        let mut matched = false;
        if (api.dev_create_sess)(dev, out_c, &sess_cb, &mut sess) == 0 && !sess.is_null() && !req.is_null() {
            let mut arr = [req];
            let _ = (api.sess_repeat)(sess, ptr::null_mut(), 1, arr.as_mut_ptr(), ptr::null_mut());
            let deadline = std::time::Instant::now() + timeout;
            while !cancel.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                let g = slot.latest.lock().unwrap();
                let g = if g.is_some() { g } else { slot.cv.wait_timeout(g, Duration::from_millis(80)).unwrap().0 };
                if let Some(frame) = g.as_ref().cloned() {
                    drop(g);
                    *slot.latest.lock().unwrap() = None;
                    if on_frame(&frame, CAM_WIDTH, CAM_HEIGHT, 270) {
                        matched = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
            }
            let _ = (api.sess_stop)(sess);
            (api.sess_close)(sess);
        }

        if !s_out_prev.is_null() { (api.out_free)(s_out_prev); }
        if !target_prev.is_null() { (api.target_free)(target_prev); }
        if !s_out_ir.is_null() { (api.out_free)(s_out_ir); }
        if !out_c.is_null() { (api.cont_free)(out_c); }
        if !target_ir.is_null() { (api.target_free)(target_ir); }
        if !req.is_null() { (api.req_free)(req); }
        let _ = (api.dev_close)(dev);
        (api.ir_delete)(reader);
        (api.mgr_delete)(mgr);
        matched
    }
}
