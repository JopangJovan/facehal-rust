mod binder;
mod camera;
mod megvii;
mod session;

use std::ffi::CString;
use std::ptr;

use binder::*;
use megvii::engine;
use session::new_session_binder;

unsafe extern "C" fn iface_on_transact(
    _binder: *mut AIBinder,
    code: u32,
    in_p: *const AParcel,
    out_p: *mut AParcel,
) -> i32 {
    match code {
        // 1: getSensorProps() -> SensorProps[]
        1 => {
            let r = write_ok(out_p);
            if r != STATUS_OK { return r; }
            let _ = AParcel_writeInt32(out_p, 1); // array length = 1
            write_parcelable(out_p, |p| {
                // CommonProps
                write_parcelable(p, |cp| {
                    let _ = AParcel_writeInt32(cp, 1); // sensorId = 1
                    let _ = AParcel_writeByte(cp, 0);  // SensorStrength::CONVENIENCE = 0
                    let _ = AParcel_writeInt32(cp, 1); // maxEnrollmentsPerUser = 1
                    let _ = AParcel_writeInt32(cp, 0); // componentInfo = []
                });
                let _ = AParcel_writeByte(p, 1);     // FaceSensorType::RGB = 1
                let _ = AParcel_writeBool(p, true);  // halControlsPreview = true (live previewSurface!)
                let _ = AParcel_writeInt32(p, 0);    // previewDisplayId = 0
                let _ = AParcel_writeInt32(p, 640);  // enrollPreviewWidth
                let _ = AParcel_writeInt32(p, 480);  // enrollPreviewHeight
                let _ = AParcel_writeFloat(p, 0.0);  // enrollTranslationX
                let _ = AParcel_writeFloat(p, 0.0);  // enrollTranslationY
                let _ = AParcel_writeFloat(p, 1.0);  // enrollPreviewScale
                let _ = AParcel_writeBool(p, true);  // supportsDetectInteraction = true
            });
            STATUS_OK
        }
        // 2: createSession(int sensorId, int userId, ISessionCallback cb) -> ISession
        2 => {
            let sensor_id = read_i32(in_p);
            let user_id = read_i32(in_p);
            let Some(cb) = SessionCallback::from_parcel(in_p) else {
                return STATUS_UNKNOWN_TRANSACTION;
            };
            log_msg(
                ANDROID_LOG_INFO,
                &format!("createSession(sensorId={}, userId={})", sensor_id, user_id),
            );
            let sess_binder = new_session_binder(sensor_id, user_id, cb);
            let r = write_ok(out_p);
            if r != STATUS_OK { return r; }
            AParcel_writeStrongBinder(out_p, sess_binder)
        }
        INTERFACE_VERSION_TX => write_ok_i32(out_p, FACE_V3_VERSION),
        INTERFACE_HASH_TX => write_ok_str(out_p, FACE_V3_HASH),
        _ => STATUS_UNKNOWN_TRANSACTION,
    }
}

fn main() {
    log_msg(
        ANDROID_LOG_INFO,
        "Starting facehal-rust (pure-Rust AIDL V3 IFace/default)",
    );

    // Eagerly initialize Megvii Face++ engine
    let _ = engine();

    unsafe {
        ABinderProcess_setThreadPoolMaxThreadCount(8);
        ABinderProcess_startThreadPool();

        let desc = CString::new(IFACE_DESC).unwrap();
        let inst = CString::new(IFACE_INSTANCE).unwrap();
        let cls = AIBinder_Class_define(
            desc.as_ptr(),
            passthrough_create,
            noop_destroy,
            iface_on_transact,
        );
        let binder = AIBinder_new(cls, ptr::null_mut());
        let st = AServiceManager_addService(binder, inst.as_ptr());
        if st == STATUS_OK {
            log_msg(ANDROID_LOG_INFO, &format!("Registered {}", IFACE_INSTANCE));
        } else {
            log_msg(
                ANDROID_LOG_ERROR,
                &format!("Failed to register {} (status={})", IFACE_INSTANCE, st),
            );
        }
        ABinderProcess_joinThreadPool();
    }
}
