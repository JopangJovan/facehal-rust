#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_void, CString};
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use crate::binder::*;
use crate::camera::run_front_camera_loop;
use crate::megvii::engine;

// Biometric face Error codes (AOSP Error.aidl)
const ERR_CANCELED: i8 = 5;
const ERR_UNABLE_TO_PROCESS: i8 = 2;

pub struct FaceSession {
    pub sensor_id: i32,
    pub user_id: i32,
    pub cb: SessionCallback,
    pub challenge: Mutex<i64>,
    pub auth_id: Mutex<i64>,
    pub features: Mutex<Vec<i8>>,
    pub active_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

fn rand_i64() -> i64 {
    let mut buf = [0u8; 8];
    if let Ok(mut f) = File::open("/dev/urandom") {
        let _ = f.read_exact(&mut buf);
    }
    let v = i64::from_ne_bytes(buf).abs();
    if v == 0 { 0x1234_5678_9abc } else { v }
}

// --- ICancellationSignal ---
struct CancelHandle {
    flag: Arc<AtomicBool>,
    cb: SessionCallback,
}

static CANCEL_CLASS: OnceLock<usize> = OnceLock::new();

unsafe extern "C" fn cancel_destroy(data: *mut c_void) {
    if !data.is_null() {
        let _ = Box::from_raw(data as *mut CancelHandle);
    }
}

unsafe extern "C" fn cancel_on_transact(
    binder: *mut AIBinder,
    code: u32,
    _in_p: *const AParcel,
    out_p: *mut AParcel,
) -> i32 {
    match code {
        // 1: cancel()
        1 => {
            let ptr = AIBinder_getUserData(binder) as *const CancelHandle;
            if !ptr.is_null() {
                let h = &*ptr;
                if !h.flag.swap(true, Ordering::SeqCst) {
                    h.cb.on_error(ERR_CANCELED, 0);
                }
            }
            write_ok(out_p)
        }
        INTERFACE_VERSION_TX => write_ok_i32(out_p, COMMON_V3_VERSION),
        INTERFACE_HASH_TX => write_ok_str(out_p, COMMON_V3_HASH),
        _ => STATUS_UNKNOWN_TRANSACTION,
    }
}

fn new_cancel_binder(flag: Arc<AtomicBool>, cb: SessionCallback) -> *mut AIBinder {
    let cls = *CANCEL_CLASS.get_or_init(|| unsafe {
        let d = CString::new(ICANCEL_DESC).unwrap();
        AIBinder_Class_define(d.as_ptr(), passthrough_create, cancel_destroy, cancel_on_transact)
            as usize
    }) as *const AIBinder_Class;
    let raw = Box::into_raw(Box::new(CancelHandle { flag, cb })) as *mut c_void;
    unsafe { AIBinder_new(cls, raw) }
}

// --- ISession ---
static SESSION_CLASS: OnceLock<usize> = OnceLock::new();

unsafe extern "C" fn session_destroy(data: *mut c_void) {
    if !data.is_null() {
        let _ = Box::from_raw(data as *mut Arc<FaceSession>);
    }
}

fn start_cancel(sess: &FaceSession) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = sess.active_cancel.lock() {
        if let Some(old) = g.replace(flag.clone()) {
            old.store(true, Ordering::SeqCst);
        }
    }
    flag
}

fn spawn_enroll(
    sess: Arc<FaceSession>,
    cancel: Arc<AtomicBool>,
    preview_nh: Option<NativeHandleBuf>,
) {
    thread::spawn(move || {
        let user_id = sess.user_id;
        engine().lock().unwrap().prepare();
        let mut enrolled_id: Option<i32> = None;
        let ok = run_front_camera_loop(
            &cancel,
            Duration::from_secs(20),
            preview_nh.as_ref(),
            |nv21, w, h, rot| {
                let res = engine().lock().unwrap().enroll_frame(user_id, nv21, w, h, rot);
                if let Ok(face_id) = res {
                    enrolled_id = Some(face_id);
                    for rem in [4, 3, 2, 1, 0] {
                        if cancel.load(Ordering::SeqCst) {
                            return true;
                        }
                        sess.cb.on_enrollment_progress(face_id, rem);
                        if rem > 0 {
                            thread::sleep(Duration::from_millis(250));
                        }
                    }
                    return true;
                }
                false
            },
        );
        engine().lock().unwrap().reset();
        if (!ok || enrolled_id.is_none()) && !cancel.load(Ordering::SeqCst) {
            sess.cb.on_error(ERR_UNABLE_TO_PROCESS, 0);
        }
    });
}

