# 静态批判审查报告 K：隐私与剪贴板安全

- 审查范围：`crates/passgen-windows/src/app.rs`、`crates/passgen-windows/src/clipboard.rs`、`crates/passgen-core/src/lib.rs`、`SECURITY.md`、`README.md`（附带核查 `crates/passgen-windows/src/main.rs`、两 crate 的 `Cargo.toml`、`crates/passgen-core/tests/dynamic_tests.rs`、`.github/workflows/ci.yml`、`deny.toml`，仅用于隔离性/一致性判断）。全程只读，未改任何代码；本文件是唯一新建文件。
- 方法：逐行通读上述源码；全仓 grep 泄密面（检索词与命中摘要见 §3.1 与附录），命中后按 `crates/` 生产源码 / 测试代码 / `target/` 构建产物 / 文档四类归因。
- 严重度定义：**严重**＝可直接泄密或绕过声明的保密机制；**中**＝在现实可达条件下可使保密承诺在不知情下落空；**低**＝仅在罕见竞态/崩溃窗口下影响完整性或留下残留、或仅文档表述过强；**信息**＝可观察的实现细节、死代码或提示性改进，无直接危害。

## 总体结论（分级摘要）

**未发现严重级问题。** 三敏感格式 fail-closed、注册在清空前、序列号关锁后读取、`clear_if_owned` 持锁比对、`seq=0` 守卫、永不读回剪贴板内容、参数真实变更使密码失效、新生成强制隐藏、隐藏态固定圆点串、关闭/到期清理本程序剪贴板、15/30/60 默认 30 等核心承诺在代码中逐项成立；生产代码 grep 无日志/文件/网络/命令行/注册表命中；`SECURITY.md` 的明确不防御清单完整包含本地恶意进程、系统级内存读取、屏幕捕获三项。

| 编号 | 发现 | 严重度 | 位置 |
|---|---|---|---|
| F1 | `Close→GetClipboardSequenceNumber` 竞态窗口未在注释/文档披露；`SECURITY.md:50`「只有仍为本程序写入的内容时才清除」严格说过强（token 可能记为他人内容的序列号，届时误删他人剪贴板） | 低（实际风险低；诚实性缺口单独计） | `clipboard.rs:15-17,64,166,373-376,379-380`；`SECURITY.md:50`；`README.md:87` |
| F2 | 关闭路径清除失败被静默吞没（`let _ =`），且 token 先 `take` 使 `WM_DESTROY` 的二次清理无可重试对象；剪贴板被占用瞬间关闭时密码可能在退出后滞留且无提示 | 中（低端） | `app.rs:413-425,427-434,1007-1026` |
| F3 | 复制失败路径的补救 `EmptyClipboard` 为 best-effort、结果被丢弃，但模块注释称「已清除」为既成事实，失败弹窗断言「密码未写入剪贴板」在补救清空也失败时不成立 | 低 | `clipboard.rs:18-19,161-163,362-367`；`app.rs:519` |
| F4 | 标记写入顺序为「先文本、后三标记」：成功判定上无问题，但进程在两步之间崩溃时文本可能已进剪贴板而标记未写（无标记窗口） | 低 | `clipboard.rs:332-340` |
| F5 | 修改清除时长重排定时器时 `SetTimer` 结果被忽略，且状态文案按新总时长播报而非剩余时间（截止已过时 1ms 后即清却提示「将在60秒后清除」） | 低 | `app.rs:526-547`（`541-544`） |
| F6 | 显示路径的 UTF-16 瞬态副本（`wide()`）为普通 `Vec<u16>`、释放不擦除，与剪贴板路径的 `Zeroizing` 编码不一致；`STATIC` 控件内文本副本同理不可控 | 低 | `app.rs:151-153,187-194,381-388` |
| F7 | `clipboard_deadline` 只写不读（`WM_TIMER` 不校核截止时刻）；序列号读回 0 时不校验、失败状态文案误报「已被其他内容替换」 | 信息 | `app.rs:83,499,536,986-996`；`clipboard.rs:168-170,375` |
| F8 | 长度编辑框输入中间态（空/不可解析/越界）不失效密码——以 `Config` 为唯一事实源的行为，无泄密问题，但界面文本与配置可短暂不一致 | 信息（观察） | `app.rs:835-850` |

---

## 1. 剪贴板（`clipboard.rs`）

### 1.1 三敏感格式的数值与「全部设置后才算成功」——通过

