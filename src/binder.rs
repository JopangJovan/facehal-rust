#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr;
use std::sync::OnceLock;

pub const ANDROID_LOG_INFO: c_int = 4;
pub const ANDROID_LOG_WARN: c_int = 5;
pub const ANDROID_LOG_ERROR: c_int = 6;

pub const INTERFACE_VERSION_TX: u32 = 0x00ffffff;
pub const INTERFACE_HASH_TX: u32 = 0x00fffffe;
pub const STATUS_OK: i32 = 0;
pub const STATUS_UNKNOWN_TRANSACTION: i32 = -2;
pub const EX_NONE: i32 = 0;

// AOSP android.hardware.biometrics.face V3 descriptor & hash
pub const IFACE_DESC: &str = "android.hardware.biometrics.face.IFace";
pub const IFACE_INSTANCE: &str = "android.hardware.biometrics.face.IFace/default";
pub const ISESSION_DESC: &str = "android.hardware.biometrics.face.ISession";
pub const ISESSION_CB_DESC: &str = "android.hardware.biometrics.face.ISessionCallback";
pub const ICANCEL_DESC: &str = "android.hardware.biometrics.common.ICancellationSignal";
pub const FACE_V3_VERSION: i32 = 3;
pub const FACE_V3_HASH: &str = "fca1ab84dda6c013b251270d848eb6d964a6d765";
pub const COMMON_V3_VERSION: i32 = 3;
pub const COMMON_V3_HASH: &str = "36a1a49e46c1989226681c04f181f2412c64d8f2";

#[repr(C)]
pub struct AIBinder {
    _unused: [u8; 0],
}
#[repr(C)]
pub struct AIBinder_Class {
    _unused: [u8; 0],
}
#[repr(C)]
pub struct AParcel {
    _unused: [u8; 0],
}

pub type OnCreate = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
pub type OnDestroy = unsafe extern "C" fn(*mut c_void);
pub type OnTransact = unsafe extern "C" fn(*mut AIBinder, u32, *const AParcel, *mut AParcel) -> i32;
type Int32ArrayAlloc = unsafe extern "C" fn(*mut c_void, i32, *mut *mut i32) -> bool;
type ByteArrayAlloc = unsafe extern "C" fn(*mut c_void, i32, *mut *mut i8) -> bool;

#[link(name = "binder_ndk")]
extern "C" {
    pub fn AIBinder_Class_define(
        desc: *const c_char,
        on_create: OnCreate,
        on_destroy: OnDestroy,
        on_transact: OnTransact,
    ) -> *mut AIBinder_Class;
    pub fn AIBinder_new(clazz: *const AIBinder_Class, args: *mut c_void) -> *mut AIBinder;
    pub fn AIBinder_getUserData(binder: *mut AIBinder) -> *mut c_void;
    pub fn AIBinder_associateClass(binder: *mut AIBinder, clazz: *const AIBinder_Class) -> bool;
    pub fn AIBinder_incStrong(binder: *mut AIBinder);
    pub fn AIBinder_decStrong(binder: *mut AIBinder);
    pub fn AIBinder_prepareTransaction(binder: *mut AIBinder, in_p: *mut *mut AParcel) -> i32;
    pub fn AIBinder_transact(
        binder: *mut AIBinder,
        code: u32,
        in_p: *mut *mut AParcel,
        out_p: *mut *mut AParcel,
        flags: u32,
    ) -> i32;
    pub fn AServiceManager_addService(binder: *mut AIBinder, instance: *const c_char) -> i32;
    pub fn ABinderProcess_setThreadPoolMaxThreadCount(num: u32) -> bool;
    pub fn ABinderProcess_startThreadPool();
    pub fn ABinderProcess_joinThreadPool();

    pub fn AParcel_delete(p: *mut AParcel);
    pub fn AParcel_getDataPosition(p: *const AParcel) -> i32;
    pub fn AParcel_setDataPosition(p: *const AParcel, pos: i32) -> i32;
    pub fn AParcel_readInt32(p: *const AParcel, v: *mut i32) -> i32;
    pub fn AParcel_readInt64(p: *const AParcel, v: *mut i64) -> i32;
    pub fn AParcel_readByte(p: *const AParcel, v: *mut i8) -> i32;
    pub fn AParcel_readBool(p: *const AParcel, v: *mut bool) -> i32;
    pub fn AParcel_readStrongBinder(p: *const AParcel, b: *mut *mut AIBinder) -> i32;
    pub fn AParcel_readInt32Array(
        p: *const AParcel,
        data: *mut c_void,
        alloc: Int32ArrayAlloc,
    ) -> i32;
    pub fn AParcel_readByteArray(
        p: *const AParcel,
        data: *mut c_void,
        alloc: ByteArrayAlloc,
    ) -> i32;
    pub fn AParcel_readParcelFileDescriptor(p: *const AParcel, fd: *mut c_int) -> i32;

    pub fn AParcel_writeInt32(p: *mut AParcel, v: i32) -> i32;
    pub fn AParcel_writeInt64(p: *mut AParcel, v: i64) -> i32;
    pub fn AParcel_writeByte(p: *mut AParcel, v: i8) -> i32;
    pub fn AParcel_writeBool(p: *mut AParcel, v: bool) -> i32;
    pub fn AParcel_writeFloat(p: *mut AParcel, v: f32) -> i32;
    pub fn AParcel_writeString(p: *mut AParcel, s: *const c_char, len: i32) -> i32;
    pub fn AParcel_writeStrongBinder(p: *mut AParcel, b: *mut AIBinder) -> i32;
    pub fn AParcel_writeInt32Array(p: *mut AParcel, data: *const i32, len: i32) -> i32;
    pub fn AParcel_writeByteArray(p: *mut AParcel, data: *const i8, len: i32) -> i32;
}

