# Documentation assets

These files are documentation-only. They do not replace the application icons or any resource shipped in the Windows or Android clients.

## Files

- **`logo.svg`** — a self-contained vector mark derived from the existing PassGen-Next key icon and its teal `#0F766E` background. It has no external fonts, images, or theme-dependent colors, so it remains legible on GitHub's light and dark themes.
- **`screenshot-windows.png`** — the official v0.2.1 Windows ARM64 executable running on Windows 11 ARM64, captured from the window itself (`PrintWindow`). It shows the generated-password state with the password masked by the fixed dot string; no plaintext password, desktop, taskbar, account name, or personal files are shown.
- **Android screenshot — not yet captured.** The signed release APK sets `FLAG_SECURE`, which blocks ordinary screenshot capture by design, and no emulator host-window capture of the signed ARM64 build was obtained for this documentation pass. Until a real-device capture (or an isolated test build that does not weaken the release build) is available, the READMEs show no Android image rather than a fabricated one.

## Sensitive content

The Windows screenshot shows only the masked (dot-string) state; the generated value used for the capture was never revealed, copied, or used for any account, and the application was closed after capture. It contains only the application window; no notification shade, account name, host path, or other personal information is visible.

## Reproduction rules

- Use an actual release binary or an isolated test build; do not mock the interface.
- Do not weaken `FLAG_SECURE`, clipboard protections, permissions, or backup settings in a release build to obtain a screenshot.
- Do not show a password that is in use, a real clipboard value, or any personal/system-sensitive data.
- Capture only the application surface and keep the image dimensions reasonable for the README.
