# PassGen-Next

PassGen-Next 是面向 Windows 与 Android 的原生离线强密码生成器：单个 exe / 单个 APK，无网络、无遥测、无持久化，不依赖任何 GUI 框架（Windows 原生 Win32 界面，仅使用 `windows-sys`；Android 原生 framework Views 界面）。v0.1.0 为 Windows ARM64 单平台首发；v0.2.0 起正式提供 Windows ARM64、Windows x64 与 Android ARM64-v8a 三件套资产，并保留 v0.1.0 全部既有功能。

## 功能

- **密码长度**：可在 4–128 之间设置，默认 32。
- **字符类型**：小写字母、大写字母、数字、符号四类可单独勾选；已选定的每一类都保证至少出现一次（Android 端另有「保证每种类型至少出现一个」开关，默认开启）。
- **排除易混淆字符**：可开启排除 `0O1lIo`，避免把 0 与 O、1 与小写 l、大写 I 与小写 o 等看混。
- **熵实时显示**：调整长度或字符类型时，界面实时更新当前密码的熵（bits）。
- **剪贴板自动清除**：复制密码后 15 / 30 / 60 秒（可选）自动清除。Windows 端并为剪贴板内容加上敏感内容标记，声明不纳入剪贴板历史与云同步；Android 端同样以敏感标记声明内容敏感，并带「后台期间不清除、回前台后延迟重试」的处理（最终行为以系统为准，见下方“已知限制”与“安全摘要”）。
- **密码默认隐藏**：生成结果默认不显示，需要时再主动切换显示。
- **参数变更即失效**：长度或字符选项发生变化后，当前已生成密码立即作废，必须重新生成，避免把与选项不匹配的旧密码误当场使用。
- **离线生成**：密码在本地经操作系统随机源生成，不联网、不落盘、不保存生成历史。

## 界面说明

Windows 端界面自上而下大致包括：

1. **生成选项区**：密码长度设置、字符类型（小写 / 大写 / 数字 / 符号）勾选项、排除易混淆字符开关。
2. **生成区**：生成按钮与密码显示框，密码默认隐藏。
3. **强度区**：随选项实时更新的熵显示。
4. **复制区**：复制按钮与剪贴板自动清除时长（15 / 30 / 60 秒）。

Android 端为原生单 Activity 界面，包含同一组要素：长度滑块与数值输入、字符类型勾选项、排除易混淆字符开关、「保证每种类型至少出现一个」开关、默认隐藏的密码显示（显示开关之前只显示固定圆点串，不暴露密码长度）、生成与复制按钮、剪贴板清除时间选择（15 / 30 / 60 秒）与熵显示。

<!-- 发布说明：实机界面截图可在正式发布时补充至此。 -->

## 支持平台

| 平台 | 架构 | 正式发行资产 | 系统要求 |
|---|---|---|---|
| Windows | ARM64（aarch64-pc-windows-msvc） | `PassGen-Next-v0.2.0-windows-arm64.exe` | Windows 11 on ARM64 |
| Windows | x64（x86_64-pc-windows-msvc） | `PassGen-Next-v0.2.0-windows-x64.exe` | 64 位 Windows |
| Android | ARM64-v8a | `PassGen-Next-v0.2.0-android-arm64-v8a.apk` | Android 10 或更高（API 29+） |
| Android | x86_64 | 仅测试构建（CI artifact，不纳入 Release） | 模拟器等测试环境 |

- Windows 两版均为免安装单文件：直接运行 exe 即可，无需安装器。
- Android x86_64 仅用于 CI / 模拟器测试，请勿在真机上寻找或分发该测试包；正式分发只认上表前三件套资产。

> 本文档不预填未经发布构建实测的体积、耗时等数字；具体数值以对应 Release 附件的实测结果为准。

## 下载与校验

从本仓库 GitHub Releases 下载对应平台的正式资产（文件名中的 `v0.2.0` 随发布版本替换），并用同包附件 `SHA256SUMS.txt` 校验完整性。例如在 PowerShell 中校验两个 Windows exe：

```powershell
Get-FileHash .\PassGen-Next-v0.2.0-windows-arm64.exe -Algorithm SHA256
Get-FileHash .\PassGen-Next-v0.2.0-windows-x64.exe -Algorithm SHA256
```

比对结果应与 `SHA256SUMS.txt` 中同名行的哈希一致。在装有 `sha256sum` 的环境（Linux / macOS 等），对三个正式资产统一用 `sha256sum -c SHA256SUMS.txt` 校验（含 Android APK 一行）。