- 格式名：`ExcludeClipboardContentFromMonitorProcessing`、`CanIncludeInClipboardHistory`、`CanUploadToCloudClipboard`（`clipboard.rs:49-51`），模块注释与值约定一致（`:12-14`）。
- 数据均为真实分配的 4 字节 `HGLOBAL`（非 `NULL`，避免延迟渲染语义）：`make_dword_global` 以 `size_of::<u32>()` 分配并 `write_unaligned` 写值（`:303-313`），分配标志 `GMEM_MOVEABLE | GMEM_ZEROINIT`（`:186`）。
- 值正确：循环 `[(exclude_id, 1u32), (history_id, 0u32), (cloud_id, 0u32)]`（`:337`）——监视器排除写 DWORD 1（「any data」惯例值），历史/云同步写 0（禁用）。
- 「全部设置后才算成功」：`set_text_and_markers_while_open` 先写文本（`:332-333`），随后三标记逐个以 `?` 传播（`:338-339`），任一失败整体返回 `Err`；`copy_text` 仅在整个作用域 `outcome` 为 `Ok` 时才读序列号并返回 `Ok(token)`（`:358-376`）。GUI 侧只在 `Ok(token)` 分支存 token、设定时器（`app.rs:494-510`）。不存在「文本写进去了就算成功」的路径。

### 1.2 注册在清空前做——通过

- `copy_text` 在打开剪贴板之前先调用 `register_sensitive_formats()`（`:355` 在 `:359` 开锁之前），三项以 `?` 串行注册（`:317-324`）；注册失败直接返回，用户原有剪贴板不被触碰。注释 `:315-316`、`354` 与代码一致。内部 NUL 检查（`:350-352`）比注册还早，同样不触碰剪贴板。
- 注册结果校验范围 `0xC000..=0xFFFF` 且非 0（`:120-122,270-271`），失败不写入 `OnceLock` 缓存、每次重试并报错（`:53-55,255-279`）。

### 1.3 任一失败 Empty 后报错、不静默降级——通过（附 F3）

- 失败路径：`empty_clipboard().and_then(...)` 出错后 `empty_clipboard_best_effort()`（`:360-367`），随后原样返回错误并经 RAII guard 关闭（`:128-134`）；模块注释 `:18-19` 与此设计一致。**但补救清空是 best-effort**（`:161-163`，结果 `let _ =` 丢弃）：若这次 `EmptyClipboard` 也失败（持锁期间正常应成功，仅极端情形），注释所称「清除已写入内容」不能保证，且 GUI 失败弹窗（`app.rs:519`「复制失败，剪贴板可能被占用，密码未写入剪贴板」）可能与残留状态不符 → **F3（低）**。建议：补救清空失败时改走一条固定高优先级文案（如「复制失败，请立即手动清空剪贴板」），并把模块注释改为「尽力清除」。
- 附带观察：文本在标记之前写入（`:332-333` 先于 `:337-340`）。同一持锁会话内外部观察者看不到半成品，正常路径无窗口；仅进程在窗口内崩溃时可能留下已写入文本而无标记。研究笔记曾建议「标记在前」（`docs/research-clipboard.md:29-30`）。建议把三标记移到文本之前，使任何中断点都 fail-closed → **F4（低）**。
- 错误信息无泄密：`ClipboardError::Display` 全为静态文案（`:87-102`），不格式化任何被复制文本；GUI 侧对 `Err(_)` 只显示固定文案（`app.rs:512-522`）。

### 1.4 序列号在 Close 之后读取；注释与代码是否一致；竞态窗口——代码通过，披露不过（F1）

- 代码：`_clipboard` guard 在内层作用域结束时由 `Drop` 关闭（`:358-370`，`CloseClipboard` 在 `:132`），`outcome?` 之后才在 `:375` 调用 `clipboard_sequence_number()`。模块注释（`:15-17`：持锁 620 → 关锁后稳定 623 的实测叙述）、函数注释（`:64`、`:166`）和行内注释（`:373-374`）三处与代码一致。
- **未披露的竞态**：`:15-17` 与 `:373-374` 只讲了关锁后读才稳定的好处，全模块无一字提及 `CloseClipboard` 与读序列号之间存在窗口且 token 可能误认他人写入（全文件检索「竞态/race/他人写入/误认/TOCTOU」仅命中上述四处「之后读取」叙述）。`clear_if_owned` 注释 `:379-380` 称比对相等即「期间无人改动」——在该窗口下不严格成立。
- 概率与后果（审查方评估）：窗口为 guard 析构 → `outcome?` → 一次系统调用，本地执行为微秒级；**自然碰撞概率可忽略**，除非剪贴板处于高频同步争用。故意抢窗口的本地恶意进程需要精确在窗口内写入——而本地恶意进程本就在威胁模型之外（`SECURITY.md:36`）。后果**不是泄密**：他人的写入已覆盖本程序文本，token 记成对方序列号后，到期/关闭时 `clear_if_owned` 因序列号相等而清空**他人的**剪贴板内容（可用性/数据丢失，用户侧状态还显示「剪贴板已清除」`app.rs:989`，具误导性）。序列号为 u32 单调计数，除该窗口外无其他误认通道（除非累计约 2³² 次变更后回绕，现实不可达）。
- 文档同步问题：`SECURITY.md:50`「只有仍为本程序写入的内容时才清除」与 `README.md:87` 同句，在严格意义上被该窗口打破。修复建议见 §6 F1（首选补披露；技术上可用「锁内 seq 与锁外 seq 双存 + `WM_CLIPBOARDUPDATE` 监听使 token 作废」等手段收窄，但复杂度与收益不匹配——诚实披露是相称的修复）。

