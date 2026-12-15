# v0.2.0 Windows 双架构与脚本回归静态审查（第二批 R5）

- 审查对象：提交 `9b607ec`（`git rev-parse HEAD` 核对一致，父提交 `2243b63`）
- 审查方式：只读审查 + 本机 ARM64 短路径实跑（见第 7 节）；未改任何源码，唯一新建文件为本文档
- 范围：`.github/workflows/ci.yml`、`scripts/build-and-package.ps1`、`scripts/verify-pe.ps1`、
  `scripts/measure-perf.ps1`、`scripts/windows_gui_test.py`，及
  `crates/passgen-windows`、`crates/passgen-core` 在 `2243b63..9b607ec` 的 diff；
  `release.yml` 仅作为第 5 节命名/集成对照，根 `Cargo.toml`/`Cargo.lock` 仅作零逻辑结论的旁证
- 行号缩写：`CI`=`.github/workflows/ci.yml`；`BP`=`scripts/build-and-package.ps1`；
  `VP`=`scripts/verify-pe.ps1`；`MP`=`scripts/measure-perf.ps1`；`GT`=`scripts/windows_gui_test.py`；
  `REL`=`release.yml`；`APP`=`crates/passgen-windows/src/app.rs`

## 总体结论

6 个审查重点的结论（源码零逻辑改动、双架构矩阵配对正确、GUI 脚本不打印密码、
脚本参数化默认兼容、PE 命名分工明确、ARM64 导入面仅系统面）经核查**基本成立**，
未发现高危问题。需注意：① 本机 x86_64 只做过 `check`、未链接出 exe，x64 的
PE/import/GUI 证据只能来自 CI `build-release` 腿，本地未验证（第 6 节明示）；
② CI 把产物上传置于 GUI 测试之后、且 `python` 裸命令无预检，GUI 会话或镜像漂移
会连带吞掉该腿的构建/PE 证据（R5-01，中）；③ 其余为超时、清理标志时机、
仿真基准标签等低/信息项。

| 编号 | 严重度 | 问题 | 位置 |
| --- | --- | --- | --- |
| R5-01 | 中 | `build-release` 产物上传在 GUI 测试之后且 GUI 步无容错：`python` 裸命令依赖镜像预装、无 setup-python/预检；GUI 会话不可用或 python 不可用时整腿失败且不上传产物，PE/构建证据一并丢失（`release.yml` 不受影响，其 Windows job 独立重构、无 GUI 步） | `CI:117-127`、`CI:167-183` |
| R5-02 | 低 | 同步 `SendMessageW` 无超时（无 `SendMessageTimeout`），且 CI 各 job 均未设 `timeout-minutes`；应用 UI 线程挂死/模态时步骤可无限阻塞，与 `CI:125`「脚本内部所有等待都有上限」表述不完全一致（其余等待均有界，见第 3 节） | `GT:175-176`、`CI:125` |
| R5-03 | 低 | `clipboard_may_hold_test_secret` 在点击 Copy 后、验证成功后才置位；验证超时抛错的窗口期里若清理又升级到 terminate/kill，测试密码可能滞留剪贴板（优雅关闭路径有应用侧 `WM_CLOSE` 清理兜底，故仅低） | `GT:490-512`（点击 `:495`、置位 `:509`）、`GT:586-607` |
| R5-04 | 低 | `measure-perf` 在 ARM64 主机以 `-Target x86_64-...` 测得的是仿真（Prism）时序，仅在执行前打一行 warning，最终 summary/返回对象无「原生/仿真」标识字段，下游读对象易把仿真数当原生 x64 数 | `MP:444-452`、`MP:506`、`MP:537` |
| R5-05 | 低 | 哨兵等待对「打不开剪贴板 `(None,None)`」按失败处理（误报路径），与定时清除步「仅 `has is False` 才算已清除、None 继续轮询」的宽容处理不一致；只会误报失败、不会误放，属 CI flake 风险 | `GT:566-568` vs `GT:533-537` |
| R5-06 | 信息 | `measure-perf` 对「aarch64 bench 在 x86_64 主机不可运行」的拒绝发生在 exe+bench 都构建完之后（执行前拦截，结论正确，但白跑构建）；可在已有 std 预检处提前判 | `MP:233-251`、`MP:444-447` |
| R5-07 | 信息 | `fmt` job 在 x64 runner 上安装 `aarch64` target 却不用（仅 `cargo fmt`，与架构无关），白下载一份 std；CI PE Machine 校验为内联重写而非复用 `verify-pe.ps1`，两实现存在漂移面（结果对合法 exe 等价） | `CI:17-28`、`CI:141-163` vs `VP:71-240`、`REL:154,201` |
| R5-08 | 信息 | 日志计数错误：实际按 ID 解析 13 个控件，`ok` 文案写「18 controls」 | `GT:411-420`（列表 `:413-416` 共 13 个 ID） |
| R5-09 | 信息 | `stable_clipboard_sequence` 只隔 0.15s 复读一次序号、不比较两次是否相等，「stable」名实不符；`copy_and_verify` 中格式可用性取第一次读、`seq_after` 取第二次读，二者间隙内变化不复核（调用方后续均为 fail-closed 比较，影响仅误报） | `GT:296-302`、`GT:503-512` |
| R5-10 | 信息 | `--timeout-scale` 只拒 `<=0`/NaN（NaN 比较为 False 恰被拒），`inf` 可通过并使全部 deadline 变无限；通用异常在 `GT:655` 打印 `exc` 原文——现行各 Fail 文案经审计不含文本（第 3 节），仅理论面 | `GT:631-646`、`GT:654-656` |

