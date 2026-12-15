# Contributing to PassGen-Next

PassGen-Next is a focused password generator, not a password manager. Contributions should preserve that scope: offline operation, native platform clients, a shared Rust core, minimal dependencies, and no storage of generated passwords or usage history.

## Before you start

- **Security issues:** do not open a public issue. Use [private vulnerability reporting](https://github.com/zhihao2022/PassGen-Next/security/advisories/new) as described in [SECURITY.md](SECURITY.md).
- **Bugs and feature requests:** use the GitHub issue forms. Include the version, platform, and sanitized reproduction steps. Never include real passwords, clipboard contents, or unredacted logs.
- **Large changes:** open an issue first so the scope and platform impact can be discussed. Small fixes and documentation corrections can go directly to a pull request.

## Development setup

Build and test instructions are in [docs/build.md](docs/build.md). The short version:

```powershell
cargo fmt --all -- --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo audit
cargo deny check
```

For Android changes, also run the Gradle unit tests and lint:

```powershell
cd android-app
.\gradlew.bat :app:testDebugUnitTest :app:lintDebug
```

Android instrumentation tests run through the CI workflow because they require an emulator. See [docs/build.md](docs/build.md) for the toolchain and native-library build steps.

## Design constraints

Please keep these properties intact:

- no network requests, telemetry, analytics, or application logging;
- no persistence of passwords, generation parameters, or history;
- no password-manager features such as vaults, accounts, sync, or cloud storage;
- use the operating system cryptographic random source; do not add a weak or fallback PRNG;
- do not weaken clipboard, `FLAG_SECURE`, backup, permission, or zeroization protections;
- keep sensitive data out of logs, exceptions, screenshots, test output, and repository files;
- do not add a release signing key, keystore, password, token, or other secret to the repository;
- keep Windows and Android behavior aligned where the shared core defines it, and document intentional platform differences.

New dependencies need a clear reason, a compatible license, and a security review appropriate to a small offline utility. Avoid UI frameworks or large runtime dependencies when the platform's native controls are sufficient.

## Pull requests

A good pull request:

- is focused on one problem;
- explains the user-visible behavior and any security or platform implications;
- includes tests for logic changes and updates documentation for user-visible changes;
- keeps generated artifacts, build output, keystores, and local configuration out of the commit;
- does not bump release versions, create tags, or publish artifacts. Version bumps and releases are maintainer release steps.

For security-sensitive changes, describe the threat model and the failure behavior explicitly. Avoid claims such as "fully secure", "zero risk", or "military-grade"; document what the code actually enforces and what it cannot.

## Commit style

Use short, imperative commit subjects. Examples:

```text
Fix Android clipboard retry after resume
Document Windows PE verification
Add ARM64 build check
```

## License

By contributing, you agree that your contributions are licensed under the project's [MIT License](LICENSE). No separate contributor license agreement is required.

## Review

Maintainers review contributions on a best-effort basis. A pull request may be declined if it expands the project beyond password generation, adds unnecessary dependencies, weakens a documented security boundary, or cannot be verified on the supported platforms.