### 1.5 `clear_if_owned` 持锁比对与 `seq=0` 守卫——通过

- `seq=0` 守卫在开锁之前：`if token.sequence() == 0 { return Ok(false) }`（`:383-385`，注释 `:382` 说明正常写入后序号必非 0）。注意纯函数 `should_clear(0,0)==true`（`:107-109`，单测 `:405` 亦断言）——守卫靠调用方维持，当前唯一调用方即 `clear_if_owned` 本身，成立；但这是个脆弱点，未来新调用方绕过守卫即把「未知」当「自有内容」（信息级，见 F7 附带）。
- 持锁原子性：`open_clipboard` 成功构造 guard（`:386`），在锁内读当前序列号（`:388`）、比对（`:389-391`）、匹配才在锁内 `empty_clipboard()`（`:393`）；不匹配时直接返回 `Ok(false)` 不动剪贴板，guard `Drop` 关锁。比对与清空之间其他进程无法插入修改（其 `OpenClipboard` 会失败）——**TOCTOU 在此闭合，通过**。

### 1.6 永不读回内容、不改全局设置——通过

- 导入清单只有 `CloseClipboard/EmptyClipboard/GetClipboardSequenceNumber/OpenClipboard/RegisterClipboardFormatW/SetClipboardData`（`:36-39`），全仓 `crates/` 内 `GetClipboardData` 仅命中注释一处（`clipboard.rs:4`「不调用 `GetClipboardData` 读文本」），无 `IsClipboardFormatAvailable`、无视图链（`SetClipboardViewer`/`ChangeClipboardChain` 检索 0 命中）。从不读回文本——代价即 §1.4 的 token 竞态，已在该节权衡。
- 无任何全局剪贴板设置修改（无注册表写、无历史/云开关）；`RegisterClipboardFormatW` 只是分配格式 ID，属机制本身而非设置篡改。
- 所有权纪律无泄密面：`GlobalAlloc`→`OwnedGlobal` 独占→`SetClipboardData` 成功即移交且永不再碰、失败即 `GlobalFree` 一次（`:237-253`），本地编码副本 `Zeroizing<Vec<u16>>`（`:113-117,283-299`）。`copy_text` 不做无限重试（`:346` 注释与代码一致，靠 GUI 提示用户）。

---

## 2. 密码生命周期（`app.rs`，兼 `passgen-core`）

### 2.1 参数变更是否使密码失效并清显示、禁复制——通过（含一处语义澄清）

失效动作统一在 `invalidate_password`（`app.rs:394-402`）：`password = None`（`Zeroizing` drop 擦除）、`show_password=false` 并取消「显示密码」勾选、`refresh_password_display`（`None` 分支写空串 `:387` 且 `:389` 禁复制）、按新参数重算熵并提示「参数已变更，请重新生成」。

| 变更来源 | 实际行为 | 失效？ | 证据 |
|---|---|---|---|
| 字符类型六勾选（大写/小写/数字/符号/排除易混/保证每类至少一个） | 读全部六项与 `Config` 比对，任一真实变化才更新并失效（同值不失效） | 是 | `app.rs:809-834` |
| 滑块 `WM_HSCROLL` | `TB_THUMBTRACK/THUMBPOSITION/ENDTRACK/步进/首尾` 码且位置在 4–128 且≠`Config.length` 才更新+同步数值框（程序化同步由 `updating` 守卫，`:798,975`）并失效 | 是 | `app.rs:958-985` |
| 数值框 `EN_CHANGE` | 解析为合法范围整数且≠当前长度才更新滑块并失效；空/不可解析/越界保持旧 `Config`、失焦时纠正文本（见 F8） | 合法新值时是 | `app.rs:835-850` |
| 「显示密码」勾选 | 仅切换 `show_password` 并刷新显示，**不是**生成参数，不失效（正确区分） | 否（正确） | `app.rs:805-808` |
| **清除时间下拉（15/30/60）** | 只写 `clipboard_timeout_secs`（不属于 `Config` 的七字段），并在有待清除副本时按「复制时刻+新时长」重排定时器；**不调用 `invalidate_password`、不动密码/显示/复制使能** | **否（正确）** | `app.rs:526-547,851-853`；`Config` 字段 `lib.rs:22-30` |

下拉改清除时间不使密码失效与任务预期一致：它是剪贴板行为参数而非生成参数，`SECURITY.md:52`「改变长度或字符选项后…失效」的表述与实现精确对应，`README.md:13` 亦然，无含糊。

