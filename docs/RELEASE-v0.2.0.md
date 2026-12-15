# PassGen-Next v0.2.0 发行说明底稿

> 历史底稿：本文仅对应 v0.2.0；当前发行资产以 GitHub Releases 为准。

> 状态：正式发行说明底稿（证书指纹已回填；体积与实测数字以 Release 附件为准，
> Android ARM64 真机结论待发布后维护者补验）。正式 Release 页文案以 `.github/release-notes.md` 为准
> （本文件为同内容底稿与校验细节备忘，两者资产清单保持一致）。

## 概要

v0.2.0 在保留 v0.1.0 全部既有功能基础上发行多平台正式构建：

- 新增 **Windows x64** 正式资产，与既有 **Windows ARM64** 并行发行；
- 新增 **Android ARM64-v8a** 正式资产（Android 10 / API 29+），与 Windows 端共用同一密码生成核心规则；
- 正式发布完全由 tag（`v0.2.0`）触发的 `.github/workflows/release.yml` 构建：任一平台构建失败则不创建 Release。

核心体验（与 v0.1.0 一致的既有功能）：

- 密码长度 4–128（默认 32）；小写 / 大写 / 数字 / 符号可单独勾选，选定类别保证至少出现一次（Android 端有独立开关，默认开启）；
- 可排除易混淆字符 `0O1lIo`；
- 熵实时显示；
- 复制后 15 / 30 / 60 秒定时清除剪贴板并带敏感标记；
- 密码默认隐藏；参数变更即失效，必须重新生成；
- 全程离线：不联网、无遥测、无日志、不落盘保存密码。

## 资产表

| 资产 | 内容 | 校验来源 |
|---|---|---|
| `PassGen-Next-v0.2.0-windows-arm64.exe` | Windows ARM64 免安装单文件（原生 `windows-11-arm` runner 构建，PE Machine `0xAA64`） | `SHA256SUMS.txt` |
| `PassGen-Next-v0.2.0-windows-x64.exe` | Windows x64 免安装单文件（`windows-latest` runner 构建，PE Machine `0x8664`） | `SHA256SUMS.txt` |
| `PassGen-Next-v0.2.0-android-arm64-v8a.apk` | Android ARM64-v8a 正式签名 APK（仅含 `lib/arm64-v8a/libpassgen_android.so`，16KB 页对齐、零权限） | `SHA256SUMS.txt` + `apksigner-cert.txt` |
| `SHA256SUMS.txt` | 上述三个正式资产的 SHA-256（`sha256sum` 兼容格式） | — |
| `sbom-rust.cdx.json` | Rust 外部 crate 的 CycloneDX 1.5 SBOM（含 name/version/purl/licenses） | — |
| `sbom-android-dependencies.txt` | Android Gradle 依赖清单（`releaseRuntimeClasspath`） | — |
| `THIRD_PARTY_LICENSES.md` | 第三方许可证声明（仓库根提交版本，随发布检查其快照与对应 tag 一致） | — |
| `apksigner-cert.txt` | `apksigner verify --print-certs` 输出（证书 SHA-256 指纹） | — |

明确不在正式资产内的内容：Android x86_64 测试 APK（仅 CI 测试构建）。

## 校验方法

Windows（PowerShell）：

```powershell
Get-FileHash .\PassGen-Next-v0.2.0-windows-arm64.exe -Algorithm SHA256
Get-FileHash .\PassGen-Next-v0.2.0-windows-x64.exe -Algorithm SHA256
```

与 `SHA256SUMS.txt` 对应行逐一比对。Linux/macOS（或装有 `sha256sum` 的环境）：

```sh
sha256sum -c SHA256SUMS.txt
```

Android：先用 `SHA256SUMS.txt` 核对 APK 文件完整性，再用签名指纹核对身份：

```sh
apksigner verify --print-certs PassGen-Next-v0.2.0-android-arm64-v8a.apk
```

输出中的证书 SHA-256 指纹须与附件 `apksigner-cert.txt` 一致，且与下节公布的正式指纹一致。

