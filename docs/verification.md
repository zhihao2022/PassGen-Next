# Verifying downloads

Official PassGen-Next builds are published only under [GitHub Releases](https://github.com/zhihao2022/PassGen-Next/releases). Releases from v0.2.0 onward provide the platform artifacts plus `SHA256SUMS.txt`, `apksigner-cert.txt`, SBOM files, and third-party license information. v0.1.0 used a per-file `.sha256` asset instead.

Verification answers two separate questions:

1. **Integrity:** is this file byte-for-byte the artifact listed by the release?
2. **Signing identity:** for Android, was this APK signed by the project's release key?

Neither check is a security audit. See [SECURITY.md](../SECURITY.md) for the threat model and limitations.

## Reference values for v0.2.1

These values are for **v0.2.1 only**. For any other version, download that release's `SHA256SUMS.txt` and `apksigner-cert.txt`; artifact names include the version.

| Artifact | Size (bytes) |
|---|---:|
| `PassGen-Next-v0.2.1-windows-arm64.exe` | 149,504 |
| `PassGen-Next-v0.2.1-windows-x64.exe` | 153,600 |
| `PassGen-Next-v0.2.1-android-arm64-v8a.apk` | 371,918 |

The exact `SHA256SUMS.txt` content for v0.2.1 is:

```text
779a12e18c38b9dc36b03056d7b58735994864f41880a2e76d4bc67c22aec113  PassGen-Next-v0.2.1-windows-arm64.exe
a9b3987f2019de520aea271d732d70ca59a0ad0b86e1ca332c87d0a8811dbb86  PassGen-Next-v0.2.1-windows-x64.exe
79ff345413bda00b80a45172d649a43b27e78ca21b0917c18aa2b6d8d0c61121  PassGen-Next-v0.2.1-android-arm64-v8a.apk
```

## SHA-256 verification

Download `SHA256SUMS.txt` and the artifacts you need into the same directory. The PowerShell example verifies every listed file that is present and skips the rest, so it works whether you downloaded one platform or all three.

### Windows (PowerShell)

```powershell
Get-Content .\SHA256SUMS.txt

$expected = @{}
Get-Content .\SHA256SUMS.txt | ForEach-Object {
    if ($_ -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
        $expected[$Matches[2]] = $Matches[1].ToLowerInvariant()
    }
}

$ok = $true
$checked = 0
foreach ($name in $expected.Keys) {
    if (-not (Test-Path -LiteralPath $name)) {
        Write-Output "SKIP      $name (not downloaded)"
        continue
    }
    $checked++
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $name).Hash.ToLowerInvariant()
    if ($actual -eq $expected[$name]) {
        Write-Output "OK        $name"
    } else {
        Write-Output "MISMATCH  $name"
        $ok = $false
    }
}
if ($checked -eq 0) { throw "No artifact listed in SHA256SUMS.txt was found" }
if (-not $ok) { throw "SHA-256 verification failed" }
```

### Linux and macOS

```bash
sha256sum -c SHA256SUMS.txt
```

On macOS, use `shasum -a 256 -c SHA256SUMS.txt` if `sha256sum` is not installed. Note that `sha256sum -c` checks every listed file, so download all three artifacts first or filter `SHA256SUMS.txt` to the files you have (the PowerShell example above does this filtering for you).

If any file reports a mismatch, do not run or install it. Delete the downloaded files and download again from the official release page. If the mismatch persists, report it without attaching real passwords or other sensitive data.

## Windows Authenticode status

Windows executables are **not Authenticode-signed**. `Get-AuthenticodeSignature` will report `NotSigned` and no signer certificate:

```powershell
Get-AuthenticodeSignature .\PassGen-Next-v0.2.1-windows-arm64.exe |
    Format-List Status, StatusMessage, SignerCertificate
```

SmartScreen may therefore show an unknown-publisher warning. A matching SHA-256 confirms integrity relative to `SHA256SUMS.txt`, but it does **not** establish publisher identity: anyone able to replace both the file and the checksum file could produce a matching pair. Treat the GitHub Releases page itself as part of your trust decision.

## Android APK signature verification

The APK is signed with the project's fixed release key. Use `apksigner` from Android SDK build-tools (the release pipeline uses build-tools 35.0.0):

```powershell
apksigner verify --verbose --print-certs .\PassGen-Next-v0.2.1-android-arm64-v8a.apk
```

On Linux or macOS, use the same command with `./PassGen-Next-v0.2.1-android-arm64-v8a.apk`. On Windows the SDK tool may be `apksigner.bat`. Add the SDK build-tools 35.0.0 directory to `PATH` (`$ANDROID_HOME/build-tools/35.0.0` on Linux/macOS, `%ANDROID_HOME%\build-tools\35.0.0` on Windows) or invoke the tool by full path.

The signer output must include:

```text
Signer #1 certificate DN: CN=PassGen-Next, O=PassGen-Next, C=CN
Signer #1 certificate SHA-256 digest: 1c3ae2dfe08184d19421b0f6fff5a121067dd81129cde1720b6af2153c58d5b2
```

In colon-separated form, the pinned certificate SHA-256 fingerprint is:

```text
1C:3A:E2:DF:E0:81:84:D1:94:21:B0:F6:FF:F5:A1:21:06:7D:D8:11:29:CD:E1:72:0B:6A:F2:15:3C:58:D5:B2
```

`apksigner` also prints SHA-1 and MD5 digests. Use the **SHA-256** digest for identity. Compare the output with both:

- the `apksigner-cert.txt` asset attached to the same release;
- the pinned SHA-256 fingerprint above.

If the certificate fingerprint does not match, do not install the APK. A future official release must use the same signing key and `applicationId` (`com.zhihao2022.passgennext`) to upgrade an existing installation. An APK signed by a different key cannot update an installed PassGen-Next app.

The signature proves continuity with the project's release key. It does not prove that the software has been independently audited or is free of defects.

### Optional: permission check

The release APK declares zero permissions. To inspect the packaged manifest:

```powershell
aapt2 dump permissions .\PassGen-Next-v0.2.1-android-arm64-v8a.apk
```

No `uses-permission` entries should be listed.

## Release support files

| Asset | Contents |
|---|---|
| `SHA256SUMS.txt` | SHA-256 digests of the three platform artifacts |
| `apksigner-cert.txt` | `apksigner verify --print-certs` output for the release APK |
| `sbom-rust.cdx.json` | CycloneDX 1.5 JSON describing Rust dependencies from `Cargo.lock` |
| `sbom-android-dependencies.txt` | Gradle `releaseRuntimeClasspath` dependency report |
| `THIRD_PARTY_LICENSES.md` | Third-party license notices for linked dependencies |

## Reporting a problem

- For a non-sensitive download or packaging problem, open an issue using the repository's bug report form. Do not attach real passwords or unredacted clipboard contents.
- For a suspected vulnerability, use [private vulnerability reporting](https://github.com/zhihao2022/PassGen-Next/security/advisories/new) as described in [SECURITY.md](../SECURITY.md).