需明确的语义边界：显示失效**不**回头清除已复制到剪贴板的那一份——失效后剪贴板里的旧密码仍可粘贴，直到原定时器到期或关窗时按序列号确认清除。这是一次性交接的固有语义（用户已亲自点了复制），非泄密通道，但 `SECURITY.md:52` 读者可能误以为失效即回收剪贴板副本。建议在 §6 给出文档补一句。

### 2.2 新生成强制隐藏；生成失败不留旧密码——通过

- `on_generate` 成功分支：`state.password = Some(password)` 后强制 `show_password=false` + 取消勾选 + 刷新（隐藏态圆点）+ 启用复制（`app.rs:463-470`）。无论此前是否处于显示态，新密码必隐藏。
- 失败分支不保留旧密码（防误认本次结果）：清空、`show=false`、刷新、固定友好文案弹窗（`app.rs:472-483`）。长度越界预检（`:453-460`）同样不触碰旧密码状态（提前返回）——注意该预检与下方 F8 一样以 `Config` 为准，属一致行为。

### 2.3 隐藏态 STATIC 恒为圆点串、不泄长度——通过

- 显示控件是不可编辑 `WC_STATIC`（`app.rs:705-711`），无 `ES_PASSWORD`/`ES_READONLY` EDIT 可供选取复制。`refresh_password_display`（`:381-390`）：显示态才写真密码（`:384`，仅用户主动勾选时读该路径）；隐藏态有密码写常量 `HIDDEN_DOTS`（`:386`，定义 `:72`，经脚本实测为 **12 个** `•`，与密码长度 4–128 无关）；无密码写空串（`:387`）。长度信息只在「无密码」与「有密码」之间泄漏存在性，不泄长度。
- 禁止读密码控件的纪律在代码上成立：通用读取 helper `get_text_zeroizing` 的注释明言「仅用于长度数值框，禁止用于密码显示控件」（`:196`），全文件检索其唯一调用点为长度框（`:836`）；`WM_GETTEXT` 仅出现在该 helper 内部（`:203-209`）。需要指出的固有限制（信息）：`STATIC` 文本在显示态可被同桌面任意进程以 `WM_GETTEXT` 或 UI Automation 读到——属 `SECURITY.md:36,40` 已声明的本地进程/肩窥边界，默认隐藏态只有圆点，无须额外加固。
- **F6（低）**：显示态经 `set_text → wide()`（`app.rs:151-153,187-194`）产生普通 `Vec<u16>` 瞬态副本，释放不擦除；核心密码本体（`Option<Zeroizing<String>>`，`:77`）与控件内由系统管理的文本副本也不在 `Zeroizing` 覆盖内。建议 `set_text` 敏感调用改用零化编码（剪贴板模块已有 `to_wide_zeroized` 先例可复用）；残留量级与 `SECURITY.md:47`「不能保证进程外、无转储/页面文件残留」声明同类，故仅列低。切换隐藏/失效时显示区被覆写为空或圆点（`:386-387,433`），屏幕面无残留。

### 2.4 关闭窗口/定时到期清显示与本程序剪贴板——通过（失败静默见 F2）

- 关闭：`cleanup_on_close`（`:429-434`）先 `clear_owned_clipboard`（内含停定时器与按序清除，详见 §4），再 `password=None`、`show_password=false`、显示置空。`WM_CLOSE` 调用后走默认过程销毁并同步进入 `WM_DESTROY` 再调一次（`:1007-1026`），幂等（token 已 taken、密码已 None）。绕过 `WM_CLOSE` 的关窗路径（Esc→`IDCANCEL`、键处理、`run` 循环兜底，`:793-796,997-1001,1156-1159`）最终都经 `WM_DESTROY`，清理不遗漏。`run()` 末尾唯一释放 `Box<AppState>`（`:1166-1169`）时若仍有密码由 `Zeroizing` 擦除。
- 到期：`WM_TIMER`（`:986-996`）→ `clear_owned_clipboard`，四种 `ClearOutcome` 均有诚实状态文案（已清除/已被替换未清除/失败请手动清除/无 token 静默）。
- 范围澄清：关闭/到期只清「经序列号确认仍属本程序」的那份剪贴板；若用户期间已复制别的内容，`NotOwned` 不动（正确，防误删）。强杀进程/崩溃则无清理机会——属系统边界，`SECURITY.md` 已有对应免责（`:41`），实现无责。

---

## 3. 泄密面全仓 grep

### 3.1 实际检索词与命中摘要

首轮对仓库根检索、再在 `crates/` 范围复核（排除 `target/` 构建产物与 `docs/research-*.md` 调研引文的干扰）：