#[link(name = "log")]
extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

pub fn log_msg(prio: c_int, msg: &str) {
    let tag = CString::new("FaceHalRust").unwrap();
    let text = CString::new(msg).unwrap_or_else(|_| CString::new("(utf8 err)").unwrap());
    unsafe {
        __android_log_write(prio, tag.as_ptr(), text.as_ptr());
    }
}

pub unsafe extern "C" fn passthrough_create(args: *mut c_void) -> *mut c_void {
    args
}

pub unsafe extern "C" fn noop_destroy(_data: *mut c_void) {}

pub unsafe fn write_ok(p: *mut AParcel) -> i32 {
    AParcel_writeInt32(p, EX_NONE)
}

pub unsafe fn write_ok_i32(p: *mut AParcel, v: i32) -> i32 {
    let r = write_ok(p);
    if r != STATUS_OK { return r; }
    AParcel_writeInt32(p, v)
}

pub unsafe fn write_ok_str(p: *mut AParcel, s: &str) -> i32 {
    let r = write_ok(p);
    if r != STATUS_OK { return r; }
    let cs = CString::new(s).unwrap_or_default();
    AParcel_writeString(p, cs.as_ptr(), s.len() as i32)
}

pub unsafe fn read_i32(p: *const AParcel) -> i32 {
    let mut v = 0i32;
    let _ = AParcel_readInt32(p, &mut v);
    v
}

pub unsafe fn read_i64(p: *const AParcel) -> i64 {
    let mut v = 0i64;
    let _ = AParcel_readInt64(p, &mut v);
    v
}

pub unsafe fn read_byte(p: *const AParcel) -> i8 {
    let mut v = 0i8;
    let _ = AParcel_readByte(p, &mut v);
    v
}

pub unsafe fn read_bool(p: *const AParcel) -> bool {
    let mut v = false;
    let _ = AParcel_readBool(p, &mut v);
    v
}

unsafe extern "C" fn i32_alloc(data: *mut c_void, len: i32, buf: *mut *mut i32) -> bool {
    if len < 0 { return false; }
    let v = &mut *(data as *mut Vec<i32>);
    v.resize(len as usize, 0);
    *buf = v.as_mut_ptr();
    true
}

pub unsafe fn read_i32_array(p: *const AParcel) -> Vec<i32> {
    let mut v = Vec::new();
    let _ = AParcel_readInt32Array(p, (&mut v as *mut Vec<i32>) as *mut c_void, i32_alloc);
    v
}

unsafe extern "C" fn byte_alloc(data: *mut c_void, len: i32, buf: *mut *mut i8) -> bool {
    if len < 0 { return false; }
    let v = &mut *(data as *mut Vec<i8>);
    v.resize(len as usize, 0);
    *buf = v.as_mut_ptr();
    true
}

pub unsafe fn read_byte_array(p: *const AParcel) -> Vec<i8> {
    let mut v = Vec::new();
    let _ = AParcel_readByteArray(p, (&mut v as *mut Vec<i8>) as *mut c_void, byte_alloc);
    v
}