---

## 逐项核查（对应审查重点 1–6）

### 1) 源码零逻辑改动结论 — 成立（且强于「仅注释/格式化」）

- `git diff 2243b63..9b607ec -- crates/passgen-windows crates/passgen-core` 输出为空，
  `--name-status` 亦为空：两 crate **零文件、零行**改动，不存在需要逐行判断的
  注释/格式化改动，逻辑改动自然为零。`crates/passgen-windows/Cargo.toml`
  （含 `windows-sys 0.59` features）也在此零 diff 内。
- 旁证（范围外但与「零逻辑」相关，根 `Cargo.toml`/`Cargo.lock`）：
  - `version 0.1.0→0.2.0`、新增成员 `passgen-android`、description 改字样——元数据变更；
  - 新增 `[profile.android-release]`（`inherits="release"`、`panic="unwind"`）——
    注释与 diff 上下文均表明 Windows 仍走 `[profile.release]`
    （`opt-level="z"`、`lto="fat"`、`codegen-units=1`、`panic="abort"`、`strip=true` 未变行）；
  - `Cargo.lock` 仅 `passgen-core`/`passgen-windows` 的 version 字段与新增
    `passgen-android` 包条目（依赖仅 `passgen-core`），无依赖版本变化。
  - Windows crate 源码无 `env!("CARGO_PKG_VERSION")` 类引用（全文检索仅
    `Cargo.toml:3 version.workspace = true` 与 `windows-sys` 版本行），故版本戳
    仅落盘到包元数据，不改变运行逻辑。
- 结论：v0.2.0 Windows exe 与 v0.1.0 为同一源码逻辑重建（本地两版 exe 同为
  145408 字节亦与此一致，但字节大小不作独立证据）。

### 2) `ci.yml` 双架构矩阵 — 配对正确；`--target` 无额外跨架构依赖；GUI 步 python 为唯一隐含依赖

配对总表（全部原生、无交叉编译）：

| job | runner | target | 依据 |
| --- | --- | --- | --- |
| `fmt`（`CI:12-28`） | `windows-latest`（x64） | 仅装 aarch64 target 不用 | rustfmt 与架构无关，注释 `CI:14-16` 自述；仅冗余下载（R5-07） |
| `test-arm64`（`CI:30-69`） | `windows-11-arm` | `aarch64-pc-windows-msvc`（安装 `CI:39`、test `CI:45`、clippy `CI:48`） | runner 原生三元组即 aarch64，测试二进制本机直跑 |
| `test-x64`（`CI:71-89`） | `windows-latest` | `x86_64-pc-windows-msvc`（`CI:80,84,87`） | runner 原生三元组即 x86_64 |
| `build-release`（`CI:91-108`） | matrix：`windows-11-arm`/`windows-latest` | `aarch64-...`→`0xAA64` / `x86_64-...`→`0x8664`（`CI:99-107`） | 与 `REL:130,142` / `REL:179,189` 的配对逐字一致 |

- `needs: [fmt, test-arm64, test-x64]`（`CI:93`）使双架构测试+fmt 全过才构建发布；
  `fail-fast: false`（`CI:95`）保证一腿失败不连坐另一腿产物。