| 检索词（正则） | 范围 | 命中摘要 | 判定 |
|---|---|---|---|
| `println!\|eprintln!\|dbg!\|print!\|eprint!\|log::\|tracing::\|env_logger` | `crates/` | **0** | 生产代码无任何输出通道；`main.rs:1` 为 `#![windows_subsystem = "windows"]` 无控制台 |
| `OpenOptions\|std::fs\|File::\|CreateFile\|fs::\|write_all\|read_to_string` | `crates/` | **0** | 不写文件、不读文件 |
| `WinHttp\|WinInet\|InternetOpen\|TcpStream\|UdpSocket\|TcpListener\|reqwest\|hyper\|socket`（不区分大小写） | `crates/` | **0**；全仓仅 `target/debug/.fingerprint/*/lib-windows_sys.json` 两份构建指纹中的 feature 名字符串 | 非源码命中，无网络 API；`passgen-windows/Cargo.toml:15-29` 的 windows-sys feature 亦无 Networking/Storage 类 |
| `env::args\|args_os\|clap\|structopt` 及 `std::env/GetCommandLine` | `crates/` | **0**；`main.rs:6-8` 为无参 `fn main()` | 命令行无法传入/带出密码 |
| `RegSetValue\|RegCreateKey\|RegOpenKey\|HKEY_CURRENT\|HKEY_LOCAL` | `crates/` | **0**；全仓 `registry` 命中均为 `Cargo.lock` 的 crates.io 源地址、`deny.toml` 的未知注册表禁令（`deny.toml:43-45`）与调研文档的 cargo 缓存路径 | 无注册表持久化，与「registry」一词同形异义 |
| `GetClipboardData` | `crates/` | **1**：仅 `clipboard.rs:4` 注释「不调用 `GetClipboardData` 读文本」 | 从不读回（§1.6） |
| `derive(.*Debug` / `#[derive` | `crates/` | 7 处，逐个见 §3.2 | 无密码字段 |
| `unwrap()\|expect(\|panic!\|todo!\|unreachable!` | `passgen-windows/src` | **0**（唯一相关命中为非密钥的 `debug_assert!(!raw.is_null())`，`clipboard.rs:239`） | 崩溃面无密码格式化风险 |
| `thread::spawn\|std::thread\|async\|tokio` | `crates/` | **0** | 单线程消息循环，定时器/复制操作无跨线程交错（支撑 §4 的原子性判断） |
| `Command\|CreateProcess\|ShellExecute` | `crates/` | **0**（`Process` 仅命中 `SetProcessDpiAwarenessContext`，`app.rs:31,1038`） | 不拉起子进程 |
| `password` 与 `format!` 组合 | `app.rs` | `format!` 命中仅熵值、长度数字、超时秒数（`app.rs:345,365,448,456,509,544,754`） | 状态栏/弹窗永不格式化密码 |
| `Aa0!` | 全仓 | **4**：`lib.rs:676,685`（`#[cfg(test)]` 内）、`dynamic_tests.rs:733,740`（集成测试） | 仅测试，见 §3.3 |

附：`scripts/*.ps1` 为构建打包脚本，检索命中只有 exe 路径字符串，不处理密码、不在运行路径。

### 3.2 Debug 结构的逐个盘点——无密码可泄

- `Config`（`lib.rs:21-30`）：`Debug` 字段只有长度与六个布尔，无密钥。
- `PassgenError`（`lib.rs:53-60`）：仅 `LengthOutOfRange { length: usize }` 带数字 payload；`RandomSourceFailed` 刻意无 payload，`getrandom` 错误细节在转换点丢弃（`lib.rs:48-52,97`），且文档明言 `Debug`/`Display` 均不携带密码或随机字节——与实现一致。
- `SystemRandom`（`lib.rs:91`）、`Strength`（`lib.rs:366`）：单元结构/枚举。
- `ClipboardToken`（`clipboard.rs:58-61`）：`#[derive(Debug)]` 但唯一字段是 `sequence: u32`，且字段私有、只经 accessor 暴露（`:63-68`）。
- `ClipboardError`（`clipboard.rs:73`）：单元变体，`Display` 为静态文案（`:87-102`），单测以哨兵串验证不含被复制文本（`:421-440`）。
- `ClearOutcome`（`app.rs:143`）：连 `Debug` 都未派生。
- `AppState`（`app.rs:75`）：**无任何 derive**——真密码字段 `Option<Zeroizing<String>>`（`:77`）不存在被整体 `Debug` 打印的通道。需注明残余面（信息）：`Zeroizing<String>` 自身格式化会输出明文，但当前生产代码无此调用点（§3.1 `format!` 盘点）。核心生成路径 `generate() → Zeroizing<String>`（`lib.rs:215-217,291-292`）同样无生产格式化点；GUI 只把密码交给显示控件与剪贴板写入（`app.rs:384,492`）。

### 3.3 测试替身与字面量仅存在于测试——通过

