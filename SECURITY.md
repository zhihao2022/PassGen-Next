# Security Policy

[English](SECURITY.md) · [简体中文](SECURITY.zh-CN.md)

## Supported versions

| Version | Security support |
|---|---|
| 0.2.x | Supported. Security fixes are released from this line. |
| 0.1.x | No separate fixes. Upgrade to 0.2.x. |
| Other versions | Not supported. Upgrade to the latest release. |

Only release artifacts published on the [GitHub Releases page](https://github.com/zhihao2022/PassGen-Next/releases) are supported. CI test artifacts and locally built packages are not release builds.

## Reporting a vulnerability

GitHub **Private Vulnerability Reporting** is enabled for this repository. Use the **Security** tab and select **Report a vulnerability** to contact the maintainers privately. If private reporting is unavailable, do not post details in a public issue:

<https://github.com/zhihao2022/PassGen-Next/security/advisories/new>

Do **not** open a public issue containing vulnerability details or a proof of concept. Do **not** include:

- real passwords, clipboard contents, or credentials that could be reused;
- generated passwords that are still in use;
- unredacted logs, screenshots, or crash dumps containing secrets.

Use synthetic test values and redact platform identifiers where they are not relevant. A useful report includes:

- the affected version and platform;
- reproduction steps with secrets removed;
- expected and actual behavior;
- an initial assessment of impact and preconditions.

Maintainers will assess the report, prepare a fix where warranted, and coordinate disclosure after a release is available. Attribution is at the reporter's choice. This project does not promise a fixed response time.

## Threat model

### Goals

PassGen-Next is designed for a trusted device where the operating system itself is not compromised. Within that boundary, it aims to:

- **Reduce accidental clipboard exposure.** After **Copy**, the password is scheduled for clearing after 15, 30, or 60 seconds. Before clearing, the application checks that the clipboard still contains its own value: Windows compares the clipboard sequence number; Android compares a SHA-256 hash.
- **Reduce shoulder-surfing exposure.** Passwords are hidden by default. Both clients require an explicit reveal action (`显示密码`). Android additionally sets `FLAG_SECURE` and hides the password again when the app moves to the background.
- **Reduce retention in clipboard history and cloud sync by default.** Copy operations set platform sensitive-content markers. These are requests; final behavior depends on the operating system, device vendor, and other applications.
- **Reduce sensitive-memory residue.** Rust sensitive buffers use `Zeroizing` and explicit array clearing where possible. Changing any generation parameter invalidates the current password.
- **Prevent backup exfiltration on Android.** The app sets `allowBackup=false` and supplies backup/data-extraction rules that exclude its data.
- **Minimize the Android attack surface.** The release APK declares no permissions, including no network permission, and the release pipeline rejects an APK that declares any permission.

### Explicit non-goals

The following are outside the project's defensive boundary:

- malicious local processes, debuggers, or system-level memory inspection;
- screen capture, recording, remote-desktop observation, or a person looking at a deliberately revealed password;
- keyloggers and other software that captures input outside this application;
- a compromised operating system, driver, firmware, or security product;
- page files, crash dumps, hibernation files, or OS-managed copies;
- the Windows clipboard service and its history/cloud features;
- Android system or OEM behavior that ignores clipboard markers or imposes different background restrictions.

Android-specific non-goals:

- **Rooted devices.** Root tools can read clipboard, process memory, and screen content, and may bypass `FLAG_SECURE`.
- **Malicious input methods or accessibility services.** An IME or accessibility service can observe screen text and input, including passwords typed elsewhere.
- **Authorized screen-capture apps.** `FLAG_SECURE` blocks ordinary screenshot and recording paths, not capture that the user has explicitly authorized, system-level capture, or root tooling.
- **Third-party apps that ignore sensitive markers.** `EXTRA_IS_SENSITIVE` is advisory; a malicious or non-compliant app can ignore it.
- **Android/OEM clipboard implementations.** Background clipboard access, vendor clipboard history, and cloud sync vary by OS version and device.

## Design decisions

- **Operating-system CSPRNG.** Random bytes come from the operating system through `getrandom`. There is no fallback to a userspace PRNG, time seed, or fixed seed.
- **Unbiased mapping.** Random bytes are mapped to the character set with rejection sampling (`T = 256 - (256 mod N)`), avoiding modulo bias. When type constraints are enabled, a complete candidate is generated and checked; incomplete candidates are discarded and regenerated rather than patched by insertion or replacement.
- **Bounded retries.** Generation has attempt and per-candidate batch limits, so a broken random source fails closed instead of looping forever.
- **Zeroization with stated limits.** Sensitive Rust strings and buffers are managed with `Zeroizing` or cleared after use. This does not remove copies held outside the Rust allocation, such as OS, runtime, JVM, GUI, IME, or clipboard-service copies.
- **No persistence, network, or logging.** The application does not write passwords, parameters, or history to disk. It does not make network requests, collect telemetry, or write application logs.
- **Windows clipboard ownership check.** The clipboard token stores only the sequence number captured after `CloseClipboard` — it is read after closing because formats synthesized by the system on close increment the sequence again. At expiry, the sequence number is compared while the clipboard is open, and the clipboard is cleared only when it still matches. If the process crashes or is forcibly terminated before the timer fires, the timer is lost and the password may remain in the clipboard. A microsecond-scale window exists between closing the clipboard and reading the sequence number; if another process writes in that window, the token can be misattributed. The consequence is an erroneous clear, not disclosure.
- **Windows sensitive-content markers.** Copy sets `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`, and `CanUploadToCloudClipboard` as a single fail-closed operation. If marker registration or assignment fails, the copy is aborted. Whether Windows, enterprise policy, or third-party clipboard tools honor the markers is outside the app's control.
- **Hidden by default and invalidation.** A password is not displayed until explicitly revealed. Changing length or character options clears the current password and disables copying until a new password is generated (on Android, a committed slider change applies on release while dragging only previews the value).
- **Minimal dependencies and continuous checks.** The Rust core's direct external dependencies are `getrandom` and `zeroize`; the Windows client uses `windows-sys`. CI runs `cargo audit` and `cargo deny check` in addition to formatting, tests, and Clippy.
- **No independent audit claim.** No independent third-party security audit has been published. This document describes the implementation and its limits; it is not a certification or a guarantee.

## Android platform notes

- **Zero permissions.** The manifest declares no `uses-permission` entries. The release workflow verifies this with `aapt2 dump permissions` and rejects any permission. The app has no `INTERNET` permission and operates offline.
- **Backup disabled.** The manifest sets `allowBackup=false`; the API 31+ data-extraction rules exclude cloud backup and device transfer, and the legacy backup rules exclude the app's root data domain. The app does not persist passwords or generation parameters. This is an application-layer control; it does not protect a rooted device whose filesystem is read directly.
- **`FLAG_SECURE`.** The single Activity sets `FLAG_SECURE`, which blocks ordinary screenshots/recording of its window and prevents plaintext window thumbnails from being stored in the recent-tasks UI. On `onPause`, a revealed password is hidden again. User-authorized capture and root tooling are not blocked.
- **`EXTRA_IS_SENSITIVE`.** On API 29+, copy operations set `ClipDescription.EXTRA_IS_SENSITIVE` to request that the system and other apps exclude the value from clipboard previews, history, and cloud sync. It is a declaration, not encryption or access control. Apps can ignore it, and apps authorized to read the clipboard can still read the value.
- **Ownership check.** Android does not keep a plaintext copy for the timer. It stores a random nonce and the SHA-256 of the UTF-8 password bytes. At expiry, it reads the first text item only while in the foreground, hashes it, and clears the clipboard only on an exact match. A non-match is never cleared because it may be newer user content.
- **Background deferral.** Android 10+ restricts clipboard reads by background apps. PassGen-Next does not read or clear the clipboard while backgrounded and does not start a background service to bypass the restriction. If a timer expires in the background, the task is retained and retried after `onResume`. If the clipboard cannot be read after bounded foreground retries, the app does not guess: it discards the task and asks the user to clear the clipboard manually.
- **Process exit.** On genuine destruction (`onDestroy` while finishing), pending callbacks are cancelled and the stored hash/nonce are discarded, but the clipboard is not forcibly cleared because ownership can no longer be confirmed. If the process exits before the timer fires, the password may remain in the system clipboard until overwritten or cleared manually. On configuration changes such as rotation, the guard (`ClipboardGuard`) is retained — pending tasks keep timing and can still clear after the app returns to the foreground, and the retained guard holds only the application context, a nonce, and the content hash; the recreated Activity does not retain the password and must generate a new one.
- **Read/compare/clear race.** Android provides no atomic compare-and-clear API. Reading the text, hashing it, and calling `clearPrimaryClip()` are separate steps. If another process writes between the read and the clear, the app may clear the newly written value. The window is very short, and the result is an erroneous clear rather than disclosure.
- **Unavoidable copies.** Kotlin `String` is immutable and cannot be zeroized. The app avoids storing plaintext in fields and clears byte-array copies it owns, but `TextView`, the IME, the JVM/GC, and the system clipboard service can retain their own copies. Rust-side buffers are cleared, but crash dumps, page files, and other-process memory reads remain outside the app's control.

## Release signing

### Android

Release APKs are signed with the project's fixed release key. The key is not stored in the repository; it is injected into the release workflow from CI secrets. The workflow verifies the signing certificate's SHA-256 fingerprint against the pinned public value and refuses to publish on a mismatch.

The authoritative certificate output is the `apksigner-cert.txt` asset attached to each release. For v0.2.1, the certificate is:

```text
Signer #1 certificate DN: CN=PassGen-Next, O=PassGen-Next, C=CN
Signer #1 certificate SHA-256 digest: 1c3ae2dfe08184d19421b0f6fff5a121067dd81129cde1720b6af2153c58d5b2
```

The colon-separated form is:

```text
1C:3A:E2:DF:E0:81:84:D1:94:21:B0:F6:FF:F5:A1:21:06:7D:D8:11:29:CD:E1:72:0B:6A:F2:15:3C:58:D5:B2
```

Future releases must keep the same signing key and `applicationId` (`com.zhihao2022.passgennext`) to support in-place upgrades. Android rejects an update signed by a different key. Do not uninstall a legitimate installation just to install a same-named APK from another source.

### Windows

Windows executables are **not Authenticode-signed**. Windows will not show a verified publisher, and SmartScreen may warn about an unknown publisher. This is expected. Verify the SHA-256 against `SHA256SUMS.txt`, and obtain the file from this repository's Releases page.

### Integrity versus identity

A matching SHA-256 proves that a file is byte-for-byte the file referenced by the checksum. It does **not** prove who published it: anyone who can replace both the file and the checksum can produce a matching pair. Likewise, an APK signature proves continuity with the project's release key, not that the software has been audited or is free of defects. Detailed verification commands are in [docs/verification.md](docs/verification.md).

## User guidance

- Use the app on a device you trust that is free of malicious local software, including a trusted input method.
- Paste the password into its destination promptly. Do not rely on automatic clearing as a guarantee.
- On Android, if you background or exit the app before the timer fires, clear the clipboard manually after pasting.
- Reveal a password only when necessary, be aware of your surroundings while it is visible, and re-hide it promptly afterwards.
- After pasting, consider overwriting the clipboard with unrelated content.
- PassGen-Next generates passwords; it does not store or manage them. Save generated passwords in a password manager.

This policy applies to the current 0.2.x release line. Security-relevant changes are recorded in the release notes.
