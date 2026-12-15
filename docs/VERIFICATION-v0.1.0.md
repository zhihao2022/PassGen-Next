# PassGen-Next v0.1.0 验收记录

> 历史记录：本文仅记录 v0.1.0。

日期：2026-12-14。环境：本机 ARM64 设备（NVIDIA RTX Spark N1X，ARM64），Windows 11（Build 28000），
`rustc/cargo 1.99.1`，目标 `aarch64-pc-windows-msvc`（原生 ARM64 构建与运行，非转译）。

## 交付物

- `dist/PassGen-Next-v0.1.0-windows-arm64.exe`：145,408 字节（0.1387 MiB），PE Machine `0xAA64`（ARM64）、PE32+、5 节。
- SHA-256：`dcac8821da8b452d4bf9a9dabf7ab112ab1f5f80db96bc2bba50d7e7f93a1fa7`
  （同名 `.sha256` 文件与 `scripts/build-and-package.ps1` 的构建输出一致）。
- 完整源码（两 crate）、`Cargo.lock`、MIT `LICENSE`、`README.md`、`SECURITY.md`、
  `THIRD_PARTY_LICENSES.md`、CI 与打包/校验/测量脚本。

## 门禁结果（最终代码）

| 检查 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 通过，零警告 |
| `cargo test --workspace` | **61 passed**（core 单测 27 + core 集成动态 27 + clipboard 单测 7），doc-tests 0 |
| `cargo audit` | 1641 条 advisory DB，扫描 19 包，**漏洞 0**（`--deny warnings` 亦为 0） |
| `cargo deny check` | **通过，零警告**（advisories/bans/licenses/sources ok）。本机源码安装 cargo-deny 因缺 `clang`（其依赖 `ring`）失败，改用官方预编译 `cargo-deny 0.22.3`（x86_64，下载时按发布方 SHA-256 校验一致），在 ARM64 Windows 上模拟运行该*工具*完成检查；产品本体为原生 ARM64 构建，不受影响 |

## 安全审查结论（四路静态 + 两路调研，详见 docs/）

- 随机数与数学（`review-math-rng.md`）：拒绝采样 `T=256-(256%N)`（`u16` 处理整除 256）、
  整串重生成保条件均匀性、DP 概率递推熵，均通过；发现并已修 **MATH-03**（内层批次无上限，
  可能被故障随机源拖成无限循环）→ 新增每候选 100 批上限与回归测试；`strength_for_entropy(NaN)` 改为 fail-closed。
- 内存与 FFI（`review-ffi-memory.md`）：无阻塞；两项重要问题已修——`wnd_proc` 改分段借用
  （DestroyWindow/模态框/默认销毁均在借用释放后执行）、密码显示路径改 `Zeroizing` 宽字符；
  `WM_CREATE` 现检查全部 18 个控件句柄。所有权矩阵其余通过。
- 隐私与剪贴板（`review-privacy-clipboard.md`）：无严重问题；已修——标记前置于正文（fail-closed）、
  `OpenClipboard` 有界重试（5×20ms）、清除失败保留 token 并在关窗时二次重试（最终失败弹窗提示手动清除）、
  `SetTimer` 结果检查与剩余时间播报；关锁瞬间微秒级竞态已在 `clipboard.rs`、`SECURITY.md`、`README.md` 诚实披露。
- 供应链（`review-supply-chain.md`）：直接依赖仅 `getrandom 0.3.4`、`zeroize 1.9.2`、`windows-sys 0.59.0`；
  已修——删 2 个无用 windows-sys feature、CI 全部 `cargo` 命令加 `--locked`、`deny.toml` 收紧
  （yanked=deny、多版本=deny、未用许可=deny 且只留实际用到的 3 项许可）、新增 Dependabot。
  GitHub Actions 的 action 标签未做 SHA pin（无法在本地核实哈希），靠 Dependabot 跟踪，列入未验证项。