- `lib.rs` 内的 `QueueRng/ConstRng/FlakyRng`（`:411-487`）全部位于 `#[cfg(test)] mod tests`（起始 `:403`）内；`dynamic_tests.rs` 开头即声明确定性替身为 test-only、永不进入生产路径（`:1-10`，`ScriptedRng:24-71`、`CyclingRng:73-112`）。生产二进制入口 `main.rs:3-4` 只 `mod app; mod clipboard;`，集成测试位于 `tests/` 目录、不链接进 exe。
- `"Aa0!"` 字面量四处均在测试中由脚本化字节经映射产生（`lib.rs:671-676` 注释说明 `0,26,52,62 → A,a,0,!`，`:683-685` 重试用例；`dynamic_tests.rs:732-740`），同类测试字面量（`"9090"`、`"AAAA"`、`"77779099"`）亦然——是可预测的合成期望值，不是泄漏，生产路径不可达。
- `generate_with_source` 为公开 API（`lib.rs:232`），理论上外部调用者可注入弱随机源；但应用层只调用硬编码 `SystemRandom` 的 `generate()`（`app.rs:462` → `lib.rs:216`），本应用内无注入口。此为库 API 设计取舍而非应用泄密面（信息）。
- 测试代码确有 `{pw:?}` 格式化的断言信息（`dynamic_tests.rs:235,442,519,539,604,613,634`）：只在测试进程的失败输出中出现与测试对象（确定性替身或测试内 `SystemRandom` 生成值）绑定的字符串，不进入生产二进制的运行输出。按任务要求单独说明至此。
- 核心的清零纪律无泄密缺口：随机缓冲与候选均为 `Zeroizing`（`lib.rs:246,248`），随机源失败时部分候选随 drop 擦除（`:249` 的 `?`），被拒候选显式清零后再重试（`:274-279`），终值以 `mem::take` 零拷贝转 `String`（`:288-292`，非法 UTF-8 分支亦先擦除原始字节 `:296-298`）。

---

## 4. 定时器（`app.rs`）

### 4.1 默认值 15/30/60、默认 30——三处一致，通过

常量 `COMBO_TIMEOUTS_SECS = [15, 30, 60]`（`:73`）、`AppState::new` 初值 `30`（`:119`）、控件建项后 `CB_SETCURSEL, 1`（`:776` 选「30秒」）三处一致。

### 4.2 到期处理与连续复制更新 deadline——通过

- 复制成功：记 `copied_at = Instant::now()`（复制完成时刻，`:496-498`）、`deadline = now + timeout`（`:499`），**先 `KillTimer` 旧定时器（`:500`）再 `SetTimer`（`:503`）**，保证单一定时器以新截止全额计时；连点复制时旧 token 被新 token 覆盖、旧截止作废，新内容已替换旧剪贴板，无孤儿副本。`SetTimer` 返回 0 时保留 token 并诚实提示「自动清除设置失败，请手动清除」（`:504-510`）——关窗仍会尽力清除（`:505-506` 注释与 `:497` 先存 token 的顺序一致）。
- 到期：`WM_TIMER` 只认 `TIMER_ID`（`:986-987`），调 `clear_owned_clipboard` 并按结果四态播报（`:988-993`）。

### 4.3 修改清除时长时重排——逻辑通过，播报与失败处理有瑕疵（F5）

- 语义：已有待清除副本时按「`copied_at` + 新时长」重算截止（`:534-536`），剩余时间夹取下限 1ms（`:537-540`），先杀后设（`:541-543`）；无副本时只改下次复制用的时长（`:531`）。
- **F5（低）**：`SetTimer` 返回值被 `let _ =` 忽略（`:543`），失败时状态仍播报「将在{secs}秒后清除剪贴板」（`:544`）；且文案用新总时长而非剩余时长——缩短时限（如已过 20 秒改为 15 秒）实际约 1ms 后即清，文案却说「15 秒后」。与 `on_copy` 对 `SetTimer` 失败的诚实处理（`:504-510`）形成不一致。建议复用同一检查：剩余≈0 时直接走到期文案或立即清除，设定时器失败时改播报手动清除提示。

### 4.4 关闭程序 KillTimer 顺序——通过

`clear_owned_clipboard` 的第一条语句即 `kill_clipboard_timer(hwnd)`（`:413-414`，实现 `:404-411`），无论有无 token 都先停定时器再动剪贴板；`cleanup_on_close` 经此函数再清密码与显示（`:430-433`）。`WM_CLOSE` 先清理、后由默认过程销毁触发 `WM_DESTROY` 再幂等清理（`:1007-1026`）。顺序正确：先停钟、后操作剪贴板、最后抹显示。