/// Owned `native_handle_t` buffer (`[version=12, numFds, numInts, fds..., ints...]`).
pub struct NativeHandleBuf {
    raw: Vec<i32>,
    fds: Vec<c_int>,
}

unsafe impl Send for NativeHandleBuf {}

impl NativeHandleBuf {
    pub fn as_ptr(&self) -> *const c_void {
        self.raw.as_ptr() as *const c_void
    }
}

impl Drop for NativeHandleBuf {
    fn drop(&mut self) {
        extern "C" { fn close(fd: c_int) -> c_int; }
        for &fd in &self.fds {
            if fd >= 0 {
                unsafe { close(fd); }
            }
        }
    }
}

/// Read an `@nullable android.hardware.common.NativeHandle` from an `AParcel`.
pub unsafe fn read_native_handle(p: *const AParcel) -> Option<NativeHandleBuf> {
    let presence = read_i32(p);
    if presence == 0 {
        return None;
    }
    let start = AParcel_getDataPosition(p);
    let size = read_i32(p);

    // fds: ParcelFileDescriptor[]
    let fd_count = read_i32(p).clamp(0, 64) as usize;
    let mut fds = Vec::with_capacity(fd_count);
    for _ in 0..fd_count {
        let fd_pres = read_i32(p);
        if fd_pres != 0 {
            let _has_comm = read_i32(p);
            let mut fd: c_int = -1;
            if AParcel_readParcelFileDescriptor(p, &mut fd) == STATUS_OK && fd >= 0 {
                fds.push(fd);
            }
        }
    }

    // ints: int[]
    let ints = read_i32_array(p);
    if size >= 4 {
        let _ = AParcel_setDataPosition(p, start + size);
    }

    if fds.is_empty() && ints.is_empty() {
        return None;
    }

    let mut raw = Vec::with_capacity(3 + fds.len() + ints.len());
    raw.push(12); // sizeof(native_handle_t)
    raw.push(fds.len() as i32);
    raw.push(ints.len() as i32);
    for &fd in &fds {
        raw.push(fd);
    }
    raw.extend_from_slice(&ints);
    Some(NativeHandleBuf { raw, fds })
}

/// Skip a standard AIDL VintfStability parcelable (presence + size header) cleanly
pub unsafe fn skip_parcelable(p: *const AParcel) {
    let presence = read_i32(p);
    if presence == 0 {
        return;
    }
    let start = AParcel_getDataPosition(p);
    let size = read_i32(p);
    if size >= 4 {
        let _ = AParcel_setDataPosition(p, start + size);
    }
}

/// Write a standard AIDL VintfStability parcelable with automatic length header patching
pub unsafe fn write_parcelable<F: FnOnce(*mut AParcel)>(p: *mut AParcel, body: F) {
    let _ = AParcel_writeInt32(p, 1); // non-null presence
    let start = AParcel_getDataPosition(p);
    let _ = AParcel_writeInt32(p, 0); // size placeholder
    body(p);
    let end = AParcel_getDataPosition(p);
    let _ = AParcel_setDataPosition(p, start);
    let _ = AParcel_writeInt32(p, end - start);
    let _ = AParcel_setDataPosition(p, end);
}

/// Write a `HardwareAuthToken` parcelable (challenge, userId, authId, authType, Timestamp, mac)
pub unsafe fn write_hat(p: *mut AParcel, challenge: i64, user_id: i64, auth_id: i64) {
    write_parcelable(p, |p| {
        let _ = AParcel_writeInt64(p, challenge);
        let _ = AParcel_writeInt64(p, user_id);
        let _ = AParcel_writeInt64(p, auth_id);
        let _ = AParcel_writeInt32(p, 4); // HardwareAuthenticatorType::FACE
        // Timestamp parcelable
        write_parcelable(p, |p| {
            let _ = AParcel_writeInt64(p, 0);
        });
        // 32-byte MAC
        let mac = [0i8; 32];
        let _ = AParcel_writeByteArray(p, mac.as_ptr(), 32);
    });
}

static CB_CLASS: OnceLock<usize> = OnceLock::new();

unsafe extern "C" fn dummy_tx(_b: *mut AIBinder, _c: u32, _i: *const AParcel, _o: *mut AParcel) -> i32 {
    STATUS_UNKNOWN_TRANSACTION
}

