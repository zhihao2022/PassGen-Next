<div align="center">
  <a href="https://github.com/zhihao2022/PassGen-Next">
    <img src="docs/assets/logo.svg" width="88" height="88" alt="PassGen-Next logo">
  </a>
  <h1>PassGen-Next</h1>
  <p><strong>Lightweight. Native. Offline.</strong></p>
  <p>A focused password generator for Windows and Android.<br>
  Built with Rust. No account, no network, no stored passwords.</p>

  <p><a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a></p>

  <p>
    <a href="https://github.com/zhihao2022/PassGen-Next/releases/latest"><img src="https://img.shields.io/github/v/release/zhihao2022/PassGen-Next?style=flat-square&amp;label=release&amp;color=0F766E" alt="Latest release"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0F766E?style=flat-square" alt="MIT License"></a>
    <a href="https://github.com/zhihao2022/PassGen-Next/actions/workflows/ci.yml"><img src="https://github.com/zhihao2022/PassGen-Next/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
    <a href="#download"><img src="https://img.shields.io/badge/Windows-ARM64%20%7C%20x64-0078D4?style=flat-square" alt="Windows ARM64 and x64"></a>
    <a href="#download"><img src="https://img.shields.io/badge/Android-ARM64-0F766E?style=flat-square" alt="Android ARM64"></a>
  </p>

  <p>
    <a href="https://github.com/zhihao2022/PassGen-Next/releases/latest"><img src="https://img.shields.io/badge/Download-Latest_release-0F766E?style=for-the-badge&amp;logo=github&amp;logoColor=white" alt="Download the latest release"></a>
  </p>
</div>

## Overview

PassGen-Next generates passwords locally on Windows and Android. It is intentionally **not a password manager**: there is no vault, account, sync, or password history. Generate a password, copy it, and store it in the password manager you already use.

The Windows client is a native Win32 application. The Android client uses native Android views. Both share the same Rust core for character-set selection, constraints, randomness, and entropy estimation. The application does not make network requests and does not collect telemetry.

It is a small utility that runs entirely on the device and stores nothing; the source code is open for inspection. The current application interface is in Simplified Chinese.

## Screenshots

<p align="center">
  <img src="docs/assets/screenshot-windows.png" width="720" alt="PassGen-Next running on Windows 11 ARM64">
</p>
<p align="center"><sub>Windows 11 ARM64 · v0.2.1</sub></p>

<p align="center"><sub>No Android screenshot yet: release builds set <code>FLAG_SECURE</code>, which blocks screen capture. We have not used a mock-up in its place.</sub></p>

## Features

- **Length from 4 to 128 characters**, with 32 as the default.
- **Configurable character sets** — uppercase letters, lowercase letters, digits, and 32 ASCII symbols can be enabled independently.
- **Type constraints** — optionally require at least one character from every selected type. The option is enabled by default on both platforms, and impossible combinations are rejected.
- **Ambiguous-character filter** — optionally exclude `0O1lIo` to make passwords easier to read and transcribe.
- **Live entropy estimate** — updates when the length or character sets change and accounts for the active type constraints.
- **Hidden by default** — the generated password is masked until explicitly revealed. The mask is a fixed 12-dot string and does not reveal the password length.
- **Automatic invalidation** — changing any generation parameter discards the previous password (on Android, a slider change takes effect when released).
- **Clipboard handling** — copy with a 15, 30, or 60-second auto-clear timer. The app checks that the clipboard still holds its own value before clearing, and marks copied content as sensitive so the system can exclude it from history and cloud sync.
- **No password storage** — passwords, parameters, and usage history are not persisted.

### Platform notes

**Windows**
- Native Win32 interface built on `windows-sys`.
- Clipboard sequence-number ownership check; the app attempts to clear an owned value when the window closes.
- Auto-clear is best effort and depends on the clipboard not being replaced. A crash or forced exit before the timer can leave the password in the clipboard.

**Android**
- Native Android Views written in Kotlin.
- `FLAG_SECURE`, zero declared permissions, and backup disabled; a revealed password is hidden when the app moves to the background.
- Auto-clear is deferred while backgrounded. An app process that exits before the timer fires can leave the password in the system clipboard.

## Download