## 签名说明

- **Android APK**：由项目专用固定密钥签名。正式证书 SHA-256 指纹：
  `1C:3A:E2:DF:E0:81:84:D1:94:21:B0:F6:FF:F5:A1:21:06:7D:D8:11:29:CD:E1:72:0B:6A:F2:15:3C:58:D5:B2`
  （与发布构建的 `apksigner-cert.txt` 附件输出一致。后续正式版
  须保持同一密钥与 applicationId 才可覆盖安装；指纹变化即视为不同签名，系统将拒绝覆盖。）
- **Windows EXE**：**未做 Authenticode 数字签名**，不显示数字签名发布者，SmartScreen
  可能出现未知发布者提示。如实说明：完整性与来源以同包 `SHA256SUMS.txt` 和本仓库
  Release 页为准，不要仅因提示外观像「官方安装程序」降低核查标准。

## 已知限制 / 未验证项

- **剪贴板（Windows）**：敏感标记是向系统声明不纳入剪贴板历史/云同步，最终行为以
  系统设置与第三方剪贴板工具为准；定时清除前的序列号登记瞬间存在微秒级竞态
  （极端情况下可能误清，概率可忽略，后果是误清而非泄密）。
- **剪贴板（Android）**：`EXTRA_IS_SENSITIVE` 仅是请求系统/应用勿将内容纳入预览、
  历史或云同步的声明，不是加密或访问控制；应用退到后台期间不读不清剪贴板，
  回到前台后延迟重试到期清除；若进程在到期前退出，待清除任务被丢弃，密码会滞留在
  系统剪贴板直至被覆盖或用户手动清除——请尽快粘贴并等待/手动清除。读后比对清除
  存在非原子的竞态窗口（后果同上，可能误清新内容）。
- **内存残留**：Rust 侧敏感缓冲区使用后清零；Android 端 Kotlin `String` 不可变、
  UI 控件（TextView）内部副本、输入法与系统剪贴板服务的副本无法被应用完全擦除，
  待 GC / 系统回收。已 root 设备、恶意输入法/无障碍服务、已授权的截屏类应用等
  按 `SECURITY.md` 的威胁模型不在防御范围内。
- **实机验证状态（v0.2.0）**：Windows ARM64 已在本机完成原生动态测试；Windows x64 与
  Android 以 GitHub Actions 原生 Runner/模拟器结果为准（见 Actions 运行记录）；
  Android ARM64 真机未验证，发布后由维护者补验，结论不预填。
- **体积/性能数字**：以本 Release 附件的实际文件大小与 `SHA256SUMS.txt` 为准，
  构建实测数字见 `docs/VERIFICATION-v0.1.0.md` 的 v0.1.0 记录与后续更新。

## 升级说明

- Windows：直接用新版 exe 替换旧文件，无安装状态可迁移（程序不保存任何数据）。
- Android：同一签名 + 同一 applicationId 的正式版可覆盖安装升级；如签名指纹与上节
  公布值不一致，请勿覆盖安装并按 `SECURITY.md` 报告渠道反馈。
- CI 测试产物（未签名 `-unsigned` APK、Android x86_64 测试 APK）不是正式发行，
  正式分发只认本 Release 附件。

## 待回填清单（发布前逐项核销）

- [x] 正式证书 SHA-256 指纹已回填（与 `apksigner-cert.txt` 一致）。
- [x] 实机状态已如实标注（Android ARM64 真机待发布后维护者验收，不预填结论）。
- [x] 体积/性能以 Release 附件实测为准，不预填未验证数字。
- [ ] 核对 `THIRD_PARTY_LICENSES.md` 已为 v0.2.0 依赖快照（仓库根提交版本将被
      `release.yml` 原样打包；若仍是 v0.1.0 快照，须在打 tag 前重新生成并提交）。

安全细节、不防御范围与漏洞报告方式见仓库 `SECURITY.md`；平台与安装说明见 `README.md`。