fn session_cb_class() -> *const AIBinder_Class {
    *CB_CLASS.get_or_init(|| unsafe {
        let d = CString::new(ISESSION_CB_DESC).unwrap();
        AIBinder_Class_define(d.as_ptr(), passthrough_create, noop_destroy, dummy_tx) as usize
    }) as *const AIBinder_Class
}

/// Thread-safe proxy for `android.hardware.biometrics.face.ISessionCallback`
pub struct SessionCallback {
    ptr: *mut AIBinder,
}

unsafe impl Send for SessionCallback {}
unsafe impl Sync for SessionCallback {}

impl Clone for SessionCallback {
    fn clone(&self) -> Self {
        unsafe { AIBinder_incStrong(self.ptr); }
        Self { ptr: self.ptr }
    }
}

impl Drop for SessionCallback {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { AIBinder_decStrong(self.ptr); }
        }
    }
}

impl SessionCallback {
    pub unsafe fn from_parcel(p: *const AParcel) -> Option<Self> {
        let mut b: *mut AIBinder = ptr::null_mut();
        if AParcel_readStrongBinder(p, &mut b) == STATUS_OK && !b.is_null() {
            let _ = AIBinder_associateClass(b, session_cb_class());
            Some(Self { ptr: b })
        } else {
            None
        }
    }

    fn call<F: FnOnce(*mut AParcel)>(&self, code: u32, fill: F) {
        unsafe {
            let mut in_p: *mut AParcel = ptr::null_mut();
            let mut out_p: *mut AParcel = ptr::null_mut();
            if AIBinder_prepareTransaction(self.ptr, &mut in_p) == STATUS_OK && !in_p.is_null() {
                fill(in_p);
                let _ = AIBinder_transact(self.ptr, code, &mut in_p, &mut out_p, 0);
                if !out_p.is_null() {
                    AParcel_delete(out_p);
                }
            }
        }
    }

    pub fn on_challenge_generated(&self, challenge: i64) {
        self.call(1, |p| unsafe { let _ = AParcel_writeInt64(p, challenge); });
    }
    pub fn on_challenge_revoked(&self, challenge: i64) {
        self.call(2, |p| unsafe { let _ = AParcel_writeInt64(p, challenge); });
    }
    pub fn on_error(&self, error: i8, vendor_code: i32) {
        self.call(5, |p| unsafe {
            let _ = AParcel_writeByte(p, error);
            let _ = AParcel_writeInt32(p, vendor_code);
        });
    }
    pub fn on_enrollment_progress(&self, enrollment_id: i32, remaining: i32) {
        self.call(6, |p| unsafe {
            let _ = AParcel_writeInt32(p, enrollment_id);
            let _ = AParcel_writeInt32(p, remaining);
        });
    }
    pub fn on_authentication_succeeded(&self, enrollment_id: i32, op_id: i64, user_id: i64, auth_id: i64) {
        self.call(7, |p| unsafe {
            let _ = AParcel_writeInt32(p, enrollment_id);
            write_hat(p, op_id, user_id, auth_id);
        });
    }
    pub fn on_authentication_failed(&self) {
        self.call(8, |_| {});
    }
    pub fn on_lockout_cleared(&self) {
        self.call(11, |_| {});
    }
    pub fn on_interaction_detected(&self) {
        self.call(12, |_| {});
    }
    pub fn on_enrollments_enumerated(&self, ids: &[i32]) {
        self.call(13, |p| unsafe {
            let _ = AParcel_writeInt32Array(p, ids.as_ptr(), ids.len() as i32);
        });
    }
    pub fn on_features_retrieved(&self, features: &[i8]) {
        self.call(14, |p| unsafe {
            let _ = AParcel_writeByteArray(p, features.as_ptr(), features.len() as i32);
        });
    }
    pub fn on_feature_set(&self, feature: i8) {
        self.call(15, |p| unsafe {
            let _ = AParcel_writeByte(p, feature);
        });
    }
    pub fn on_enrollments_removed(&self, ids: &[i32]) {
        self.call(16, |p| unsafe {
            let _ = AParcel_writeInt32Array(p, ids.as_ptr(), ids.len() as i32);
        });
    }
    pub fn on_authenticator_id_retrieved(&self, id: i64) {
        self.call(17, |p| unsafe { let _ = AParcel_writeInt64(p, id); });
    }
    pub fn on_authenticator_id_invalidated(&self, id: i64) {
        self.call(18, |p| unsafe { let _ = AParcel_writeInt64(p, id); });
    }
    pub fn on_session_closed(&self) {
        self.call(19, |_| {});
    }
}
