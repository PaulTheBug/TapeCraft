# TapeCraft for Android

Phone-first Flutter app for the DYMO LetraTag 200B. All label logic — file
format, rasterizer, fonts, icon packs and the print protocol — is the same Rust
engine as the desktop app (`core/`), exposed to Dart through a small C ABI
(`native/`). Only the UI and Bluetooth (flutter_blue_plus) are Dart.

```
mobile/
  native/   tapecraft-ffi: C ABI over tapecraft-core (JSON in, bytes/JSON out)
  app/      Flutter app (lib/engine.dart = bindings, printer.dart = BLE)
```

## Build

Needs Flutter, the Android SDK + NDK, Rust with the Android targets and cargo-ndk:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
cd mobile/app
flutter build apk --release --split-per-abi   # or: flutter run
```

Gradle compiles the Rust engine for all ABIs automatically (`cargoNdk` task).
Most phones need `app-arm64-v8a-release.apk`. Release builds use the debug
signing key; set up a real keystore before publishing.

## Test

```sh
cargo test --workspace                      # engine + FFI
cargo build -p tapecraft-ffi --release
cd mobile/app && LD_LIBRARY_PATH=../../target/release flutter test   # Dart bindings
```
