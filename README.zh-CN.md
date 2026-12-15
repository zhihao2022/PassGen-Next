<div align="center">
  <a href="https://github.com/zhihao2022/PassGen-Next">
    <img src="docs/assets/logo.svg" width="88" height="88" alt="PassGen-Next 项目图标">
  </a>
  <h1>PassGen-Next</h1>
  <p><strong>轻量 · 原生 · 离线</strong></p>
  <p>面向 Windows 与 Android 的专注型密码生成器。<br>
  使用 Rust 构建。无需账户、不联网、不保存密码。</p>

  <p><a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a></p>

  <p>
    <a href="https://github.com/zhihao2022/PassGen-Next/releases/latest"><img src="https://img.shields.io/github/v/release/zhihao2022/PassGen-Next?style=flat-square&amp;label=release&amp;color=0F766E" alt="最新版本"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0F766E?style=flat-square" alt="MIT 许可证"></a>
    <a href="https://github.com/zhihao2022/PassGen-Next/actions/workflows/ci.yml"><img src="https://github.com/zhihao2022/PassGen-Next/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI 状态"></a>
    <a href="#下载"><img src="https://img.shields.io/badge/Windows-ARM64%20%7C%20x64-0078D4?style=flat-square" alt="Windows ARM64 与 x64"></a>
    <a href="#下载"><img src="https://img.shields.io/badge/Android-ARM64-0F766E?style=flat-square" alt="Android ARM64"></a>
  </p>

  <p>
    <a href="https://github.com/zhihao2022/PassGen-Next/releases/latest"><img src="https://img.shields.io/badge/Download-Latest_release-0F766E?style=for-the-badge&amp;logo=github&amp;logoColor=white" alt="下载最新版本"></a>
  </p>
</div>

## 项目简介

PassGen-Next 在 Windows 和 Android 上本地生成密码。它刻意**不是密码管理器**：没有密码库、账户、同步或密码历史。生成密码、复制，然后保存到你已经在使用的密码管理器中。

Windows 客户端是原生 Win32 应用；Android 客户端使用原生 Android 视图。两端共享同一套 Rust 核心，负责字符集构建、约束校验、随机生成和熵估算。应用不发起网络请求，也不收集遥测数据。

它是一款小巧的离线工具：完全在本机运行、不保存任何数据，源码开放可审查。当前应用界面为简体中文。

## 界面截图

<p align="center">
  <img src="docs/assets/screenshot-windows.png" width="720" alt="PassGen-Next 在 Windows 11 ARM64 上运行">
</p>
<p align="center"><sub>Windows 11 ARM64 · v0.2.1</sub></p>

<p align="center"><sub>Android 截图：暂缺。正式版启用 <code>FLAG_SECURE</code> 阻止屏幕捕获；我们不会用伪造界面代替。</sub></p>

## 功能

- **4–128 字符长度**，默认 32。
- **可配置字符集**：大写字母、小写字母、数字和 32 个 ASCII 符号可分别启用。
- **字符类型约束**：可要求每个已选类型至少出现一个字符。两端默认开启，无法满足的组合会被拒绝。
- **排除易混淆字符**：可排除 `0O1lIo`，便于辨认和抄写。
- **实时熵估算**：长度或字符集变化时更新，并计入当前类型约束的影响。
- **默认隐藏**：生成结果在主动选择“显示密码”前保持遮挡。遮挡为固定 12 个圆点，不泄露密码长度。
- **参数变更即失效**：修改任一生成参数后，旧密码作废（Android 滑块在松手时才提交变更）。
- **剪贴板处理**：复制后可选择 15、30 或 60 秒自动清除。应用会在清除前确认剪贴板仍是自己写入的内容，并将复制内容标记为敏感，使系统可将其排除在剪贴板历史和云同步之外。
- **不保存密码**：密码、参数和使用历史均不落盘。

### 平台差异

**Windows**
- 基于 `windows-sys` 的原生 Win32 界面。
- 剪贴板序列号归属校验；关闭窗口时尝试清除仍归本程序所有的内容。
- 自动清除为尽力而为，取决于剪贴板是否已被替换；计时结束前崩溃或强制退出也可能使密码留在剪贴板。

**Android**
- 使用 Kotlin 编写的原生 Android 视图。
- `FLAG_SECURE`、零权限声明、禁止备份；切到后台时自动隐藏已显示的密码。
- 后台期间延迟清除；若进程在计时结束前退出，密码可能滞留在系统剪贴板。

## 下载

