<!-- 维护者提示（发版前删除或忽略本行）：后续版本打 tag 前，请将本文件中的版本号与资产清单更新为对应 tag，资产文件名须与 release.yml 产出一致。 -->

# PassGen-Next v0.2.1

PassGen-Next v0.2.1 是 v0.2.0 的修复版本：在保留 v0.1.0/v0.2.0 全部功能的基础上，修复 Android 端文字不可见的问题（主题色解析错误），并为 Windows 与 Android 增加应用图标。密码生成全程离线：无网络、无遥测、不落盘；剪贴板带敏感标记并定时自动清除。密码生成全程离线：无网络、无遥测、不落盘；剪贴板带敏感标记并定时自动清除。

## 正式资产

| 资产 | 平台 | 说明 |
|---|---|---|
| `PassGen-Next-v0.2.1-windows-arm64.exe` | Windows ARM64（Windows 11 on ARM64） | 免安装单文件，直接运行 |
| `PassGen-Next-v0.2.1-windows-x64.exe` | Windows x64（64 位 Windows） | 免安装单文件，直接运行 |
| `PassGen-Next-v0.2.1-android-arm64-v8a.apk` | Android ARM64-v8a（Android 10 / API 29+） | 正式签名 APK，覆盖安装保持同一应用与签名 |

完整性校验与随附文件：

- `SHA256SUMS.txt`：三个正式资产的 SHA-256（覆盖上表三件套）。
- `sbom-rust.cdx.json`：Rust 依赖 SBOM（CycloneDX 1.5 JSON，由 `Cargo.lock` 生成）。
- `sbom-android-dependencies.txt`：Android 依赖清单（Gradle `releaseRuntimeClasspath`）。
- `THIRD_PARTY_LICENSES.md`：第三方许可证声明。
- `apksigner-cert.txt`：正式 APK 的签名证书指纹输出（`apksigner verify --print-certs`），是核对 APK 签名身份的权威依据。

校验示例（PowerShell，Windows 资产）：

```powershell
Get-FileHash .\PassGen-Next-v0.2.1-windows-x64.exe -Algorithm SHA256
```

比对结果应与 `SHA256SUMS.txt` 中同名行的哈希一致。Linux / macOS 可用 `sha256sum -c SHA256SUMS.txt`。

## 签名说明

- Android APK 由项目专用固定密钥签名；请以同包附件 `apksigner-cert.txt` 中的证书 SHA-256 指纹为准核对身份。
- Windows EXE **未**做 Authenticode 数字签名，SmartScreen 可能提示未知发布者；请务必用 `SHA256SUMS.txt` 核对完整性，并确认下载来源为本仓库 Release。

## 已知限制

- Android x86_64 构建仅供 CI / 模拟器测试，不在本 Release 资产内。
- 剪贴板定时清除是尽力而为：Windows 端最终是否纳入剪贴板历史/云同步以系统设置为准；Android 端应用退出进程后、定时清除触发前，密码可能仍滞留在系统剪贴板中，请尽快粘贴并等待自动清除（或手动清除）。完整威胁模型与不防御范围见仓库 `SECURITY.md`。
- 本程序不保存密码：生成后请存入你的密码管理器。

安全特性与完整说明见仓库 `README.md` 与 `SECURITY.md`。