fn spawn_authenticate(sess: Arc<FaceSession>, op_id: i64, cancel: Arc<AtomicBool>) {
    thread::spawn(move || {
        let user_id = sess.user_id;
        let auth_id = *sess.auth_id.lock().unwrap();
        let mut matched_id: Option<i32> = None;
        engine().lock().unwrap().prepare();

        let ok = run_front_camera_loop(&cancel, Duration::from_secs(5), None, |nv21, w, h, rot| {
            let eng = engine().lock().unwrap();
            if let Some(fid) = eng.authenticate_frame(user_id, nv21, w, h, rot) {
                matched_id = Some(fid);
                return true;
            }
            false
        });
        engine().lock().unwrap().reset();

        if ok {
            if let Some(fid) = matched_id {
                sess.cb.on_authentication_succeeded(fid, op_id, user_id as i64, auth_id);
            }
        } else if !cancel.load(Ordering::SeqCst) {
            sess.cb.on_authentication_failed();
        }
    });
}

fn spawn_detect(sess: Arc<FaceSession>, cancel: Arc<AtomicBool>) {
    thread::spawn(move || {
        let ok = run_front_camera_loop(&cancel, Duration::from_secs(5), None, |_nv21, _w, _h, _rot| true);
        if ok && !cancel.load(Ordering::SeqCst) {
            sess.cb.on_interaction_detected();
        }
    });
}

