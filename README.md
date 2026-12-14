# facehal-rust

100% from-scratch, zero-dependency pure-Rust Android **AIDL V3** Face HAL (`android.hardware.biometrics.face.IFace/default`).

Built directly on Android's native `libbinder_ndk.so`, `libcamera2ndk.so`, and `libmediandk.so` (loaded via `dlopen` for vendor namespace compatibility) with a Megvii Face++ C-ABI backend (`libMegviiUnlock.so`). Works natively on **Android 13–17 (SDK 33–37+)** with no external Rust crates and no smali/framework patches.

## Architecture
- `src/main.rs` — Registers `android.hardware.biometrics.face.IFace/default` (AIDL V3, hash `fca1ab84dda6c013b251270d848eb6d964a6d765`).
- `src/binder.rs` — Direct `libbinder_ndk.so` FFI bindings, `AParcel` VintfStability parcelable helpers, and `ISessionCallback` proxy.
- `src/session.rs` — Full `ISession` V3 and `ICancellationSignal` implementation (enrollment, authentication, interaction detection, challenge/authenticator ID management, per-user enrollment management).
- `src/camera.rs` — Front-camera `YUV_420_888` → NV21 capture via `dlopen`'d `libcamera2ndk.so` & `libmediandk.so`.
- `src/megvii.rs` — Dynamic C-ABI loader for Megvii Face++ (`libMegviiUnlock.so`, `model_file`) with per-user template storage under `/data/vendor_de/<userId>/facehal-rust/`.

## Proprietary Runtime Blobs (not included)
Place the Megvii Face++ libraries & model files on the device:
- `/vendor/lib64/face/libmegface.so`
- `/vendor/lib64/face/libFaceDetectCA.so`
- `/vendor/lib64/face/libMegviiUnlock.so`
- `/vendor/etc/face/model_file`
- `/vendor/etc/face/panorama_mgb`

## Build
```bash
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=<path-to-ndk>/aarch64-linux-android30-clang \
  cargo build --release --target aarch64-linux-android
```

## Deploy
1. Copy `target/aarch64-linux-android/release/facehal-rust` to `/vendor/bin/hw/android.hardware.biometrics.face-service` (`0755`, `root:shell`).
2. Copy `etc/init/android.hardware.biometrics.face-service.rc` to `/vendor/etc/init/`.
3. Copy `etc/vintf/manifest/android.hardware.biometrics.face-service.xml` to `/vendor/etc/vintf/manifest/`.
4. Reboot and verify with `service list | grep biometrics.face` and `dumpsys face`.

## License
Apache-2.0