Official builds are published only on the [GitHub Releases page](https://github.com/zhihao2022/PassGen-Next/releases/latest).

| Platform | Artifact | Verification status |
|---|---|---|
| Windows 11 ARM64 | Portable `.exe` | Native Windows 11 ARM64 CI runner |
| Windows x64 | Portable `.exe` | Current GitHub-hosted x64 runner |
| Android ARM64-v8a | Signed `.apk` | Requires Android 10 (API 29)+; CI-tested on an API 35 x86_64 emulator — ARM64 real-device verification pending |

- Windows builds are single portable executables; no installer is required.
- The Android APK is signed with the project release key and can be installed directly after allowing installation from this source when prompted.
- Android x86_64 builds are used only for CI emulator testing. They are not published as release downloads.
- There is no stated minimum Windows version. The x64 build is exercised on GitHub Actions' current Windows runner, and the ARM64 build on a native Windows 11 ARM64 runner; older Windows releases have not been separately validated. Android `minSdk` is 29 (Android 10).

At v0.2.1, the published artifact sizes are:

| Artifact | Size |
|---|---|
| Windows ARM64 `.exe` | 149,504 bytes (146 KiB) |
| Windows x64 `.exe` | 153,600 bytes (150 KiB) |
| Android ARM64-v8a `.apk` | 371,918 bytes (approx. 363 KiB) |

## Quick start

1. Open the [latest release](https://github.com/zhihao2022/PassGen-Next/releases/latest) and download the artifact for your platform.
2. On Windows, run the `.exe` directly (SmartScreen may show an unknown-publisher warning because the exe is not Authenticode-signed — see the verification note below). On Android, open the `.apk` and allow installation from this source when prompted.
3. Choose a length and the character sets you need. Leave the type constraint enabled unless you have a reason to disable it.
4. Select **生成密码** (Generate password). The application UI is in Simplified Chinese.
5. Reveal the password with **显示密码** (Show password) only if necessary, then copy it with **复制密码** (Copy password) and paste it into the destination.
6. Store the password in your password manager. PassGen-Next does not keep a copy.

> **Verify your download.** Windows executables are **not Authenticode-signed**, so SmartScreen may show an unknown-publisher warning. Compare the file's SHA-256 with `SHA256SUMS.txt`. The Android APK is signed; compare its certificate SHA-256 with `apksigner-cert.txt`. File hashes prove integrity, not publisher identity. Full commands are in [docs/verification.md](docs/verification.md).

## Security and privacy

- **Offline by design.** The application does not make network requests. The Android release declares no permissions at all, not even `INTERNET`. There is no telemetry or logging.
- **Operating-system randomness.** Passwords are generated with the OS cryptographic random source through `getrandom`, using rejection sampling to avoid modulo bias. When type constraints are enabled, incomplete candidates are discarded and regenerated rather than patched by insertion or replacement.
- **Sensitive-data handling.** Rust buffers use `zeroize`-based clearing where possible. Changing parameters invalidates the current password.
- **Clipboard clearing is best effort.** It depends on the operating system, application lifecycle, and other clipboard software. On Android, a process that exits before the timer fires can leave the value in the system clipboard. On Windows, a crash or forced termination before the timer has the same effect. On both platforms, a user or another app can replace the content first.
- **Sensitive markers are not access control.** The Windows clipboard formats and Android `EXTRA_IS_SENSITIVE` flag are requests to the system and other applications. They are not encryption, permissions, or a guarantee that a value will be excluded from clipboard history.
- **Memory clearing is incomplete by nature.** Zeroization cannot remove copies held by the OS, crash dumps, page files, the JVM/GC, GUI controls, input methods, or the system clipboard service.
- **Compromised systems are out of scope.** PassGen-Next does not defend against a compromised operating system, root access, debuggers, malicious input methods or accessibility services, screen capture, or memory inspection. The Windows executable is not Authenticode-signed, and no independent third-party security audit has been published.

The complete threat model, Android lifecycle details, signing information, and reporting process are in [SECURITY.md](SECURITY.md). Please read it before relying on the clipboard or memory protections.

## Architecture

```text
passgen-core                 shared Rust generation core
├── passgen-windows          native Win32 client (windows-sys)
│   └── PassGen-Next.exe
└── passgen-android          Rust JNI bridge (cdylib)
    └── android-app          native Android client (Kotlin Views)
        └── PassGen-Next.apk
```

- `passgen-core` contains character-set construction, constraint validation, rejection sampling, and entropy estimation. It contains no platform APIs and forbids `unsafe` code.
- `passgen-windows` is a native Win32 GUI built directly on `windows-sys`.
- `passgen-android` exposes the shared core through a small hand-written JNI interface.
- `android-app` is a native Android client using platform views, with no production AndroidX or Compose UI dependency.

## Build, contribute, and license

- **Build from source:** [docs/build.md](docs/build.md)
- **Contributing:** [CONTRIBUTING.md](CONTRIBUTING.md)
- **Security policy:** [SECURITY.md](SECURITY.md)
- **Changelog:** [CHANGELOG.md](CHANGELOG.md)
- **License:** [MIT](LICENSE)