正式构建仅发布在 [GitHub Releases 页面](https://github.com/zhihao2022/PassGen-Next/releases/latest)。

| 平台 | 产物 | 验证状态 |
|---|---|---|
| Windows 11 ARM64 | 便携 `.exe` | Windows 11 ARM64 原生 CI runner |
| Windows x64 | 便携 `.exe` | 当前 GitHub x64 runner |
| Android ARM64-v8a | 签名 `.apk` | 要求 Android 10（API 29）+；CI 已在 API 35 x86_64 模拟器测试，ARM64 真机验证待补 |

- Windows 版为单个便携可执行文件，无需安装器。
- Android APK 使用项目正式发布密钥签名；在系统提示时允许来自此来源的安装后可直接安装。
- Android x86_64 构建仅用于 CI 模拟器测试，不作为正式版本发布。
- 项目未声明正式的 Windows 最低版本。x64 构建由 GitHub Actions 当前 Windows runner 验证，ARM64 构建由原生 Windows 11 ARM64 runner 验证；更早的 Windows 版本未单独验证。Android 的 `minSdk` 为 29（Android 10）。

v0.2.1 正式产物体积如下：

| 产物 | 体积 |
|---|---|
| Windows ARM64 `.exe` | 149,504 字节（146 KiB） |
| Windows x64 `.exe` | 153,600 字节（150 KiB） |
| Android ARM64-v8a `.apk` | 371,918 字节（约 363 KiB） |

## 快速开始

1. 打开[最新版本](https://github.com/zhihao2022/PassGen-Next/releases/latest)，下载对应平台的产物。
2. 在 Windows 上直接运行 `.exe`（因未做 Authenticode 签名，SmartScreen 可能提示未知发布者，详见下方核验说明）；在 Android 上打开 `.apk`，按提示允许来自此来源的安装。
3. 设置密码长度和所需字符集。除非确有需要，建议保持类型约束开启。
4. 选择**生成密码**。
5. 仅在需要时勾选**显示密码**，然后点击**复制密码**并粘贴到目标位置。
6. 将密码保存到你的密码管理器。PassGen-Next 不会保留副本。

> **核验下载文件。** Windows 可执行文件**未做 Authenticode 数字签名**，SmartScreen 可能显示未知发布者警告。请将文件的 SHA-256 与 `SHA256SUMS.txt` 比对。Android APK 已签名，请将其证书 SHA-256 与 `apksigner-cert.txt` 比对。文件哈希只能证明完整性，不能证明发布者身份。完整命令见 [docs/verification.md](docs/verification.md)。

## 安全与隐私

- **离线设计。** 应用不发起网络请求。Android 正式版 APK 不声明任何权限，连 `INTERNET` 也不申请。没有遥测，也不写日志。
- **操作系统随机源。** 密码通过 `getrandom` 使用操作系统密码学随机源生成，并使用拒绝采样避免取模偏差。启用类型约束时，不满足条件的候选密码会整串丢弃并重新生成，而不是通过插入或替换字符来满足类型约束。
- **敏感数据处理。** Rust 侧缓冲区尽可能使用 `zeroize` 清零；参数变化时当前密码立即失效。
- **剪贴板清除是尽力而为。** 它受操作系统、应用生命周期和其他剪贴板软件影响。Android 应用若在计时结束前退出进程，密码可能仍留在系统剪贴板；Windows 在计时结束前崩溃或被强制终止也有同样后果。两端也都可能因用户或其他应用先替换内容而无法清除。
- **敏感标记不是访问控制。** Windows 剪贴板格式和 Android 的 `EXTRA_IS_SENSITIVE` 只是向系统及其他应用发出的请求。它们不是加密、权限控制，也不能保证内容一定不会进入剪贴板历史。
- **内存清零有其边界。** 清零无法移除操作系统、崩溃转储、页面文件、JVM/GC、GUI 控件、输入法或系统剪贴板服务持有的副本。
- **不防御已被攻破的系统。** PassGen-Next 不防御被入侵的操作系统、root、调试器、恶意输入法或无障碍服务、屏幕捕获和内存检查。Windows 可执行文件未做 Authenticode 签名，项目也未发布独立第三方安全审计。

完整威胁模型、Android 生命周期细节、签名信息与漏洞报告方式见 [SECURITY.zh-CN.md](SECURITY.zh-CN.md)。在依赖剪贴板或内存保护前，请先阅读该文档。

## 架构

```text
passgen-core                 共享 Rust 密码生成核心
├── passgen-windows          原生 Win32 客户端（windows-sys）
│   └── PassGen-Next.exe
└── passgen-android          Rust JNI 接口（cdylib）
    └── android-app          原生 Android 客户端（Kotlin View）
        └── PassGen-Next.apk
```

- `passgen-core` 负责字符集构建、约束校验、拒绝采样和熵估算。它不包含平台 API，并禁止 `unsafe` 代码。
- `passgen-windows` 是直接基于 `windows-sys` 的原生 Win32 GUI。
- `passgen-android` 通过一套精简的手写 JNI 接口暴露共享核心。
- `android-app` 是使用平台 View 的原生 Android 客户端，生产代码不依赖 AndroidX 或 Compose UI。

## 构建、贡献与许可证

- **从源码构建：** [docs/build.md](docs/build.md)
- **贡献指南：** [CONTRIBUTING.md](CONTRIBUTING.md)
- **安全策略：** [SECURITY.zh-CN.md](SECURITY.zh-CN.md)
- **变更记录：** [CHANGELOG.md](CHANGELOG.md)
- **许可证：** [MIT](LICENSE)