注意事项：

- Windows EXE **未做 Authenticode 数字签名**，不会显示数字签名发布者，SmartScreen 可能提示未知发布者。这不是「已确认安全」的替代品：请务必核对 `SHA256SUMS.txt` 并确认下载来源是本仓库 Release 页。
- Android APK 的文件完整性同样先用 `SHA256SUMS.txt` 核对，其签名身份再按下节用 `apksigner-cert.txt` 核对。

## Android 安装

- 设备要求：ARM64-v8a 架构、Android 10（API 29）或更高版本。
- 从 Release 页下载 `PassGen-Next-v0.2.0-android-arm64-v8a.apk`，允许安装来自未知来源的应用后直接安装。
- 该 APK 为正式发行版：由项目专用固定密钥签名，正式证书指纹以同包附件 `apksigner-cert.txt`（`apksigner verify --print-certs` 输出）为准。
- 覆盖安装：后续正式版保持同一签名与 applicationId，可直接覆盖安装原地升级。本应用不持久化密码或使用数据，覆盖升级不涉及密码数据迁移；若某版本签名指纹与已公布正式指纹不一致，不要覆盖安装，请按 `SECURITY.md` 的渠道反馈。

与 CI 测试 artifact 的区别：`.github/workflows/android.yml` 的测试构建产物可能为未签名包（文件名带 `-unsigned`）或 x86_64 模拟器测试包，仅供开发测试，不得当作正式发行分发；正式版只认 tag 触发的 Release 附件三件套。

## 从源码构建

### Windows（ARM64 / x64）

需要 Rust stable 工具链（通过 rustup 安装），并按目标架构添加对应 target 后构建：

```powershell
# Windows ARM64
rustup target add aarch64-pc-windows-msvc
cargo build --release --target aarch64-pc-windows-msvc -p passgen-windows

# Windows x64
rustup target add x86_64-pc-windows-msvc
cargo build --release --target x86_64-pc-windows-msvc -p passgen-windows
```

构建产物路径：

```text
target\aarch64-pc-windows-msvc\release\PassGen-Next.exe
target\x86_64-pc-windows-msvc\release\PassGen-Next.exe
```

正式 Release 附件的命名（版本号取自发布 tag）示例：

```powershell
Copy-Item .\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe .\PassGen-Next-v0.2.0-windows-arm64.exe
Copy-Item .\target\x86_64-pc-windows-msvc\release\PassGen-Next.exe .\PassGen-Next-v0.2.0-windows-x64.exe
```

### Android

CI 测试入口见 `.github/workflows/android.yml`；正式签名产物以 tag 触发的 `.github/workflows/release.yml`（Android job）为准——发布签名密钥不在仓库内，本地构建不要生成或保存正式发布密钥。

本地构建前提：

- Rust stable 工具链，并安装 `cargo-ndk`（例如 `cargo install cargo-ndk`），以及 `aarch64-linux-android` target（`rustup target add aarch64-linux-android`；x86_64 模拟器测试另加 `x86_64-linux-android`）；
- JDK 17；
- Android SDK：platform 35、build-tools 35.0.0、NDK r28（项目锁定补丁号 28.2.13676358），并确保 `ANDROID_HOME` / `ANDROID_SDK_ROOT` 与 `ANDROID_NDK_HOME` 指向本机安装。

本地构建步骤（先以 cargo-ndk 把原生库预置到 `jniLibs`，再用 Gradle 打包）：

```powershell
# 仓库根目录：预构建 arm64-v8a 的 .so 到 android-app/app/src/main/jniLibs/arm64-v8a/
# 16KB 页对齐 RUSTFLAGS 与 CI 保持一致（PowerShell 写法示例）：
$env:RUSTFLAGS = "-C link-arg=-Wl,-z,max-page-size=16384"
cargo ndk -t arm64-v8a -o android-app/app/src/main/jniLibs build --profile android-release -p passgen-android

# 然后在 android-app 目录打包：
cd android-app
.\gradlew.bat :app:assembleRelease
```

x86_64 模拟器测试时把上面的 `-t arm64-v8a` 换为 `-t x86_64` 并重取 `app-x86_64-release.apk`。没有签名密钥 env（`ANDROID_KEYSTORE_BASE64` 等）时，Gradle 产出的 `app-arm64-v8a-release-unsigned.apk` 是未签名测试包，只能用于本地/CI 测试，不得作为正式版分发。

本地检查（与 CI 一致的命令）：

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## 安全摘要

