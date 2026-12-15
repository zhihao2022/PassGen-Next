# 静态批判审查：依赖与供应链安全（子智能体 L）

- 范围：只读审查本仓库根目录；未修改任何 Rust/Cargo 代码；本文件是唯一新建文件。
- 审查日期：2026-12-14。
- 方法：通读根/成员 `Cargo.toml`、`Cargo.lock`、`deny.toml`、`.gitignore`、`LICENSE`、`.github/workflows/ci.yml`、`scripts/*.ps1`、`README.md`、`SECURITY.md`；运行只读命令 `cargo tree`（含 `--edges all`、`--target aarch64-pc-windows-msvc`、`--duplicates`）、`cargo audit`（含 JSON 与 `--deny warnings`）、`cargo metadata --locked`；核对本机 cargo registry 中各 crate 的 `Cargo.toml`/LICENSE 文件；以 cargo-deny 官方文档（embarkstudios.github.io/cargo-deny）逐项对照 `deny.toml` 未运行项。
- 工具版本（本机实测）：`cargo 1.99.1 (5f94df478 2026-08-27)`、`rustc 1.99.1 (58cf8f9c3 2026-10-13)`、`cargo-audit 0.23.0`；**`cargo deny` 未安装**（见 §3，明确标注未验证）。

## 0. 结论摘要

依赖面确实极小且干净：3 个外部直接依赖、当前 Windows 目标构建实际链接 6 个外部 crate、`cargo audit` **0 漏洞 0 警告**、无重复版本、lock 文件 17 个外部包全部带 crates.io 源与 sha256 校验和。主要问题不在“现有依赖脏”，而在**策略强度与可复现性**：`yanked = "warn"` 与 `multiple-versions = "warn"` 等于默认值（不失败）、许可 allow 清单预批了 5 项当前无人使用的许可且抑制了未用警告、CI/脚本构建未加 `--locked`、CI actions 与工具版本全部浮动引用未 pin、发布尚缺 THIRD_PARTY/SBOM 清单。无高严重度问题；中严重度 3 项（S1/S4/S5），其余低/建议级。

| 编号 | 严重度 | 问题 | 位置 |
|---|---|---|---|
| S1 | 中 | `yanked = "warn"`（=默认值）：被 yank 的版本不会让 CI 失败 | `deny.toml:13` |
| S2 | 中低 | 许可 allow 预批 BSD-2/BSD-3/Unicode-3.0/Unicode-DFS-2016/MPL-2.0 五项无人使用许可，且 `unused-allowed-license = "allow"` 连警告也抑制——与文件自述“逐项审查后加入、不要预先放行”矛盾 | `deny.toml:20,28-32` |
| S3 | 中低 | `multiple-versions = "warn"`（=默认值）：将来出现双版本（如两个 getrandom）也只警告不失败 | `deny.toml:38` |
| S4 | 中 | CI 与本地脚本的 `cargo build/test/clippy` 均未加 `--locked`，已提交的 `Cargo.lock` 不是强制约束，清单漂移时可静默重新解析 | `ci.yml:53,56,98`、`scripts/build-and-package.ps1:169` |
| S5 | 中 | CI actions 未 pin 到 SHA：`checkout@v4`、`upload-artifact@v4`、`taiki-e/install-action@v2`、`dtolnay/rust-toolchain@stable`（分支引用）；cargo-audit/cargo-deny 工具版本未 pin（取“最新”） | `ci.yml:19,22,44,47,65,75,90,93,145` |
| S6 | 低 | `windows-sys` 13 个 feature 中 `Win32_System_Threading`、`Win32_UI_Shell_Common` 静态未见任何使用方 | `crates/passgen-windows/Cargo.toml:21,23` |
| S7 | 中低 | 无 THIRD_PARTY/NOTICE/SBOM 文件；发布附件仅 exe+SHA256SUMS，第三方版权通知（MIT 条款要求）缺位 | 全仓（glob/grep 确认无此文件） |
| S8 | 低 | `.gitignore` 未覆盖脚本默认输出目录 `dist/`、CI 暂存名 `dist-artifact/` 及 `*.sha256`/`SHA256SUMS`（exe 已被 `*.exe` 覆盖） | `.gitignore:1-3` |
| S9 | 低 | CI 内联 PE 头校验与 `scripts/verify-pe.ps1` 逻辑重复（双源易漂移）；构建脚本版本号硬编码需人工同步；audit/deny 只在 ARM 矩阵腿跑 | `ci.yml:112-132`、`scripts/build-and-package.ps1:84` |