缺口在**失败的持久性**而非顺序（F2，中低端）：`clear_owned_clipboard` 先 `token.take()`（`:415`）再尝试清除，失败即 token 与 `copied_at/deadline` 一并丢弃（`:418-419`）、定时器已停，无任何重试点；定时到期路径尚有「清除失败请手动清除」提示（`:991`），但关窗路径 `let _ = clear_owned_clipboard(...)`（`:430`）把结果完全丢弃，用户无从知晓退出后密码还留在剪贴板（此时只能靠三标记挡历史/云，粘贴面仍在）。更关键的是 `WM_CLOSE` 已 take token 后，`WM_DESTROY` 的二次 `cleanup_on_close`（`:1013`）无对象可重试——幂等设计意外抵消了本可存在的第二次机会。修复见 §6 F2。

### 4.5 `clipboard_deadline` 只写不读（F7，信息）

该字段在复制（`:499`）、改时长（`:536`）、清理（`:419`）三处写入，全文件无读取点；`WM_TIMER` 处理不校核当前时间是否已过截止，也不防「定时器提前/重复触发」。在单线程消息循环中风险极小（定时器只会迟到不会被他人提前），但字段属死状态，建议删除或让到期处理以它复核（迟到触发仍清、早到触发重排）。

---

## 5. `SECURITY.md` 与实现一致性（含 `README.md` 交叉）

### 5.1 声明逐项核对

| 文档声明 | 出处 | 实现证据 | 判定 |
|---|---|---|---|
| 定时自动清除 15/30/60 可选 + 序列号确认未替换才清除 | `SECURITY.md:27` | `app.rs:73,119,776`；`clipboard.rs:383-393` | 成立（序列号措辞受 F1 限定） |
| 默认隐藏、不常驻明文 | `SECURITY.md:28` | `app.rs:465-467,386` | 成立 |
| 敏感标记声明历史/云同步，最终以系统为准 | `SECURITY.md:29` | `clipboard.rs:337-340`（三格式）；`README.md:87` 对第三方工具的补充更完整 | 成立 |
| `Zeroizing` 尽力清零；参数变更即作废 | `SECURITY.md:30` | `app.rs:394-402,431,475`；`lib.rs:246,248,276-292` | 成立（F6 瞬态副本为同类残留，见下） |
| CSPRNG、无弱回退 | `SECURITY.md:45` | `lib.rs:94-99`（错误丢弃且经 `?` 中止）、`249` | 成立 |
| 拒绝采样去偏 | `SECURITY.md:46` | `lib.rs:242,255-258` | 成立 |
| 使用后清零、不能保证转储/页面文件无残留 | `SECURITY.md:47` | 与 F6 残留量级一致，措辞「尽力」恰当 | 成立 |
| 不落盘、无持久化 | `SECURITY.md:48` | §3.1 文件/注册表检索 0 命中 | 成立 |
| 不联网、无遥测、无日志 | `SECURITY.md:49` | §3.1 网络/输出检索 0 命中 | 成立 |
| 序列号防误清他人内容「只有仍为本程序写入的内容时才清除」 | `SECURITY.md:50` | `clipboard.rs:388-393` 持锁比对+清空成立，但 Close→读序窗口（F1）使「只有」过强 | **部分过强（低）** |
| 敏感标记 + 定时清除两层，最终以系统为准 | `SECURITY.md:51` | `clipboard.rs:337-340` + `app.rs:497-510` | 成立 |
| 默认隐藏 + 参数变更（长度/字符选项）即失效 | `SECURITY.md:52`、`README.md:13` | `app.rs:809-834,835-846,958-985`；下拉属清除参数不失效，与「长度或字符选项」措辞精确匹配（§2.1） | 成立 |
| 依赖限于 `getrandom/zeroize/windows-sys`，CI 跑 `cargo audit` 与 `cargo deny check` | `SECURITY.md:53` | `passgen-core/Cargo.toml:8-10`、`passgen-windows/Cargo.toml:12-29`；`ci.yml:63-81` 两步均会在失败时使 job 失败（无容错）；`deny.toml:42-46` 源禁令 | 成立 |
| 报告渠道、脱敏要求 | `SECURITY.md:12-19` | —（流程声明，无实现对应项） | 不适用代码核查 |
| 无网络/无遥测/无日志/不落盘（隐私声明） | `README.md:91-95` | §3.1 全部 0 命中 | 成立 |
| 关闭/定时后内存残留不在可控范围 | `README.md:88` | 与 `SECURITY.md:47,41` 呼应 | 成立 |

### 5.2 明确不防御清单——三项关键项齐备

