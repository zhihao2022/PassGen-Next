# PassGen-Next

PassGen-Next 是面向 Windows 11 ARM64 的原生离线强密码生成器：单个 exe 文件，无网络、无遥测、无持久化，不依赖任何 GUI 框架（原生 Win32 界面，仅使用 `windows-sys`）。当前版本为 v0.1.0（单平台首发）。

## 功能

- **密码长度**：可在 4–128 之间设置，默认 32。
- **字符类型**：小写字母、大写字母、数字、符号四类可单独勾选；已选定的每一类都保证至少出现一次。
- **排除易混淆字符**：可开启排除 `0O1lIo`，避免把 0 与 O、1 与小写 l、大写 I 与小写 o 等看混。
- **熵实时显示**：调整长度或字符类型时，界面实时更新当前密码的熵（bits）。
- **剪贴板自动清除**：复制密码后 15 / 30 / 60 秒（可选）自动清除，并为剪贴板内容加上 Windows 的敏感内容标记，声明不纳入剪贴板历史与云同步（最终行为以系统为准，见下方“已知限制”）。
- **密码默认隐藏**：生成结果默认不显示，需要时再主动切换显示。
- **参数变更即失效**：长度或字符选项发生变化后，当前已生成密码立即作废，必须重新生成，避免把与选项不匹配的旧密码误当场使用。
- **离线生成**：密码在本地经操作系统随机源生成，不联网、不落盘、不保存生成历史。

## 界面说明

界面自上而下大致包括：

1. **生成选项区**：密码长度设置、字符类型（小写 / 大写 / 数字 / 符号）勾选项、排除易混淆字符开关。
2. **生成区**：生成按钮与密码显示框，密码默认隐藏。
3. **强度区**：随选项实时更新的熵显示。
4. **复制区**：复制按钮与剪贴板自动清除时长（15 / 30 / 60 秒）。

<!-- 发布说明：实机界面截图可在正式发布时补充至此。 -->

## 运行要求

- Windows 11 on ARM64（aarch64-pc-windows-msvc 构建）。
- 免安装：直接运行 `PassGen-Next.exe` 即可。x86/x64 Windows 没有对应的首发构建。

> 本文档不预填未经发布构建实测的体积、耗时等数字；具体数值以对应 Release 附件的实测结果为准。

## 下载与校验

从 GitHub Releases 下载 `PassGen-Next.exe`，并用同附件的 `SHA256SUMS` 校验完整性，例如在 PowerShell 中：

```powershell
Get-FileHash .\PassGen-Next.exe -Algorithm SHA256
```

比对结果应与 `SHA256SUMS` 中 `PassGen-Next.exe` 一行的哈希一致。

## 从源码构建

需要 Rust stable 工具链（通过 rustup 安装），并在 Windows ARM64 环境（或可交叉构建的环境）中执行：

```powershell
rustup target add aarch64-pc-windows-msvc
cargo build --release --target aarch64-pc-windows-msvc -p passgen-windows
```

构建产物路径：

```text
target\aarch64-pc-windows-msvc\release\PassGen-Next.exe
```

把产物复制到仓库根目录并重命名（示例，正式发布命名以 Release 附件为准）：

```powershell
Copy-Item .\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe .\PassGen-Next.exe -Force
```

```powershell
# 带版本号的示例命名：
$src = '.\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe'
Rename-Item -LiteralPath $src -NewName 'PassGen-Next-v0.1.0-aarch64-pc-windows-msvc.exe'
```

本地检查（与 CI 一致的命令）：

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## 安全摘要

密码生成在本地完成（CSPRNG + 拒绝采样）、敏感数据使用后尽力清零、不落盘、不联网、无日志；密码默认隐藏，剪贴板带敏感标记并定时自动清除。完整威胁模型、明确不防御的情形以及漏洞报告方式见 [SECURITY.md](SECURITY.md)。请先阅读该文件，再决定如何在本机使用本程序。

## 已知限制

- **单平台首发**：仅支持 Windows 11 ARM64，暂无其他架构或操作系统版本构建。
- **不保存密码**：这是设计选择。程序不保存生成历史、不做持久化，也不会与密码管理器同步；请把生成的密码自行存入你的密码管理器。
- **剪贴板历史最终以系统行为为准**：程序以 Windows 的敏感内容标记向系统声明“不要把此内容纳入剪贴板历史 / 云同步”，但当你手动开启剪贴板历史、云同步或相关系统策略，以及第三方剪贴板工具介入时，最终是否记录由系统与这些工具决定，程序无法强制保证。剪贴板自动清除也是尽力而为：清除时用序列号确认剪贴板里仍是本程序写入的内容才清除，以免误清你后来复制的内容（登记序列号的关锁瞬间存在可忽略的微秒级竞态，极端情况下可能误清——见 `SECURITY.md`）。
- **内存残留尽力清零**：程序对敏感数据使用后清零，但操作系统崩溃转储、页面文件、其他本地程序读取内存等不在可控范围内，详见 [SECURITY.md](SECURITY.md) 的“明确不防御”一节。
- **体积与性能数字以发布实测为准**：本文档不预填未经验证的体积或测试数字。

## 隐私声明

- 无网络连接，不向任何服务器发送数据。
- 无遥测、无使用统计埋点，无日志输出。
- 不落盘保存密码、选项或使用历史。

## 贡献

欢迎通过 GitHub Issues 反馈问题或提交 Pull Request，提交前请跑一遍 `cargo fmt`、`cargo test` 与 `cargo clippy`（CI 中有同样的检查）。安全漏洞请不要发在公开 Issue，见 [SECURITY.md](SECURITY.md)。

## 许可证

MIT，见 [LICENSE](LICENSE)。