- `test/clippy --target` 是否另下载 std 之外依赖：否。两条 test 腿的 `--target`
  与 runner 原生三元组相同，dtolnay 动作已在安装步（`targets:` 参数）装好该
  **原生** std（ARM 腿装的即宿主 std，属重装同份）；显式 `--target` 不触发
  交叉工具链或额外系统库。crates 依赖走 `--locked`（`CI:45,48,84,87,118`），
  `windows-sys` 按目标选的架构子包包含在同一 lock 闭包内。`--workspace`
  现含新成员 `passgen-android`（纯标准库手写 JNI 指针代码、无 android 专属
  依赖与 cfg 门），Windows 腿会以 Windows 目标编译它并跑其单元测试——
  这是宿主可移植性检查，不构成安卓 ABI 证据（安卓证据在 android 工作流），
  亦不额外需要 `aarch64-linux-android` std。
- `cargo audit`/`cargo deny` 只在 ARM 腿跑一次（`CI:50-69`，x64 腿注释
  `CI:89`），二者结果与架构无关，取舍成立；且均未设容错继续，失败即红。
- 第三方 action 全部钉 40 位 SHA（checkout/rust-toolchain/install-action/
  upload-artifact），相较 v0.1.0 的 `@v4`/`@stable` 浮动引用为收紧项。
- GUI 测试步 python（R5-01）：`CI:127` 为裸 `python scripts/windows_gui_test.py ...`，
  无 `setup-python`、无版本预检，注释 `CI:121-122` 明示「依赖 runner 预装的 python」。
  风险处置现状为**明示失败**而非静默跳过（`CI:124-125` 不设 `continue-on-error`），
  取舍方向正确；但概率侧证据是隐含的——本轮查阅当前 `windows-11-arm`
  镜像 README（runner-images，2026 年在用镜像）：Cached Tools 与 Language
  Runtimes 均列 Python 3.13.17（另有 3.12.10/3.14.10/3.15.2），
  `windows-latest`（x64）镜像亦然，故当下两腿大概率可解析到真解释器。
  残余风险：两标签均为浮动镜像（ARM 镜像已在 VS2022→VS2026 迁移中），
  PATH 解析无契约保证，WindowsApps 的 `python.exe` 商店桩若排在前面会直接失败；
  且失败发生在 staging/upload 之前（`CI:126-127` 在 `CI:167-183` 之前），
  该腿连已构建 exe 的 PE 证据也一并丢失。脚本对「无窗口」已区分进程存活/早退
  （`GT:395-409`），但镜像缺 python 时只剩一条 PowerShell 命令未找到错误。
  建议（仅报告，不改码）：加钉 SHA 的 setup-python（并按 matrix 选原生架构版本）
  或独立 `python --version` 预检步；并将 staging/upload 前置或设 `if: always()`，
  使 GUI 会话类失败不吞产物（job 仍保持红）。注意 `REL` 完全不走此路，
  正式发版资产不受此项影响，仅 CI 证据受影响，故定级为中而非高。

### 3) `windows_gui_test.py` 密码不进输出 — 结构成立；超时除同步消息外有界

密码泄漏面逐行审计（全文件检索 `get_text(`/`password_display_state(`/
`find_child_text(`/`print(`/`raise Fail(`/`check(` 共核对全部调用与输出点）：

- 剪贴板**内容从不读回**：Win32 绑定（`GT:107-150`）只有
  `IsClipboardFormatAvailable`、`GetClipboardSequenceNumber`、`SetClipboardData`、
  `EmptyClipboard`，**无 `GetClipboardData` 绑定**；
  `clipboard_state`（`GT:281-293`）只返回 `(CF_UNICODETEXT 可用 bool, CloseClipboard
  后的序号)`。哨兵同理只写不读（`GT:305-336`），回读断言仅「格式在 + 序号相等」
  （`GT:550-553`、`GT:570-573`），从不比较内容。
- 密码显示控件文本只经 `password_display_state`（`GT:262-265`）读取，
  对外只返回 `(len, 是否全为 •)`，原文在函数内丢弃；若应用误把明文放进该
  控件，测试失败信息亦只含长度/全点阵布尔（`GT:450-457,469-475`）。
- 其余 `get_text` 调用点仅三处：长度编辑框（值只以
  `len=` 与 `value_ok=` 布尔出镜，`GT:439-440`）、熵标签（`GT:445-448`）、
  状态标签（`GT:517-522`）。后两者均以 `exclude={密码显示控件}` 调用
  `find_child_text`（`GT:445-446`、`GT:517-518`）；熵标签文本在 `GT:448`
  被原文打印，但该控件显示的是当前配置的熵估计（非密码），且调用在生成之前。
  本机实跑输出 `entropy_text='熵：209.7 bit（很强）'` 佐证其为配置文本。