unsafe extern "C" fn session_on_transact(
    binder: *mut AIBinder,
    code: u32,
    in_p: *const AParcel,
    out_p: *mut AParcel,
) -> i32 {
    let raw = AIBinder_getUserData(binder) as *const Arc<FaceSession>;
    if raw.is_null() {
        return STATUS_UNKNOWN_TRANSACTION;
    }
    let sess = (&*raw).clone();

    match code {
        // 1: generateChallenge()
        1 => {
            let ch = rand_i64();
            *sess.challenge.lock().unwrap() = ch;
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_challenge_generated(ch));
            write_ok(out_p)
        }
        // 2: revokeChallenge(long challenge)
        2 => {
            let ch = read_i64(in_p);
            *sess.challenge.lock().unwrap() = 0;
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_challenge_revoked(ch));
            write_ok(out_p)
        }
        // 3: getEnrollmentConfig(EnrollmentType) -> EnrollmentStageConfig[] (empty)
        3 => {
            let _ = read_byte(in_p);
            let r = write_ok(out_p);
            if r != STATUS_OK { return r; }
            AParcel_writeInt32(out_p, 0)
        }
        // 4: enroll(hat, type, features, previewSurface) -> ICancellationSignal
        // 16: enrollWithContext(hat, type, features, previewSurface, context) -> ICancellationSignal
        4 | 16 => {
            skip_parcelable(in_p);        // HardwareAuthToken hat
            let _enroll_type = read_byte(in_p);
            let _features = read_byte_array(in_p);
            let preview_nh = read_native_handle(in_p);
            let cancel = start_cancel(&sess);
            let cancel_b = new_cancel_binder(cancel.clone(), sess.cb.clone());
            spawn_enroll(sess, cancel, preview_nh);
            let r = write_ok(out_p);
            if r != STATUS_OK { return r; }
            AParcel_writeStrongBinder(out_p, cancel_b)
        }
        // 5: authenticate(long opId) -> ICancellationSignal
        // 15: authenticateWithContext(long opId, OperationContext) -> ICancellationSignal
        5 | 15 => {
            let op_id = read_i64(in_p);
            let cancel = start_cancel(&sess);
            let cancel_b = new_cancel_binder(cancel.clone(), sess.cb.clone());
            spawn_authenticate(sess, op_id, cancel);
            let r = write_ok(out_p);
            if r != STATUS_OK { return r; }
            AParcel_writeStrongBinder(out_p, cancel_b)
        }
        // 6: detectInteraction() / 17: detectInteractionWithContext(ctx) -> ICancellationSignal
        6 | 17 => {
            let cancel = start_cancel(&sess);
            let cancel_b = new_cancel_binder(cancel.clone(), sess.cb.clone());
            spawn_detect(sess, cancel);
            let r = write_ok(out_p);
            if r != STATUS_OK { return r; }
            AParcel_writeStrongBinder(out_p, cancel_b)
        }
        // 7: enumerateEnrollments()
        7 => {
            let uid = sess.user_id;
            let cb = sess.cb.clone();
            thread::spawn(move || {
                let ids = engine().lock().unwrap().list_enrollments(uid);
                cb.on_enrollments_enumerated(&ids);
            });
            write_ok(out_p)
        }
        // 8: removeEnrollments(int[] ids)
        8 => {
            let ids = read_i32_array(in_p);
            let uid = sess.user_id;
            let cb = sess.cb.clone();
            thread::spawn(move || {
                let eng = engine().lock().unwrap();
                for &id in &ids {
                    eng.remove_enrollment(uid, id);
                }
                drop(eng);
                cb.on_enrollments_removed(&ids);
            });
            write_ok(out_p)
        }
        // 9: getFeatures()
        9 => {
            let feats = sess.features.lock().unwrap().clone();
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_features_retrieved(&feats));
            write_ok(out_p)
        }
        // 10: setFeature(hat, Feature feature, boolean enabled)
        10 => {
            skip_parcelable(in_p);
            let feat = read_byte(in_p);
            let enabled = read_bool(in_p);
            {
                let mut f = sess.features.lock().unwrap();
                f.retain(|&x| x != feat);
                if enabled {
                    f.push(feat);
                }
            }
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_feature_set(feat));
            write_ok(out_p)
        }
        // 11: getAuthenticatorId()
        11 => {
            let id = *sess.auth_id.lock().unwrap();
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_authenticator_id_retrieved(id));
            write_ok(out_p)
        }
        // 12: invalidateAuthenticatorId()
        12 => {
            let new_id = rand_i64();
            *sess.auth_id.lock().unwrap() = new_id;
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_authenticator_id_invalidated(new_id));
            write_ok(out_p)
        }
        // 13: resetLockout(hat)
        13 => {
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_lockout_cleared());
            write_ok(out_p)
        }
        // 14: close()
        14 => {
            if let Ok(mut g) = sess.active_cancel.lock() {
                if let Some(c) = g.take() {
                    c.store(true, Ordering::SeqCst);
                }
            }
            let cb = sess.cb.clone();
            thread::spawn(move || cb.on_session_closed());
            write_ok(out_p)
        }
        // 18: onContextChanged(OperationContext)
        18 => write_ok(out_p),
        INTERFACE_VERSION_TX => write_ok_i32(out_p, FACE_V3_VERSION),
        INTERFACE_HASH_TX => write_ok_str(out_p, FACE_V3_HASH),
        _ => STATUS_UNKNOWN_TRANSACTION,
    }
}

pub fn new_session_binder(sensor_id: i32, user_id: i32, cb: SessionCallback) -> *mut AIBinder {
    let cls = *SESSION_CLASS.get_or_init(|| unsafe {
        let d = CString::new(ISESSION_DESC).unwrap();
        AIBinder_Class_define(d.as_ptr(), passthrough_create, session_destroy, session_on_transact)
            as usize
    }) as *const AIBinder_Class;

    let sess = Arc::new(FaceSession {
        sensor_id,
        user_id,
        cb,
        challenge: Mutex::new(0),
        auth_id: Mutex::new(rand_i64()),
        features: Mutex::new(Vec::new()),
        active_cancel: Mutex::new(None),
    });
    let raw = Box::into_raw(Box::new(sess)) as *mut c_void;
    unsafe { AIBinder_new(cls, raw) }
}