`SECURITY.md:36` 明确列「恶意本地进程、调试器、**系统级内存读取**」；`:37` 列「**屏幕捕获**、录屏、远程桌面围观」；另有键盘记录（`:38`）、已被入侵的系统（`:39`）、主动显示后肩窥（`:40`）、操作系统本身含页面文件（`:41`）。任务点名的三项（本地恶意进程 / 系统级内存读取 / 屏幕捕获）**全部在列，通过**。仅建议两处补全（信息）：① 标记被系统/第三方工具无视、内容一旦同步上云后本地清除不可撤销——现仅有「最终以系统设置为准」（`:29,51`）与 `README.md:87` 的第三方工具提及，宜明说「已同步的副本本地清除无法回收」；② F1 的 token 竞态与 F2 的关闭失败静默，均无文档落点（见 §6）。

### 5.3 文档间不一致（低）

- `SECURITY.md` 未给出清除时长默认值（实现为 30 秒，`app.rs:119`），仅列可选值（`:27`）——不构成矛盾，建议补默认 30 以便用户核对。
- `SECURITY.md:52` 未说明失效**不回收**已复制的剪贴板副本（§2.1），读者可能高估该声明范围；建议补一句边界。
- `README.md:87` 对序列号的表述与 F1 同样过强，且全局文档未披露 §1.4 窗口。

---

## 6. 修复建议（按优先级；仅建议，未改代码）

1. **F2（中低端，优先）**：`clear_owned_clipboard` 在失败时保留/回填 token（仅成功清除才消费），使 `WM_DESTROY` 的二次清理真正可重试；打开剪贴板失败时做有限次带间隔重试（例如 5 次 × 50ms，期间照常泵送消息）；`WM_CLOSE` 路径若最终失败，在销毁前用消息框提示「关闭时未能清除剪贴板，请立即手动清除」，提示后再走默认销毁。`app.rs:413-425,429-434`。
2. **F1（低，诚实性）**：在 `clipboard.rs` 模块注释与 `ClipboardToken` 文档（`:15-17` 段落、`:57-68`）补明：关锁后读序列号存在微秒级窗口，窗口内被他人写入时 token 将记为他方序列号，后果是到期可能误删他方内容、无泄密面；同步弱化 `SECURITY.md:50` 与 `README.md:87` 的「只有……才清除」为「以序列号比对确认；不保证针对抢在关锁瞬间写入的极端情形」。技术收窄（可选）：登记时同时保存锁内序列号，在清除比对中要求「当前序列号 == 关锁后序列号」且中间无外部变更事件（`WM_CLIPBOARDUPDATE` 监听可使 token 作废），收益有限、复杂度上升，不建议在本版引入。
3. **F3（低）**：复制失败的补救清空失败时上报独立固定文案并提示手动清除；模块注释 `:18-19` 改为「尽力清除」；或对补救 `EmptyClipboard` 做一次重试后再放弃。`clipboard.rs:161-163,362-367`、`app.rs:519`。
4. **F4（低）**：三标记改在文本之前写入（同一锁会话内），使崩溃/中断点全部 fail-closed。`clipboard.rs:332-340`。
5. **F5（低）**：`on_timeout_changed` 检查 `SetTimer` 结果并按剩余时间（而非新总时长）播报；已过截止时直接执行到期清除路径。`app.rs:537-544`。
6. **F6（低）**：`set_text` 的敏感路径改用 `Zeroizing<Vec<u16>>` 编码（可复用剪贴板模块的编码函数）；`refresh_password_display` 显示态调用走零化版本。`app.rs:151-153,187-194,384`。
7. **F7/F8（信息）**：删除 `clipboard_deadline` 死字段或在 `WM_TIMER` 中以它复核；`copy_text` 读回序列号为 0 时返回可区分状态（如视为失败并提示手动清除）而非让其在到期时走 `NotOwned` 误报文案；长度编辑框中间态建议在状态栏对用户提示「长度无效，已保持原设置」以减少困惑面。`app.rs:83,499,536`、`clipboard.rs:168-170,375-376`、`app.rs:835-850`。

---

## 附录：审查覆盖清单

- 通读：`app.rs`（1170 行）、`clipboard.rs`（484 行）、`passgen-core/src/lib.rs`（948 行）、`SECURITY.md`（61 行）、`README.md`（103 行）、`main.rs`、两 crate `Cargo.toml`、`dynamic_tests.rs`（1035 行，测试隔离核查）、`ci.yml`、`deny.toml`。
- 定向 grep（`crates/` 作用域，词表见 §3.1）：日志输出、文件 I/O、网络 API、命令行参数、注册表、剪贴板读取 API、`Debug` 派生、`{pw:?}`/`format!` 密码格式化、线程/子进程、`Aa0!` 字面量、定时器（`SetTimer/KillTimer/WM_TIMER`）、生命周期（`invalidate_password/refresh_password_display/cleanup_on_close/clear_owned_clipboard`）、参数赋值点（`state.config.*`）与 `Zeroizing/password` 全量命中分类。
- 脚本实测：隐藏圆点串计数 = 12（`app.rs:72`）。
- 未执行：构建、运行期动态测试与真机剪贴板交互（本任务为静态审查；行号均以当前工作区文件为准）。
