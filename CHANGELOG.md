# Changelog

Notable changes to PassGen-Next. Dates are the GitHub Release publication dates (UTC).

## [Unreleased]

### Added

- Added a contributing guide, dedicated build and download-verification documentation, issue forms, and documentation assets.
- Added an English security policy alongside the existing Chinese policy; private vulnerability reporting is enabled on the repository.

### Changed

- Reorganized the project documentation around an English default README with a Simplified Chinese translation, a consistent brand header, download links, a Windows client screenshot, and clearer platform differences.

No application source, dependencies, application identifiers, signing keys, build configuration, or release workflow were changed in this documentation pass.

## [0.2.1] - 2026-12-15

### Added

- Application icons for the Windows and Android clients.

### Fixed

- Android text could be invisible because theme color resources were resolved as raw resource IDs. The client now resolves the actual colors through the theme.

[Compare v0.2.0...v0.2.1](https://github.com/zhihao2022/PassGen-Next/compare/v0.2.0...v0.2.1)

## [0.2.0] - 2026-12-15

### Added

- Android ARM64-v8a client using native Android Views, with the shared Rust core exposed through JNI.
- Windows x64 portable executable alongside the existing Windows ARM64 build.
- Android protections: zero declared permissions, disabled backup and data extraction, `FLAG_SECURE`, background hiding, and clipboard ownership checks.
- Release pipeline for signed Android APKs, `SHA256SUMS.txt`, CycloneDX Rust SBOM, Android dependency inventory, third-party license notices, and APK signing-certificate output.
- Windows ARM64/x64 CI coverage and Android emulator instrumentation coverage.

### Changed

- Android version metadata moved to `versionCode` 2 / `versionName` 0.2.0 for the multi-platform release.

[Compare v0.1.0...v0.2.0](https://github.com/zhihao2022/PassGen-Next/compare/v0.1.0...v0.2.0)

## [0.1.0] - 2026-12-15

### Added

- Initial public release: a native Windows ARM64 password generator built with Rust and Win32 (`windows-sys`).
- Password lengths from 4 to 128, selectable uppercase/lowercase/digit/symbol sets, optional exclusion of `0O1lIo`, and optional per-type constraints.
- Constraint-aware entropy estimation, hidden-by-default password display, and automatic invalidation after parameter changes.
- Clipboard copy with Windows sensitive-content markers and 15/30/60-second automatic clearing with sequence-number ownership checks.
- Offline operation with no password history or persistence.
- CI checks and PE validation, local dynamic GUI/clipboard testing (see `docs/dynamic-test-report.md`), and a portable release executable.

## Release and CI notes

- **v0.2.1:** the separate Release workflow completed successfully and published the Windows ARM64, Windows x64, and Android ARM64-v8a artifacts. The Windows CI run for the tag commit passed. The Android CI run triggered by the tag (`49496774453`) failed two emulator clipboard assertions on its first attempt; a rerun of the same commit (attempt 2) passed with `OK (8 tests)`, as had the same commit's earlier main-branch run. The failures match the window-focus flake pattern in those two tests described in `b06863e`; both attempts ran the same commit, so there was no code change between them.

[Unreleased]: https://github.com/zhihao2022/PassGen-Next/compare/v0.2.1...main
[0.2.1]: https://github.com/zhihao2022/PassGen-Next/releases/tag/v0.2.1
[0.2.0]: https://github.com/zhihao2022/PassGen-Next/releases/tag/v0.2.0
[0.1.0]: https://github.com/zhihao2022/PassGen-Next/releases/tag/v0.1.0