- 全部 29 处具体 `Fail/check` 文案只嵌入 pid/退出码、滑块位置、复选框布尔、长度值、
  序号、has_cf 布尔、时长——无一嵌入控件原文；唯 `GT:655` 的通用 harness
  异常打印 `exc` 原文（R5-10 理论面，现行路径下无含密来源）。
- 超时齐全性：有界路径为 `open_clipboard_retry` 死线（`GT:271-278`，调用方
  一律 scaled 1–3s）、`wait_until`（`GT:365-375`；生成/失效 5s、拷贝 8s）、
  `find_window` 15s×scale（`GT:397-409`）、定时清除死线「拷贝后 15+17×scale」
  （`GT:525-538`）、哨兵等待「到期后 15+3×scale」（`GT:559-573`）、关窗等待
  `scaled(10)+5`（`GT:575-583`）、清理升级 5s/3s/3s（`GT:586-602`）。
  唯一无界点为同步 `SendMessageW`（`GT:175-176`，R5-02）。
- 哨兵读回布尔处理：`clipboard_state` 打不开返回 `(None,None)`（`GT:283-284`），
  三种返回形态被调用方区分使用——定时清除仅 `has is False` 才判已清除（`GT:534`，
  None 不误判）；哨兵循环中 `has is not True` 即判失败（`GT:567`，R5-05 的
  误报取向）；终检 `has and seq_now == seq_sentinel` 在 None 时安全为 False 并
  只打印 `has_cf=`/`seq_match=` 布尔（`GT:571-572`）。`write_sentinel` 五个失败点
  均返回 False 且所有权转移后不再释放（`GT:307-336`），写失败被 `check` fail-closed（`GT:549`）。
- 清理标志时机为 R5-03：置位点在验证成功后（`GT:509`；第二路拷贝 `GT:546`
  同理），点击（`GT:495`）至置位间若验证超时，应用已写入剪贴板而标志仍 False，
  清理时只走优雅关窗——应用 `WM_CLOSE`/`WM_DESTROY` 会清自有剪贴板
  （`APP:459-465`、`APP:1131-1150`）可兜底常态，仅当清理升级 terminate/kill
  （`GT:594-600`）时留尾。本机短路径跑通路径下标志正常置位并已空剪贴板。

### 4) 脚本参数化与默认兼容 — 均成立；误配拒绝实测通过

- `build-and-package.ps1`（`BP`）：不带参数仍产 **v0.2.0 arm64**——疑问就此澄清：
  `-Target` 默认 `aarch64-pc-windows-msvc`（`BP:99-101`）、`-OutputDir .\dist`（`BP:96-97`）、
  `-Configuration Release`（`BP:89-91`）与旧默认逐项相同；旧代码内常量
  `$Version='0.1.0'` 改为参数 `$Version='0.2.0'`（`BP:103-104`，校验在
  `BP:133-135`），旧版输出名 `PassGen-Next-v0.1.0-windows-arm64.exe` 仅版本号
  差异变为 v0.2.0，架构标签/期望机器仍由三元组推导（`BP:110-125`）。
  其余流程不变：rustup 缺该 target 时自动安装（`BP:186-196`）、
  `cargo build --release -p passgen-windows`（`BP:214-218`）、经同目录
  `verify-pe.ps1 -ExpectMachine` 校验（`BP:233-246`），产物为
  `PassGen-Next-v<Version>-windows-<arch>.exe` + 同名 `.sha256` 边车（`BP:260-267`），
  非 `SHA256SUMS`。文档注释 `BP:82-85` 如实声明脚本不读写根 `Cargo.toml`、
  版本须由发版人同步。本机 `dist\PassGen-Next-v0.2.0-windows-arm64.exe`
  存在（145408 字节，其 `.sha256` 与 exe 及 `target\...\release\PassGen-Next.exe`
  三者 SHA256 一致：`a1c0ae39…eaf8`），与「默认路径曾执行并产出」相符。
