# PassGen-Next 动态测试报告 — 性能 / 体积 / 延迟（子智能体 M）

> 范围与隔离：本报告只做构建、exe 体积/PE 校验与 `passgen-core::generate()` 微基准。
> **未启动 GUI、未触碰剪贴板**，以免与同一真机上负责 GUI/剪贴板动态测试的子智能体 N 互相干扰。
> 未修改任何 Rust 代码。测量脚本为本仓库新增的独占文件 `scripts/measure-perf.ps1`（PowerShell 5.1 兼容）。

## 测试环境

| 项目 | 值 |
|---|---|
| 测量时间（主运行） | 2026-12-14 18:04:01 +08:00 |
| 机器名 | ARM64 测试机（名称略） |
| 处理器 | NVIDIA RTX Spark N1X (6144-core GPU, 20-core CPU) |
| 架构 | ARM64（`PROCESSOR_ARCHITECTURE=ARM64`） |
| 操作系统 | Windows 11，Version 10.0.28000，Build 28000（NT 10.0.28000.0；控制台代码页下本地化 Caption 乱码，故只记数字版本） |
| cargo | `cargo 1.99.1 (5f94df478 2026-08-27)` |
| rustc | `rustc 1.99.1 (58cf8f9c3 2026-10-13)` |
| rustc host | `aarch64-pc-windows-msvc` |
| 构建目标 | `aarch64-pc-windows-msvc` |
| 微基准目标 | `aarch64-pc-windows-msvc`（与宿主机一致的原生目标，在系统 Temp 独立小工程中构建） |
| 采样数（主运行） | 每种配置 1000 次定时调用（另有每配置 20 次不计数的 warm-up） |

## 方法（`scripts/measure-perf.ps1`）

脚本参数：`-Samples`（默认 1000）、`-SkipBuild` 开关。职责：

1. 未加 `-SkipBuild` 时执行 `cargo build --release --target aarch64-pc-windows-msvc -p passgen-windows`
   （失败时最多重试 3 次、每次等待 10 秒，以容忍同一机器上其他进程短暂占用 cargo 构建锁；主运行实际一次成功，构建用时 4.99s）。
2. 报告 exe 的精确字节数与 MB（1 MB = 1048576 字节），与 ≤1 MB 目标对照。
3. 调用同目录 `scripts/verify-pe.ps1` 校验 PE Machine 为 `0xAA64`。
4. 延迟测量：在系统 Temp 目录下临时生成独立小工程（`%TEMP%\passgen-bench-<guid>`，以路径依赖引用本仓库的 `crates/passgen-core`，release 配置与 workspace 一致：`opt-level="z"`、`lto="fat"`、`codegen-units=1`、`panic="abort"`、`strip=true`，`cargo build --release --offline`），用 `std::time::Instant` 对每次 `generate()` 单独计时，分别测：
   - `default_len32_all_require`：`Config::default()`（长度 32、全四类、`require_each_type=true`）；
   - `len128_all_require`：长度 128、全四类（upper/lower/digits/symbols）、`exclude_ambiguous=false`、`require_each_type=true`。
   统计口径：中位数为排序后中间值（偶数样本取中间两值均值）；p95 用 nearest-rank 法（rank = ceil(0.95·N)，1-based）；同时报告 max/min/mean。单位为微秒（µs）；观测到的计时步进为 0.1 µs（100 ns）。
   计时包含 `generate()` 内部的 validate、charset 构建、系统随机源（`getrandom`）填充、拒绝采样与 require 检查、字符串构造；不包含任何 GUI 渲染或剪贴板操作。基准程序只回传长度汇总（`total_len`），不输出任何生成的密码。
5. 空闲内存 / working set 不在此脚本中测（见“未验证项”），不估算、不伪造。

复现命令：

```powershell
powershell -File .\scripts\measure-perf.ps1                    # 默认 -Samples 1000，含构建
powershell -File .\scripts\measure-perf.ps1 -Samples 1000 -SkipBuild   # 复用已构建 exe
```

## 结果 1：exe 体积与 PE（主运行）

| 项目 | 值 |
|---|---|
| Exe 路径 | `target\aarch64-pc-windows-msvc\release\PassGen-Next.exe` |
| **体积（精确字节）** | **144384 字节** |
| 体积（MB） | 0.1377 MB（144384 / 1048576） |
| 体积（KiB） | 141 KiB |
| ≤ 1 MB 目标 | **是**（144384 字节 ≪ 1048576 字节） |
| PE Machine | `0xAA64`（ARM64），校验通过 |
| NumberOfSections | 5 |
| OptionalHeader Magic | `0x20B`（PE32+） |
| SHA256 | `ab1cfb45d649f1f3042fcf2588c58555750d275be04fb5c1adb33f0aa1caa5d2` |

