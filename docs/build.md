# Building PassGen-Next

This document describes how to build and check the project locally. Official release artifacts are produced by the [Release workflow](../.github/workflows/release.yml) from a version tag; local builds are for development and verification only.

## Repository layout

| Path | Purpose |
|---|---|
| `crates/passgen-core` | Shared Rust password generation core |
| `crates/passgen-windows` | Native Win32 client (`windows-sys`) |
| `crates/passgen-android` | Rust JNI bridge for Android |
| `android-app` | Android client (Kotlin, platform Views) |
| `scripts` | PE, APK, GUI, performance, and SBOM helpers |
| `docs` | Build, verification, test, and review records |

## Common Rust checks

Install [Rust](https://rustup.rs/) with the stable MSVC toolchain. Workspace-wide build, test, and Clippy commands require a Windows host because `passgen-windows` is a workspace member; on Linux or macOS, scope those Cargo commands to the crate you are changing (for example `-p passgen-core`). From the repository root:

```powershell
cargo fmt --all -- --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
```

The CI workflow additionally runs:

```powershell
cargo audit
cargo deny check
```

Install `cargo-audit` and `cargo-deny` separately if they are not already available. On an ARM64 Windows host, use the native target (or `--target aarch64-pc-windows-msvc`) so tests can execute locally. The x64 test job runs `cargo test` and `cargo clippy` on an x64 Windows runner; formatting runs in its own job, and `cargo audit`/`cargo deny check` run once in the ARM64 test job.

## Windows

### Prerequisites

- Rust stable with the MSVC toolchain.
- Visual Studio Build Tools with the MSVC linker.
- Windows SDK if you want the embedded application icon. `crates/passgen-windows/build.rs` locates `rc.exe`; if it is unavailable, the build emits a warning and continues without the icon resource.

Add the targets:

```powershell
rustup target add aarch64-pc-windows-msvc x86_64-pc-windows-msvc
```

### Build

```powershell
# Windows ARM64
cargo build --locked --release --target aarch64-pc-windows-msvc -p passgen-windows

# Windows x64
cargo build --locked --release --target x86_64-pc-windows-msvc -p passgen-windows
```

Outputs:

```text
target\aarch64-pc-windows-msvc\release\PassGen-Next.exe
target\x86_64-pc-windows-msvc\release\PassGen-Next.exe
```

The release profile uses `opt-level = "z"`, fat LTO, a single codegen unit, abort-on-panic, stripping, and no debuginfo.

### Verify the binaries

```powershell
.\scripts\verify-pe.ps1 -Path .\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe -ExpectMachine 0xAA64
.\scripts\verify-pe.ps1 -Path .\target\x86_64-pc-windows-msvc\release\PassGen-Next.exe -ExpectMachine 0x8664
```

The GUI/clipboard dynamic test requires an interactive Windows desktop and Python 3:

```powershell
python .\scripts\windows_gui_test.py --exe .\target\x86_64-pc-windows-msvc\release\PassGen-Next.exe
```

CI runs this script against both release binaries and first uploads the build artifacts so failures remain diagnosable.

## Android

### Prerequisites

The CI configuration pins the following toolchain:

- JDK 17
- Gradle 8.9 through the repository wrapper
- Android SDK: platform 35, build-tools 35.0.0, NDK `28.2.13676358` (r28c)
- Rust targets: `aarch64-linux-android` and `x86_64-linux-android`
- `cargo-ndk` 4.1.2

Add the Rust targets and install `cargo-ndk`:

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --locked --version 4.1.2
```

Set the Android environment variables for your machine, for example:

```powershell
$env:ANDROID_HOME = "C:\Android\Sdk"
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\28.2.13676358"
$env:ANDROID_NDK_ROOT = $env:ANDROID_NDK_HOME
```

Gradle needs to find the SDK through `ANDROID_HOME`, `ANDROID_SDK_ROOT`, or a local-only `android-app/local.properties`. Do not commit `local.properties`.

### Build the Rust libraries

The Android package consumes prebuilt `.so` files from `android-app/app/src/main/jniLibs/<abi>/`:

```powershell
$env:RUSTFLAGS = "-C link-arg=-Wl,-z,max-page-size=16384"
cargo ndk -t arm64-v8a -t x86_64 `
  -o android-app/app/src/main/jniLibs `
  build --locked --profile android-release `
  --manifest-path crates/passgen-android/Cargo.toml `
  -p passgen-android
```

On Linux or macOS, set `RUSTFLAGS` in the shell in the same way. The `android-release` profile inherits the release settings but uses `panic = "unwind"`, which the JNI boundary requires.

To check native-library alignment and exported JNI symbols:

```bash
bash scripts/android/check-native-libs.sh android-app/app/src/main/jniLibs
```

### Unit tests, lint, and APK builds

From `android-app`:

```powershell
cd android-app

# JVM unit tests and Android lint
.\gradlew.bat :app:testDebugUnitTest :app:lintDebug

# Build release split APKs
.\gradlew.bat :app:assembleRelease
```

On Linux or macOS use `./gradlew` (the wrapper must be executable). APK outputs are written under `android-app/app/build/outputs/apk/`.

By default, `assembleRelease` does not have a release keystore and produces an **unsigned** test APK such as `app-arm64-v8a-release-unsigned.apk`. That file is not a release artifact. The release pipeline injects the project signing key from CI secrets, rejects `-unsigned` output, and verifies signature, alignment, permissions, and native-library contents. Never create, commit, or upload a personal "release" keystore for this project.

The x86_64 split exists for CI emulator and instrumentation testing. Only the ARM64-v8a APK is published as an official Android download.

### Emulator tests

The Android CI workflow runs JVM tests, lint, release-build validation, and instrumentation tests on an API 35 `google_apis` x86_64 emulator. The entry point is [`scripts/android/emulator-test.sh`](../scripts/android/emulator-test.sh); see [`.github/workflows/android.yml`](../.github/workflows/android.yml) for the exact test-build and signing steps. The emulator tests use debug-signed test builds and are not release artifacts.

### Verify an APK

```bash
bash scripts/android-verify.sh path/to/PassGen-Next-vX.Y.Z-android-arm64-v8a.apk
```

`zipalign`, `aapt2`, and `apksigner` must be on `PATH`, for example by adding `$ANDROID_HOME/build-tools/35.0.0` to it. See [verification.md](verification.md) for user-facing SHA-256 and signing checks.

## Versioning and releases

A release tag has the form `vX.Y.Z`. The Release workflow checks that the tag matches:

- `workspace.package.version` in `Cargo.toml`;
- `versionName` in `android-app/app/build.gradle.kts`;
- a literal Android `versionCode` of at least 2 (maintainers must increment it for each release).

Do not change version fields, create tags, or rewrite release assets for documentation-only changes. The workflow builds Windows ARM64, Windows x64, and Android ARM64-v8a artifacts, validates them, generates `SHA256SUMS.txt` and the SBOM files, and publishes a GitHub Release only if all build jobs succeed.

## Related documentation

- [Verification guide](verification.md)
- [Contributing guide](../CONTRIBUTING.md)
- [Security policy](../SECURITY.md)
- [Changelog](../CHANGELOG.md)
- [v0.2.0 verification record](VERIFICATION-v0.2.0.md)
- [v0.1.0 verification record](VERIFICATION-v0.1.0.md)