- `verify-pe.ps1`（`VP`）对误配的拒绝是双重的：函数在读取文件前校验
  `-ExpectMachine ∉ {0xAA64, 0x8664}` 即抛错（`VP:102-104`，含 `-AllowNonArm64`
  模式亦然——校验先于放行逻辑 `VP:234-237`）；机器不匹配默认抛错、仅
  `-AllowNonArm64` 豁免。脚本参数与函数参数默认同为 `0xAA64`（`VP:67-68`、
  `VP:90-91`，主块透传 `VP:252`），不带参调用维持历史 ARM64-only 行为；
  新增 `ExpectedMachine*`/`MatchesExpected` 为纯增量字段（`VP:216-232`），
  `IsArm64` 语义与旧定义（旧版期望恒为 0xAA64）在数值上不变。唯一口径变化：
  非 PE32+ 仅 warning 不抛错（`VP:263-265`）——机器字段的校验才是合同点，
  两架构合法 exe 均为 PE32+，不构成缺口。
- `measure-perf.ps1`（`MP`）：默认行为与旧版一致——`-Target` 缺省时 exe 三元组
  仍硬编码 aarch64（`MP:111-117`）、bench crate 仍按宿主（无 `--target`，
  `MP:410-415`）、PE 期望仍 0xAA64。传 `-Target` 时其同时驱动 exe 构建/PE
  校验与 bench `--target`（`MP:51-62`）；std 未装则在环境步显式抛错且
  **从不自动安装**（`MP:230-251`，与 `BP:191-194` 的自动安装取向相反，各自注释
  明示）；非法三元组在入口拒绝（`MP:98-101`）。跨架构保护两支：
  aarch64 bench 跑在 x86_64 主机上在执行前明确抛错（`MP:444-447`，不产生
  误导数据，但位置偏晚，R5-06）；x86_64 bench 跑在 ARM64 主机仅 warning
  仿真后继续执行（`MP:448`），标签缺失为 R5-04。另：bench 源码只打印聚合
  `RESULT` 行与长度 sink（`MP:366-377`），且脚本声明不启动 GUI、不碰剪贴板
  （`MP:40-41,177`），无密码泄漏面。
- 拒绝路径本机实测（退出码均为 1，均为写入前拒绝）：
  `verify-pe -ExpectMachine 0x014C`（非法期望值）、对 ARM64 exe 传
  `-ExpectMachine 0x8664`（期望 0x8664 vs 实际 0xAA64，文案正确）、
  `build-and-package -Version '../evil'`（`BP:133-135` 拒绝路径分隔符）、
  `measure-perf -Target bogus-triple`。

### 5) PE 命名三层分工 — 对齐点在 `release.yml` 自身的重命名步，CI 名不被正式发布复用