## 1. 依赖表（cargo tree 实测）

`cargo tree --locked` 与 `cargo tree --locked --target aarch64-pc-windows-msvc` 输出一致；`--edges all` 展开的 feature 边见 §1.3。`Cargo.lock` 共 **19 个包**（17 外部 + 2 workspace 成员），17 个外部包全部 `source = registry+https://github.com/rust-lang/crates.io-index` 且带 sha256 `checksum`；无 git 依赖、无 path 外部依赖、无 `[patch]`、无 `.cargo/config.toml` 源替换（已核查：不存在 `.cargo/` 目录，全部 TOML 中无 `patch`/`replace`）。

### 1.1 直接依赖（声明 vs 锁定）

| crate | 声明位置与要求 | 锁定版本 | License 表达式（cargo metadata 实测） | 进入 aarch64-pc-windows-msvc 构建？ | 备注 |
|---|---|---|---|---|---|
| getrandom | `passgen-core`: `"0.3"` | **0.3.4** | MIT OR Apache-2.0 | 是 | 仅 default feature（`std`）；可选 `wasm_js` 未启用，未引入 wasm-bindgen/js-sys。含 `build.rs`（仅探测 rustc 版本/`cfg`，本机查阅源码确认无网络、无下载）。Windows 后端为自带 `ProcessPrng`（bcryptprimitives）声明，**不依赖 windows-sys**，少一层供应链 |
| zeroize | 两 crate 均声明 `"1.8"` | **1.9.2** | Apache-2.0 OR MIT | 是 | default = `alloc`，与 `Zeroizing<String>`/`Vec` 的实际用法（`passgen-core/src/lib.rs:9,215,246`）匹配，属必需而非冗余；`derive`/`simd`/`ffi` 均未启用。注意：声明下限 1.8 与锁定 1.9.2 的差值说明 caret 允许浮动（见 S4） |
| windows-sys | `passgen-windows`: `"0.59"` + 13 个 feature | **0.59.0** | MIT OR Apache-2.0 | 是 | 其 `default = []` 为空 feature，未显式 `default-features = false` 无实际影响。详见 §1.3 feature 逐项核查 |
| passgen-core | path 依赖 | 0.1.0 | MIT（workspace） | 是 | 内部包，不计外部供应链 |

### 1.2 传递依赖：“锁定”与“链接进 exe”的区别

`Cargo.lock` 按全目标解析，以下 5 类传递包中只有真实出现在目标树里的部分进入 Windows 构建；其余是 lock 全目标解析的产物（会被 audit/deny 全目标图扫描，但不编译、不链接）：

| crate | 锁定版本 | 经由 | 进入本次 Windows 构建？ | 说明 |
|---|---|---|---|---|
| cfg-if | 1.0.5 | getrandom（无条件） | **是** | 仅宏，MIT OR Apache-2.0 |
| windows-targets | 0.52.6 | windows-sys | **是** | MIT OR Apache-2.0；注意其版本 0.52.6 与 windows-sys 0.59.0 的“代差”是上游设计，非重复版本问题 |
| windows_aarch64_msvc | 0.52.6 | windows-targets（cfg 匹配 `aarch64-pc-windows-msvc` 时） | **是（唯一一个进入构建的 windows_* 包）** | 含 1 个预编译 `lib/windows.0.52.0.lib`（5,210,890 字节）；其 `build.rs` 仅输出 `rustc-link-search` 指向该 lib 目录，本机已查阅确认。属“预编译二进制进供应链”项，THIRD_PARTY 应注明来源（windows-rs 项目，MIT/Apache-2.0） |
| libc | 0.2.191 | getrandom（cfg: linux/android/各 BSD/macOS/iOS 等非 Windows OS） | 否 | 仅 lock 中存在。License: MIT OR Apache-2.0 |
| r-efi | 5.3.0 | getrandom（cfg: `target_os="uefi"` 且 `getrandom_backend="efi_rng"`） | 否 | lock 中存在。License: `MIT OR Apache-2.0 OR LGPL-2.1-or-later`——三选一可走 MIT/Apache 分支，见 §3 未验证项 |
| wasip2 | 1.0.4+wasi-0.2.12 | getrandom（cfg: `wasm32 + target_os="wasi" + target_env="p2"`） | 否 | lock 中存在。License 含 `Apache-2.0 WITH LLVM-exception` 分支（deny allow 清单中该项的实际来源） |
| wit-bindgen | 0.57.1 | wasip2 | 否 | lock 中存在。License 同上含 LLVM-exception 分支 |
| windows_aarch64_gnullvm、windows_i686_gnu、windows_i686_gnullvm、windows_i686_msvc、windows_x86_64_gnu、windows_x86_64_gnullvm、windows_x86_64_msvc | 各 0.52.6 | windows-targets（其它目标 cfg） | 否 | 均 MIT OR Apache-2.0；版权人 Microsoft Corporation |