体积数值在主运行后由独立 `Get-Item` 复核一致（144384 字节），`verify-pe.ps1` 复跑亦确认 Machine `0xAA64` / ARM64、5 个 section、OptionalHeader `0x20B` (PE32+)。

## 结果 2：generate() 延迟（主运行，N=1000/配置）

| 配置 | 样本数 | 中位数 median (µs) | p95 (µs) | max (µs) | min (µs) | mean (µs) |
|---|---|---|---|---|---|---|
| 默认（长度 32，全类 + require） | 1000 | **2.300** | **2.900** | **24.100** | 2.100 | 2.400 |
| 长度 128（全类 + require） | 1000 | **2.900** | **3.400** | **9.700** | 2.700 | 2.910 |

≤10 ms 判定（10000 µs）：默认配置的 **median / p95 / max 三者全部 ≤ 10 ms**——
中位数 2.300 µs = 0.0023 ms，p95 2.900 µs，最大值 24.100 µs = 0.0241 ms，均比 10 ms 预算低约两个数量级以上。
长度 128 配置同样远低于 10 ms（最大 9.700 µs）。

注：默认配置 max（24.100 µs）为 1000 个样本中的单个最大值，对调度抖动敏感（同台真机上另有子智能体在做无关的 GUI 测试），故同时报告 median/p95；不作因果归因。

### 辅助复运行（-SkipBuild，N=100，仅作分支与复现性确认，不替代上表）

2026-12-14 18:04:33 +08:00 以 `-SkipBuild -Samples 100` 复运行脚本：exe 仍为 144384 字节、SHA256 相同、PE Machine `0xAA64`；
延迟量级一致——默认配置 median 2.200 µs / p95 2.300 µs / max 2.800 µs；长度 128 配置 median 3.000 µs / p95 3.100 µs / max 3.200 µs。

## 未验证项（如实声明，不伪造）

| 项目 | 状态 | 原因 |
|---|---|---|
| 空闲内存 / working set | **未验证** | 必须启动 GUI 才能测；本子智能体按分工不启动 GUI、不与 N 的 GUI 测试相互干扰。该项由 N 在 GUI/剪贴板动态测试中覆盖，本报告不引用任何未经本脚本测得的内存数字。 |
| GUI 启动延迟、点击“生成”到界面刷新的端到端延迟 | **未验证** | 同上，需启动 GUI；本报告的延迟仅为 `passgen-core::generate()` 函数级微基准。 |
| 剪贴板写入延迟 | **未验证** | 按分工不触碰剪贴板，避免与 N 的剪贴板测试互相干扰。 |
| -SkipBuild 以外的脚本参数组合（如极端 Samples 取值） | 未逐一验证 | 已实际验证默认路径（1000 样本含构建）与 `-SkipBuild -Samples 100` 路径。 |

## 临时工程清理确认

- 主运行临时工程：`%TEMP%\passgen-bench-<guid>`（已删除）
- 辅助复运行临时工程：`%TEMP%\passgen-bench-<guid>`（已删除）
- 脚本在 `finally` 中递归删除临时工程并回检；两次运行均报告 `deleted=True, exists=False`。
- 主运行后独立复核：`Test-Path` 为 `False`，且 `%TEMP%` 下 `passgen-bench-*` 残留目录数为 **0**（辅助复运行后再次复核仍为 0）。
- 临时工程从未写入仓库；仓库内仅新增 `scripts/measure-perf.ps1` 与本报告 `docs/dynamic-perf-report.md`（构建产物位于既有 `target\` 下）。

## 结论

- **体积达标**：`PassGen-Next.exe` 为 **144384 字节（0.1377 MB）**，小于 1 MB 目标，PE Machine 确认 `0xAA64`（ARM64）。
- **延迟达标**：默认配置 `generate()` 中位数 **2.300 µs**、p95 **2.900 µs**、最大值 **24.100 µs**，全部 ≤10 ms；长度 128 全类配置中位数 2.900 µs、p95 3.400 µs、最大值 9.700 µs，同样远低于 10 ms。
- **未验证**：空闲内存/working set、GUI 端到端启动/生成延迟、剪贴板延迟——需启动 GUI，由子智能体 N 的测试覆盖，本报告不作任何数字背书。