| 层 | exe 名 | 校验和文件 | artifact 名 |
| --- | --- | --- | --- |
| CI 内部（`CI:165-183`） | `PassGen-Next-windows-<arm64\|x64>.exe`（无版本，`CI:170`） | 单条目 `SHA256SUMS`（`CI:174-176`） | `PassGen-Next-windows-<arch>`（`CI:181`） |
| 本地打包（`BP:125,265-267`） | `PassGen-Next-v<Version>-windows-<arch>.exe` | 边车 `<exe>.sha256` | —（本地 `dist\`） |
| 正式 Release（`REL:157-167,204-214`） | `PassGen-Next-v<TAG>-windows-<arm64\|x64>.exe` | 发布步统一生成 `SHA256SUMS.txt`（`REL:517-526`） | `windows-arm64`/`windows-x64`（`REL:172,219`，publish 于 `REL:482-492` 下载） |

- 集成结论：CI 产物名与正式名之间的差异**由 G 的工作流在发布工作流内
  重命名消解**——`REL` 的两条 Windows job 都独立重新构建
  （`REL:144-145`/`REL:191-192`）并各有 Stage-renamed 步（`Copy-Item` 时目标名
  直接拼 tag 版本，`REL:165`、`REL:212`），再以自身 artifact 名上传。
  它从不下载 CI 的 `build-release` artifact，CI `CI:165-166` 的注释
  「最终 Release 命名由 release.yml 统一，与此处无关」与实现一致。
- 集成点（将来改名须同步处）：`REL:165`/`REL:212` 的目标名、发布步
  `SHA256SUMS.txt` 的文件清单（`REL:522-525`）。CI 名改动不影响发版；
  本地 `BP` 默认名与正式名在 tag=0.2.0 时恰同格式，但 `REL` 不调用 `BP`，
  只复用 `VP`（`REL:154,201`），二者无代码耦合、仅命名约定耦合。
- 附带优点：CI 内层名按架构区分（旧版两腿内层同为 `PassGen-Next.exe`，
  合并下载会相撞），双 artifact 可安全同目录共存。

### 6) 动态库依赖面 — 本机 ARM64 已验仅系统面；x86_64 明示本地未验证

- 本机对 `dist\PassGen-Next-v0.2.0-windows-arm64.exe` 做独立 PE 解析
  （PATH 无 dumpbin，改用 Python 标准库 `struct` 读 OptionalHeader
  DataDirectory[1] 导入表；Machine=0xAA64、PE32+、5 节与 `VP` 输出一致；
  延迟加载目录 RVA=0，无延迟导入）。导入的 14 个 DLL 为：
  `bcryptprimitives.dll`、`api-ms-win-core-synch-l1-2-0.dll`、`kernel32.dll`、
  `user32.dll`、`comctl32.dll`、`gdi32.dll`、`ntdll.dll`、`VCRUNTIME140.dll`、
  `api-ms-win-crt-{math,string,runtime,stdio,locale,heap}-l1-1-0.dll`。
  无项目内/第三方 DLL 需随附；`VCRUNTIME140.dll`、`ucrtbase.dll`、
  `bcryptprimitives.dll` 均在本机 `C:\Windows\System32` 实存。
  一点口径提醒（信息级，非缺陷）：`VCRUNTIME140` + `api-ms-win-crt-*`
  是动态 CRT 面（Rust MSVC 默认 `/MD` 链接），在主流 Win10/11 上由系统
  提供，但「仅系统 DLL」的严格解读应为「仅系统/API-set/MSVC-UCRT 面、
  仓库无需捆绑任何 DLL」；若将来宣称极简 Windows 亦可跑，需另行评估
  静态 CRT——不在本轮改动范围。
- **本地未验证项（x86_64）**：本机 `target\x86_64-pc-windows-msvc\` 下只有
  `debug\` 的 check 指纹（`windows_x86_64_msvc` 等条目），**无 `release\`
  目录、递归搜索无任何 `.exe`**，`dist\` 中亦只有 arm64 exe。即本地对
  x64 只有类型检查级证据，未链接、未验 Machine、未验导入表、未跑 GUI。
  x64 的链接成功、PE Machine=0x8664（`CI:141-163`）、导入面同构（预期与
  ARM64 同集）与 GUI 行为，唯一可用证据源是 CI `build-release` 的 x64 腿
  （先构建链接、再 GUI 实跑、再 PE 校验）与 `REL` 的 windows-x64 job；
  且注意现行 CI/REL 的 PE 步只验 Machine、**不解析导入表**——x64 导入面
  即便在 CI 也只是「同源码同依赖的推断」，非断言。若需硬证据，
  集成点应加在 `CI:141-163` 与 `REL:196-202` 旁（导表后断言 DLL 白名单）。

---

## 7) 本机实跑结果摘要（不含密码）

- 环境：本机 Windows ARM64（`rustc host: aarch64-pc-windows-msvc`，
  Python 3.13.17 原生 ARM64）。
- 命令：`python scripts/windows_gui_test.py --exe target/aarch64-pc-windows-msvc/release/PassGen-Next.exe --skip-replacement-wait`
- 结果：**PASS，退出码 0**。全部步骤 ok：launch → find_window → controls
  解析（13 个 ID，日志文案 R5-08）→ initial_state（滑块 32、拷贝初始禁用、
  熵标签含 bit）→ generate（显示长度 12、全点阵、拷贝启用）→ 参数变更使
  密码失效（显示清空、拷贝禁用）→ 再次 generate → 选 15s 档 → Copy
  （关闭剪贴板后序号 delta=8、`CF_UNICODETEXT` 可用、状态报 15s）→
  timed_clear（约 14.8s 后格式消失，与 15s 定时吻合）→ 再次 generate+Copy
  → 外部写入哨兵后立即断言在位（格式+序号）→ WM_CLOSE 退出码 0。
  输出中密码仅以「长度 12 / 全点阵 True」出现，剪贴板内容从未回读。
- 覆盖边界：`--skip-replacement-wait` 仅断言哨兵写入即时态，
  **未覆盖**「应用定时器到期后不清除哨兵」的后半程（`GT:562-573`）；
  CI 以不带该旗运行（`CI:127`），完整路径由 CI 覆盖。脚本退出时按
  标志已空剪贴板（最佳努力），本机无残留测试数据。
- 附带实测（只读拒绝/校验路径，退出码见第 4 节末）：`verify-pe` 正常匹配
  ARM64 exe 退出 0；期望值非法、期望架构不符、`-Version` 含路径分隔符、
  `-Target` 非法三元组均退出 1。实跑前后 `git status` 无变化
  （GUI 测试不写仓库文件）。