`cargo tree --locked --duplicates` 输出为空（无任何 crate 双版本）；`bans.multiple-versions` 目前无实际触发面（但策略强度见 S3）。

结论：实际链接进交付 exe 的外部 crate 共 **6 个**（cfg-if、getrandom、zeroize、windows-sys、windows-targets、windows_aarch64_msvc）；其余 11 个外部包仅存在于 lock 的全目标解析中。编制 THIRD_PARTY/SBOM 时须区分这两层（见 §5）。除 `windows_aarch64_msvc` 的预编译 `.lib` 与 getrandom 的 `build.rs` 外，本次构建图中无其它构建时执行代码：cfg-if/zeroize/windows-sys/windows-targets 均无 `build.rs`（本机 registry 已核）。

### 1.3 windows-sys feature 过度情况（逐项）

对 `crates/passgen-windows/src` 全部 `use windows_sys::...` 行与声明 feature 做了映射（`app.rs:15-35`、`clipboard.rs:35-42`；`main.rs` 无 windows-sys 引用）：

| 声明 feature | 使用方（静态证据） | 判定 |
|---|---|---|
| Win32_Foundation | `app.rs:16`、`clipboard.rs:35` | 使用 |
| Win32_Graphics_Gdi | `app.rs:17` | 使用 |
| Win32_System_DataExchange | `clipboard.rs:36` | 使用 |
| Win32_System_Memory | `clipboard.rs:40` | 使用 |
| Win32_System_LibraryLoader | `app.rs:21`（GetModuleHandleW） | 使用 |
| **Win32_System_Threading** | 全仓 grep 无任何 `System::Threading` 引用、无线程相关 FFI 调用 | **未见使用方（S6）** |
| Win32_UI_Controls | `app.rs:24` | 使用 |
| **Win32_UI_Shell_Common** | 无任何 `UI::Shell` 引用；`InitCommonControlsEx` 经 `UI::Controls` 导入（`app.rs:25`），非 Shell_Common | **未见使用方（S6）** |
| Win32_UI_WindowsAndMessaging | `app.rs:35` | 使用 |
| Win32_UI_Input_KeyboardAndMouse | `app.rs:34` | 使用 |
| Win32_UI_HiDpi | `app.rs:30` | 使用 |
| Win32_System_WindowsProgramming | `app.rs:23` 仅 `MulDiv` 一个符号 | 使用（单符号撑起整 feature，上游粒度如此，随之可接受） |
| Win32_System_SystemServices | `app.rs:22` 仅 `SS_LEFT` 一个常量 | 使用（单常量；作者已对 `CF_UNICODETEXT` 采用本地常量 `clipboard.rs:47` 避免引入 Ole feature——同理 SS_LEFT 理论上可本地定义后删此 feature，但收益极低，不单列问题） |

`--edges all` 显示的 `Win32`/`Win32_UI`/`Win32_System`/`Win32_Graphics`/`Win32_UI_Input`/`Win32_UI_Shell` 等中间 feature 是 windows-sys 内部的层级展开，非本仓声明，属结构性、不可删。

未用 feature 的风险定性（低）：windows-sys 的 feature 只控制**声明可见性**，未被引用的 extern 声明不会产生运行时代码、链接器也不会拉入未引用符号，故当前二进制面无增量。实际代价是审查面/防漂移：将来任何代码可无声使用 Threading/Shell_Common 的符号而不触发“新增依赖面”的复审。建议删除 `Win32_System_Threading` 与 `Win32_UI_Shell_Common` 两行后由主智能体以 `cargo build/test --locked` 验证编译（本审查为静态映射，未实际删改验证，明确标注未验证）。

冗余评估其余项：getrandom 未开 `wasm_js`、zeroize 未开 `derive/simd/ffi`，均无多余 feature；zeroize 在两个成员 crate 各声明一次属重复声明但解析为同一版本，非供应链风险（可考虑收敛到 `[workspace.dependencies]`，属风格建议，不列问题编号）。

## 2. cargo audit 原样结果

本机已装 cargo-audit 0.23.0，执行 `cargo audit`（默认模式）原文输出：