- 剪贴板格式调研（`research-clipboard.md`）：三格式均传真实 `HGLOBAL`（非 NULL，避免延时渲染语义），
  已在实现中落实（`Exclude…`=DWORD 1，`CanInclude…`/`CanUpload…`=DWORD 0）。
- windows-sys API 核查（`research-windows-sys.md`，113 项）：落实了正确 feature 名
  （`Win32_UI_Shell_CommonControls` 不存在）、`ICC_*_CLASSES`、`TBM_GETPOS=WM_USER` 等。

集成期发现并修复的阻塞 bug：剪贴板序列号必须在 `CloseClipboard` 之后读取
（持锁读取时关锁后还会因系统合成格式递增，定时清除永远比对失败）——已修并由动态测试回归确认。

## 动态测试结果

- GUI/剪贴板端到端（`dynamic-test-report.md`，N 在重构后由主智能体用同一 harness 复跑）：**8/8 PASSED**——
  初始状态与熵 209.7 bit、默认隐藏圆点、参数变更使密码失效、「15 秒定时清除真生效」
  （`CF_UNICODETEXT` 消失、序列号变化）、他人替换后不误清（哨兵完好）、连续复制更新期限、
  关窗清理且退出码 0、快速启停 5 次。报告不含任何密码。
- 性能（`dynamic-perf-report.md`，1000 采样/配置 + 20 预热，最终代码重跑）：
  默认配置生成延迟 median **2.2 µs** / p95 2.4 µs / max 6.8 µs；长度 128 median 2.7 µs / max 68.8 µs，均远优于 10 ms 目标。
- 核心数学动态测试：64 种参数组合、拒绝采样定点映射（N=10/94/32）、熵大穷举与容斥交叉验证、
  分布检验（统计证据，仅辅助）均在 27 项集成测试内覆盖（见 G 的 `dynamic_tests.rs`）。

## 内存与空闲占用（如实记录，含未达标项）

- 空闲总工作集（Release，启动后 2–20 s 多次采样稳定）：**17,182,720 字节 = 16.39 MiB（17.18 MB）**，
  高于 15 MB 工程目标；其中**私有内存仅 2,433,024 字节（2.32 MiB）**，其余约 14.9 MB 为
  与系统共享的 DLL 页（ntdll/kernelbase/user32/gdi32/comctl32/ucrt 等，任何原生 Win32 GUI 在本机均需加载）。
  试将 Segoe UI 自建字体换成库存 GUI 字体仅省约 0.2 MB，已回滚；未采用工作集修剪等指标粉饰手段。
  若按「私有工作集」口径则为 2.32 MiB，远低于目标。结论：15 MB 目标在总工作集口径下未达标，特此明示。
- 空闲 CPU：3 秒采样增量 **0 ms**（N 的 5 秒 debug 采样同为 0.0 ms），无持续轮询（仅复制后的单次定时器）。

## 未验证项（不虚报）

1. 真实鼠标拖拽滑块、真实键盘输入、鼠标展开下拉：以同路径的程序化消息（`WM_HSCROLL`/`WM_SETTEXT`）覆盖了处理分支，未做真实输入轨迹测试。
2. DPI 仅代码路径实现（`WM_DPICHANGED` 重建字体/重排），未在多显示器或 125%/150% 下做视觉验收；长密码（128 位）在显示区会被静态控件截断（规格所限）。
3. Windows 剪贴板历史/云同步的真实排除效果未在 Win+V 界面观测；仅按微软文档语义与主流实现设置标记，并以序列号/格式可用性验证了清除行为。
4. GitHub Actions 首次运行未验证：`windows-11-arm` runner 可用性、ARM 腿工具安装回退路径、action 标签的后续版本行为均待仓库首次 CI 确认（配置本身已由本地 YAML 解析与人工核对）。
5. 仓库所有者在 GitHub 设置中启用 Private Vulnerability Reporting 由用户完成（见 `SECURITY.md`），本机未验证。
6. 真实设备验收（用户在自己的 ARM64 Windows 11 设备上运行 `dist` 中的 exe 走一遍生成/复制/清除）由用户完成；本机已完成同等流程的自动化动态测试。