密码生成在本地完成（CSPRNG + 拒绝采样）、敏感数据使用后尽力清零、不落盘、不联网、无日志；密码默认隐藏，剪贴板带敏感标记并定时自动清除。

Android 端的边界要点（与 Windows 端的已知限制同等重要）：

- **零权限**：正式 APK 声明零权限（构建流水线以 `aapt2 dump permissions` 校验无任何权限），不申请网络等权限。
- **禁止备份**：应用禁止被系统备份/迁移（`allowBackup=false` 及备份规则），密码相关状态不离开设备。
- **FLAG_SECURE**：窗口防截屏/录屏窥看密码显示区；切到后台时密码显示会自动切回隐藏。
- **剪贴板敏感标记（Android）**：复制时以 `EXTRA_IS_SENSITIVE` 声明内容敏感，请求系统与其它应用不要把内容纳入预览、历史或云同步；这仅是一项声明，不是加密或访问控制，能否被某应用尊重取决于系统与该应用实现。
- **后台无法清除时的延迟重试**：Android 后台应用不能可靠读写剪贴板，本应用在后台不尝试读取或清除剪贴板、也不启动后台服务绕过限制；等待回到前台后再按归属比对安全重试到期清除。
- **进程退出后的滞留与竞态**：若进程在定时清除前退出，待清除任务被丢弃，密码会滞留在系统剪贴板直至被其它内容覆盖或你手动清除，请尽快粘贴并等待自动清除（或手动清除）；「读后比对再清除」不存在原子保证，极短窗口内的竞态可能误清新内容（后果是误清而非泄密）。
- **内部副本不可完全擦除**：Android 端 Kotlin 字符串不可变、界面控件与输入法、系统剪贴板服务内部存在应用无法清零的副本，详见 `SECURITY.md` 的披露。

完整威胁模型、明确不防御的情形（包括已 root 设备、恶意输入法/无障碍服务、截屏类应用等）以及漏洞报告方式见 [SECURITY.md](SECURITY.md)。请先阅读该文件，再决定如何在本机使用本程序。

## 已知限制

- **正式资产范围**：正式发行仅 Windows ARM64、Windows x64、Android ARM64-v8a 三件套；Android x86_64 仅测试构建。
- **Windows EXE 未签名**：未做 Authenticode 数字签名，下载后请用 `SHA256SUMS.txt` 核对哈希，不要跳过校验。
- **不保存密码**：这是设计选择。程序不保存生成历史、不做持久化，也不会与密码管理器同步；请把生成的密码自行存入你的密码管理器。
- **剪贴板历史最终以系统行为为准（Windows）**：程序以 Windows 的敏感内容标记向系统声明“不要把此内容纳入剪贴板历史 / 云同步”，但当你手动开启剪贴板历史、云同步或相关系统策略，以及第三方剪贴板工具介入时，最终是否记录由系统与这些工具决定，程序无法强制保证。剪贴板自动清除也是尽力而为：清除时用序列号确认剪贴板里仍是本程序写入的内容才清除，以免误清你后来复制的内容（登记序列号的关锁瞬间存在可忽略的微秒级竞态，极端情况下可能误清——见 `SECURITY.md`）。
- **剪贴板滞留与后台限制（Android）**：见上方“安全摘要”的 Android 边界要点；尤其进程退出后密码可滞留系统剪贴板、后台期间延迟到回前台才尝试清除。
- **内存残留尽力清零**：程序对敏感数据使用后清零，但操作系统崩溃转储、页面文件、其他本地程序读取内存等不在可控范围内；Android 端另有 JVM / GUI / OS 内部字符串副本无法完全擦除，详见 [SECURITY.md](SECURITY.md) 的“明确不防御”一节。
- **体积与性能数字以发布实测为准**：本文档不预填未经验证的体积或测试数字。

## 隐私声明

- 无网络连接，不向任何服务器发送数据（Android 端零权限、无 `INTERNET` 权限）。
- 无遥测、无使用统计埋点，无日志输出。
- 不落盘保存密码、选项或使用历史。

## 贡献

欢迎通过 GitHub Issues 反馈问题或提交 Pull Request，提交前请跑一遍 `cargo fmt`、`cargo test` 与 `cargo clippy`（CI 中有同样的检查）；Android 改动请同时跑 `android-app` 的 Gradle 测试并确认 `.github/workflows/android.yml` 通过。安全漏洞请不要发在公开 Issue，见 [SECURITY.md](SECURITY.md)。

## 许可证

MIT，见 [LICENSE](LICENSE)。