```text
    Fetching advisory database from `https://github.com/RustSec/advisory-db.git`
      Loaded 1641 security advisories (from %USERPROFILE%\.cargo\advisory-db)
    Updating crates.io index
    Scanning Cargo.lock for vulnerabilities (19 crate dependencies)
（退出码 0，其后无任何输出）
```

`--format json` 原文（单行，已分字段转述，数值未改）：

```json
{"database":{"advisory-count":1641,"last-commit":"9af89d8dc6de67777f9d58b78106c8add835ea2b","last-updated":"2026-12-11T09:57:40+01:00"},"lockfile":{"dependency-count":19},"settings":{"target_arch":[],"target_os":[],"severity":null,"ignore":[],"informational_warnings":["unmaintained","unsound","notice"]},"vulnerabilities":{"found":false,"count":0,"list":[]},"warnings":{}}
```

`cargo audit --deny warnings` 退出码亦为 0。摘要：**漏洞 0、警告 0（含 unmaintained/unsound/notice 信息类）**；advisory DB 共 1641 条、最近更新 2026-12-11；扫描对象为全部 19 个 lock 包（含不进入 Windows 构建的 libc/r-efi/wasip2 等全目标包，覆盖面反而更宽）。注意 cargo audit 只查 RustSec 漏洞库，**不查 yanked 状态、不查许可/来源**——这部分归 cargo-deny，未验证（见 §3）。

## 3. cargo deny：未安装，未验证项与静态 schema 核查

### 3.1 明确标注：未运行验证

本机 `cargo deny --version` 输出 `error: no such command: 'deny'`，**cargo-deny 未安装**。遵任务要求未行源码编译安装。以下事项因此为**未验证（UNVERIFIED）**，不能据本报告宣称 CI 的 `cargo deny check` 现在可通过：

1. `cargo deny check` 本身能否在当前 `deny.toml` 上跑通（本次仅做官方文档静态比对）；
2. yanked 状态：17 个 lock 外部包中是否存在已被 crates.io yank 的版本（`yanked = "warn"` 即便存在也只警告，见 S1；cargo audit 不查此项）；
3. `r-efi` 的 `MIT OR Apache-2.0 OR LGPL-2.1-or-later` 表达式在（浮动取最新版的）cargo-deny 下能否仅凭 MIT/Apache 分支通过——尤其新版 cargo-deny（≥0.18.4）对 GNU 许可证的“pedantic”处理变化，静态预期可通过，但未实测；
4. windows-* 系列 crate 使用小写文件名 `license-mit`/`license-apache-2.0` 时的 license 文件识别置信度（默认 `confidence-threshold = 0.8`）；
5. `bans.build` 默认扫描对携带预编译 `.lib` 的 `windows_aarch64_msvc` 的判定（默认 `include-archives = false`，预期不触发，仅为推断）；
6. CI 中经 `taiki-e/install-action@v2` 安装的浮动版本 cargo-deny 未来的 advisory DB 拉取行为。

### 3.2 与现行 cargo-deny 官方文档的逐项静态比对

核查基准：cargo-deny 官方文档 `checks/cfg`、`checks/advisories/cfg`、`checks/licenses/cfg`、`checks/bans/cfg`、`checks/sources/cfg`（2026-12-14 抓取）。结论：**`deny.toml` 现有键名与取值枚举在静态层面均有效**，注释中关于“旧字段已移除”的说明大体属实；问题出在策略强度，不在 schema 正确性。

| 配置项（deny.toml） | 现行文档核对 | 批判 |
|---|---|---|
| `[advisories] yanked = "warn"`（:13） | 合法枚举 `deny`/`warn`/`allow`；**`warn` 是默认值**，即不失败仅警告 | **S1（中）**：显式写出默认值使读者误以为已收紧。被 yank 的 crate 版本（通常意味着已确认的损坏/安全问题）出现在 lock 里 CI 仍绿。建议改为 `yanked = "deny"`。另外未显式设置 `unmaintained`/`unsound`，走默认值 `workspace`（只有直接依赖触发失败）——对本仓图规模可接受，但建议显式写出以防未来大版本默认值变化。`db-urls` 未覆盖、默认 RustSec DB，注释准确 |
| 注释“vulnerability 等字段已移除，漏洞默认即报错”（:12） | 属实：文档 `version` 节列明 `vulnerability`/`unsound`/`notice`/`severity-threshold` 已移除且使用会报错，漏洞 advisory 一律 error | 无问题。文件内确实未出现这些已移除字段 |
| `[licenses] unused-allowed-license = "allow"`（:20） | 合法：默认 `warn`——即 allow 清单中未被使用的许可默认**会警告**；设为 `allow` 后静默 | 与 S2 合并看：这是“双重静默”——既预批无用许可，又关掉未用警告，未来新依赖借道 MPL/BSD-3 进图将无任何信号。建议直接删除该行恢复默认 `warn`，同时删未用条目（见下） |
| `[licenses] allow` 共 8 项（:24-33） | 均为合法 SPDX 标识（含 `Unicode-DFS-2016`，确为 SPDX 清单内标识符；`Apache-2.0 WITH LLVM-exception` 与裸 `Apache-2.0` 需分开列，注释正确）。文档：未列入 allow 的许可默认拒绝 | **S2（中低）**：按 `cargo metadata` 全 19 包许可表达式比对，实际用到的只有 3 项（MIT、Apache-2.0、Apache-2.0 WITH LLVM-exception，后者来自全目标图中的 wasip2/wit-bindgen）。**BSD-2-Clause、BSD-3-Clause、Unicode-3.0、Unicode-DFS-2016、MPL-2.0 五项当前无人使用**，属预批：直接与本文件 :4-7、:34-35 自述原则（“逐项加入、不要改成全部放行”）冲突。MPL-2.0 为文件级弱 copyleft，预批价值为负。建议删除这 5 项，待真有对应依赖时逐项审查加入并附注 |
| 旧字段 `default`/`unlicensed`/`copyleft` 未出现（注释 :22-23 说明不加回） | 属实：文档确认这三者已移除、写上报错 | 正确处理，无问题 |
| 未设 `exceptions`/`clarify`/`confidence-threshold` | 默认 `confidence-threshold = 0.8`；exceptions/clarify 仅为无 SPDX 元数据的 crate 而设 | 现状可接受（全部 lock 包均有 SPDX license 字段）。仅提示 §3.1 第 4 点的置信度未验证 |
| `[bans] multiple-versions = "warn"`（:38） | 合法；**`warn` 是现行默认值**，`deny` 才失败 | **S3（中低）**：与 S1 同类“等于没设”。本仓图当前 0 重复（实测），改 `deny` 无成本、可在将来双版本（如 getrandom 0.2/0.3 并存）第一时间拦下。文档亦提供按 crate `skip`/`skip-tree` 的例外机制，当前未预置任何 skip——此点是好的（无预静默） |
| 未设 `wildcards` | 未显式配置即取文档默认行为（不失败） | 低：与“最小依赖+lock 锁定”定位不一致，建议显式 `wildcards = "deny"`（本仓全部版本要求均为具体 crate 版本如 `"0.3"`/`"1.8"`，改 deny 零成本）；此项为建议，未实测其默认值在浮动版本下的表现 |
| 未设 `[bans.build]` | 默认：可执行文件类构建产物 `deny`、解释脚本 `allow`、归档文件默认不扫（`include-archives = false`） | 低：当前构建脚本仅 getrandom 与 windows_aarch64_msvc 两处且均良性（已查阅源码）。建议在发布说明/deny 注释中显式登记这两处构建脚本为“已知且已审”，而不是依赖默认行为碰巧放过预编译 `.lib` |
| `[sources] unknown-registry = "deny"`、`unknown-git = "deny"`（:43-44） | 合法，且**收紧于默认值 `warn`** | 本节最强项，正确。未设 `allow-registry`，文档默认仅 crates.io，与注释一致；git 已全禁故 `required-git-spec`/`allow-git` 无需出现。正面评价 |
| 未设 `[graph]` | 文档：默认按**全部目标**解析计入图（含本文 §1.2 的非 Windows 目标包如 wasip2、7 个其它 windows_* 包），`targets` 字段不填即全查 | 双刃：更严（LLVM-exception 条目就是因此实际被用到的），但同样使 r-efi 的 LGPL 分支、libc 等“不进产物”的包进入许可裁决面（见 §3.1 第 3 点未验证）。建议保留全目标默认，或显式写 `[graph]` 并注释“故意全目标检查”；若将来为提速收敛到 `targets = ["aarch64-pc-windows-msvc"]`，须同步理解 allow 清单中 LLVM-exception 将变未用 |

补充批判：`deny.toml` 顶部注释声称策略为“只接受宽松许可…先审查再逐项加入”，此原则本身正确；但 S1/S2/S3 三项都使实现弱于自述。当前风险仍低是因为图只有 3 个直接依赖且已被 lock 钉死——这三项的代价不在今天，在于将来依赖变更时 CI 不会替维护者报警。

## 4. Cargo.lock、.gitignore、CI 供应链核查

### 4.1 Cargo.lock 与 .gitignore

- `Cargo.lock` 存在（4,051 字节，lockfile `version = 4`），19 包全量锁定、外部包 100% 带 checksum（17/17），可复现依据完备。
- `.gitignore` 全文仅 3 行：`/target/`、`*.exe`、`!**/*.md`。**未忽略 `Cargo.lock`（正确——二进制应用应将 lock 入库）**，也未误伤其它清单。
- 但须注意：**当前工作区根目录无 `.git` 目录，`git status`/`git ls-files` 均报 “not a git repository”**——此快照下 lock 仅存在于磁盘、尚未被任何版本控制收录。主智能体初始化/发布时必须确保 `Cargo.lock` 入库并打 release tag（作为期望项标注，非代码缺陷）。
- 缺口（S8，低）：脚本默认输出 `dist/`、`*.exe.sha256` 与 CI 的 `dist-artifact/`、`SHA256SUMS` 均未被忽略。`*.exe` 已覆盖 exe 本身，但校验和文件可能被误 `git add`。建议补 `/dist/`、`/dist-artifact/`、`*.sha256`、`SHA256SUMS`。另：若将来引入 `rust-toolchain.toml` 钉工具链，建议一并入库（本仓当前无此文件，工具链浮动见 S5）。
- 与 S4 呼应：lock 已生成不等于构建被 lock 约束——CI/脚本不加 `--locked` 时，`Cargo.toml` 与 lock 不一致会被 cargo 静默改写 lock 而不是报错。

### 4.2 CI（.github/workflows/ci.yml，共 149 行）

做对的项（先确认）：

- 顶层 `permissions: contents: read`（:8-9）对全部 job 生效、无任何 job 提权，无 secrets 使用，是最小权限的正确写法；触发器为 `push`/`pull_request`/`workflow_dispatch`，无 `pull_request_target`，fork PR 场景无提权面。
- audit/deny 步骤无 `continue-on-error`，失败即红（:58-60 注释与实现一致）。
- 产物 staging（:134-148）：`dist-artifact/` 内**恰为 `PassGen-Next.exe` + `SHA256SUMS`（标准 sha256sum 两空格格式）**，且 `if-no-files-found: error`，无多余文件。
- PE Machine 0xAA64 校验独立成步（:112-132），思路正确（不依赖 dumpbin 可用性）。

问题项：

| 编号 | 严重度 | 证据 | 建议 |
|---|---|---|---|
| S5 | 中 | 全部 actions 均为可移动标签：`actions/checkout@v4`（:19,44,90）、`actions/upload-artifact@v4`（:145）、`taiki-e/install-action@v2`（:65,75）、`dtolnay/rust-toolchain@stable`（:22,47,93，分支引用+stable 频道双浮动）。cargo-audit/cargo-deny 的 `tool:` 未带版本（:67,77），每次运行取当时最新版 | 全部 pin 到完整 40 位 commit SHA 并以注释标注对应版本（action 本身惯例）；`tool:` 写成 `cargo-audit@<版本>`/`cargo-deny@<版本>` 形式。文档类 action（如 rust-toolchain 的 `@stable`）惯例可接受，但对安全定位的项目应 pin 到具体工具链版本（或配套 `rust-toolchain.toml`）。另补 `.github/dependabot.yml`（github-actions + cargo 生态）保持 pin 可维护——本仓当前无 dependabot 文件 |
| S4 | 中 | `cargo test --workspace`（:53）、`cargo clippy`（:56）、`cargo build --release`（:98）均无 `--locked`；`cargo audit`（:71）与 `cargo deny check`（:81）基于现有 lock 读取，不改写，但前三者可静默漂移 | 三条命令各加 `--locked`（与本仓已生成 lock 的事实对齐）；本地脚本同加（§5） |
| S9a | 低 | audit/deny 仅在 `windows-11-arm` 矩阵腿执行（:63-81 的 `if:`），且注释自认 ARM runner 无预编译二进制时 install-action 回退源码编译（:61-62）——时间成本与当次编译面扩大 | 结构可保留，但须在 pin 工具版本后确认 ARM 预编译可用性；或把 audit/deny 挪到 `windows-latest` 腿（与架构无关），避免“ARM runner 不可用→安全检查整体缺席”的单点 |
| S9b | 低 | CI 内联 PE 校验（:112-132）与 `scripts/verify-pe.ps1` 重复实现同一逻辑，双源日后可漂移 | CI 已 checkout 全仓，建议改调 `scripts/verify-pe.ps1 -Path ...`，单一事实源 |
| — | 低/建议 | 无任何构建 provenance：无 SLSA attestation、无 SBOM 生成、无签名；`.github/workflows/` 下只有 `ci.yml`，无 release 工作流，推定发布为人工路径 | 发布流程补：SBOM 文件（按目标图从 Cargo.lock 生成）、构建环境记录（rustc/cargo 版本+lock 的 sha256）写入 Release notes；有余力可加 `actions/attest-build-provenance`。属发布加固建议，非当前缺陷 |
| — | 信息 | runner 标签 `windows-latest`/`windows-11-arm` 浮动 | 行业常规可接受，仅记录在案 |

## 5. scripts 与文档一致性

### 5.1 scripts/*.ps1（已全文阅读，grep 复核）

| 检查点 | build-and-package.ps1 | verify-pe.ps1 |
|---|---|---|
| 下载远程内容 | **仅**目标缺失时一条 `rustup target add aarch64-pc-windows-msvc`（:144-149），确有网络面，但为 rustup 官方渠道、且在文件头（:10-12、:59-61）已明示“may require network”；无 `Invoke-WebRequest`/`curl`/`DownloadString`/`Expand-Archive` 等任意下载（grep 零命中）。`cargo build` 本身经 crates.io 拉取 lock 内包，属预期面 | 无（纯本地 `[System.IO.File]::OpenRead`，:93） |
| UPX/压缩 | **无 UPX**，:28 明示 “No external compression tool is used”；grep `UPX` 零命中。正面——UPX 壳化 exe 易触发杀软误报，当前裸 PE 是正确选择 | 不涉及 |
| 生成文件 | 输出目录恰 2 文件：版本化 exe + `<exe>.sha256`（标准格式，:214-221）；无额外文件。目标目录 `target/` 下的构建残留为 cargo 常规产物（已被 .gitignore 覆盖） | 无写文件，`Write-Host`/`Write-Output` 而已 |
| 问题项 | **S4 同源**：`cargo build`（:169）未加 `--locked`。另版本号硬编码 `$Version='0.1.0'`（:84）靠注释（:62-63）提醒手抄同步，漂移时打出错误命名产物——低级，建议改为读根 `Cargo.toml` 的 `[workspace.package] version` 或 `cargo metadata` | 无实质问题 |

两脚本均为 PowerShell 5.1 兼容语法、无第三方模块依赖，与“离线、最小”定位一致；`verify-pe.ps1` 不被 CI 调用一事已在 S9b 记录。

### 5.2 LICENSE 与 deny allow 清单一致性

- 根 `LICENSE` 为标准 MIT 全文（© 2026 PassGen-Next contributors）；根 `Cargo.toml` `[workspace.package] license = "MIT"`，两成员 crate 均 `license.workspace = true`。MIT 在 deny allow 清单中——一致，无冲突。
- 链接进 exe 的 6 个外部 crate（§1.2）表达式**全部含 MIT 分支**（MIT OR Apache-2.0 或 Apache-2.0 OR MIT），即从法律上可统一按 MIT 分支分发并行使 MIT 的“通知义务”；deny 清单同时含 Apache-2.0 则保留了另一条合规路径。两条路都合法，但 THIRD_PARTY 必须**明示所选分支**，不能含糊。
- 现状缺口（S7，中低）：全仓无 `THIRD_PARTY*`/`NOTICE*` 文件（glob+grep 确认；文档中的“第三方”均指第三方剪贴板工具，与此无关），README 的下载校验节（:34-42）只描述 `PassGen-Next.exe`+`SHA256SUMS`。代码分发（含二进制）时 MIT 条款要求在副本/实质部分中包含版权声明与许可声明——当前发布形态下该义务无落点。

### 5.3 发布时 THIRD_PARTY 清单应含什么（供主智能体在发布时从 Cargo.lock 生成）

头号建议：发布时按 release tag 的 `Cargo.lock` 生成 `THIRD_PARTY.md`（或 `NOTICE` 文本文件）并作为 Release 资产与 exe+SHA256SUMS 并列存放、Release notes 中链接仓库内同 tag 文件；至少含下表两层信息，并原文转录各 crate 的 LICENSE 文件中版权行（勿转写近似年份，下表为本机 registry 实测的版权行，供起草时核对出处）：

A 层——实际链接进交付 exe（须附完整版权+许可通知，建议按 MIT 分支声明）：

| crate（锁定版本） | License 表达式 | 版权声明（出处：crate 内 LICENSE 文件） |
|---|---|---|
| cfg-if 1.0.5 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| getrandom 0.3.4 | MIT OR Apache-2.0 | Copyright (c) 2018-2025 The rust-random Project Developers（年份以发布时锁版内 LICENSE-MIT 原文逐字复核为准） |
| zeroize 1.9.2 | Apache-2.0 OR MIT | Copyright (c) 2018-2026 The RustCrypto Project Developers（域名年份范围同上要求复核） |
| windows-sys 0.59.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation |
| windows-targets 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation |
| windows_aarch64_msvc 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation；另注：含预编译 `windows.0.52.0.lib`（源自 windows-rs 项目对 Windows SDK 的生成，与 build.rs 的 link-search 行为一并声明） |

B 层——仅存在于 lock 全目标解析、未进入本次构建（写入 SBOM 并注明“lock 中存在、未链接进本产物”，不必附全文通知，但建议列表）：libc 0.2.191、r-efi 5.3.0（注明 LGPL-2.1-or-later 为 OR 备选分支、本产物不适用该目标）、wasip2 1.0.4+wasi-0.2.12、wit-bindgen 0.57.1、以及 7 个非 aarch64_msvc 的 windows_* 0.52.6 包（windows_aarch64_gnullvm、windows_i686_gnu、windows_i686_gnullvm、windows_i686_msvc、windows_x86_64_gnu、windows_x86_64_gnullvm、windows_x86_64_msvc，均 MIT OR Apache-2.0，Microsoft Corporation）。

同时建议附带：机读 SBOM（CycloneDX/SPDX，由 Cargo.lock 生成）、构建记录（目标三元组、rustc/cargo 版本、Cargo.lock 的 SHA256），三者与 `SHA256SUMS` 一同作为发布资产。注意：`scripts/build-and-package.ps1` 目前不产出上述任何清单，发布流程需由主智能体在打包环节补上（本审查不改脚本）。

`SECURITY.md:53` 自述“CI 中运行 cargo audit 与 cargo deny check”与 ci.yml 实现一致（受 S9a 单腿结构局限），表述属实。

## 6. 未验证项总表（诚实边界）

| 项 | 状态 | 何时/如何闭环 |
|---|---|---|
| `cargo deny check` 实际通过与否 | **未验证**：本机未装 cargo-deny | 在已装/CI 环境首次运行时确认；建议发布前本地补跑一次并回填结论 |
| 17 个外部包 yanked 状态 | 未验证（audit 不查） | 同上，deny advisories 检查 |
| `r-efi` LGPL OR 分支的裁决、windows-* 小写 license 文件识别置信度 | 静态推断可过，未实测 | 同上 |
| 删除 Threading/Shell_Common 两 feature 后可编译 | 静态映射判未使用，未删改构建 | 主智能体删后 `cargo build/test --locked` 验证 |
| CI 浮动 latest 工具（audit/deny/toolchain）未来版本兼容 deny.toml | 未知（随上游漂移） | pin 版本（S5）后转为确定性 |
| 文档比对基准时效 | 本节 schema 判定基于 2026-12-14 抓取的 cargo-deny 官方文档 | 工具版本 pin 后以该版本文档为准复核 |

## 7. 修复优先级建议（汇总）

1. **发布前**：生成 A/B 两层 THIRD_PARTY + SBOM 并随 Release 发布（S7）；确认 `Cargo.lock` 入库并打 tag（§4.1）；本地补跑 `cargo deny check` 关闭 §6 前三项未验证（S1 连带）。
2. **改配置（小改）**：`deny.toml` 改 `yanked = "deny"`、`multiple-versions = "deny"`，删除 allow 中 5 项未用许可并移除 `unused-allowed-license = "allow"`（恢复默认 warn），可选加 `wildcards = "deny"` 并登记两个 build.rs 审查结论（S1/S2/S3）。
3. **改 CI/脚本**：所有 cargo build/test/clippy 加 `--locked`（S4）；actions 与 audit/deny 工具版本 pin 到 SHA/确定版本并加 dependabot（S5）；CI 改调 `verify-pe.ps1` 去重（S9b）。
4. **小清理**：删 `Win32_System_Threading`、`Win32_UI_Shell_Common` 两 feature 并验证（S6）；`.gitignore` 补 `/dist/`、`/dist-artifact/`、`*.sha256`、`SHA256SUMS`（S8）。
