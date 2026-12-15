# 静态批判审查：内存与 FFI 安全（子智能体 J）

- 审查对象：`crates/passgen-windows/src/app.rs`、`crates/passgen-windows/src/clipboard.rs`
- 方式：只读逐行静态审查；未改任何 Rust 代码。唯一新建文件为本报告。
- 复核命令：`cargo check` 通过（Finished，无警告）；默认 `cargo clippy` 无警告。另以 `-W unsafe-code` 复核，仅报告 unsafe 块使用点（59 条），非健全性发现。
- 交叉确认：workspace `Cargo.toml:15` 为 `panic = "abort"`（release）。`passgen-core` 仅核对接口签名（`crates/passgen-core/src/lib.rs:215` `generate(...) -> Result<Zeroizing<String>, ...>`），未做 core 全量审计。
- 实际查看范围：`app.rs` 全文 1–1170 行（1170 行）；`clipboard.rs` 全文 1–484 行（含 397–484 的 `#[cfg(test)]`）；另查看 `crates/passgen-windows/src/main.rs:1-8`、`Cargo.toml`/`crates/passgen-windows/Cargo.toml` 依赖与 profile。

## 结论摘要

| 级别 | 项数 | 说明 |
|---|---|---|
| 阻塞 | 0 | 未发现可达的双重释放、悬垂指针解引用、GlobalLock 不配对、SetClipboardData 所有权误判等必崩/必 UB 路径。 |
| 重要 | 2 | (F1) `wnd_proc` 中 `&mut AppState` 跨同步 FFI 调用持有、与重入的 `wnd_proc` 别名，注释前提与代码不一致；(F2) 显示真密码时 `wide()` 明文 `Vec<u16>` 未擦除，与模块“只存 Zeroizing”声明不符。 |
| 次要 | 多项 | 安全包装未用 `unsafe fn` 封装前提、控件创建只检 3/18、SetWindowLongPtr 返回值未检、个别 SetTimer/token 失败处理、get_text 缓冲等（逐项见下）。 |
| 通过 | 多项 | Box/GWLP_USERDATA 所有权主线、字体删除时机、定时器主配对、密码 drop 主路径、clipboard OwnedGlobal/Guard 所有权、32/64/ARM64 转换等成立。 |

---

## 1. unsafe 块安全前提与实际代码一致性

### F1【重要】`*mut AppState` → `&mut` 跨同步调用持有，与重入 `wnd_proc` 别名；注释不实
- 证据：`crates/passgen-windows/src/app.rs:882-889` 取回指针后 `let state = unsafe { &mut *state_ptr };`，注释 `app.rs:887-888` 称“借用在同步调用返回后释放、嵌套通知由 updating 守卫拦截”。实际 `state` 借用贯穿整个 `match` 分支（含同步 `SendMessageW`/`MessageBoxW`/`DestroyWindow`/`SetWindowPos`），并未在调用前释放。
- 可达重入例：`WM_KEYDOWN` 中 `DestroyWindow`（`app.rs:1000`）同步进入内层 `WM_DESTROY`，再次在 `app.rs:889` 构造第二个 `&mut *state_ptr`；`WM_CLOSE` 走 `DefWindowProcW`（`app.rs:1010`）亦同步进入 `WM_DESTROY`；`WM_DPICHANGED` 的 `SetWindowPos`（`app.rs:948-950`）可同步触发 `WM_SIZE`；`on_generate/on_copy` 的模态 `MessageBoxW`（`app.rs:458`、`app.rs:482`、`app.rs:516-521`，经 `WM_COMMAND` `app.rs:955` 调用）在其模态循环中仍可分发 `WM_TIMER`（`app.rs:986`），重入变更同一状态；对 EDIT 的 `SetWindowTextW` 还会同步回送 `EN_CHANGE`（如 `app.rs:446-449`、`app.rs:980`）。`updating` 守卫（`app.rs:798-800`）只在已构造第二个 `&mut` 之后做逻辑拦截，不能消除别名本身。
- 指针来源/独占/存活本身无误：指针来自 `run()` 的 `Box<AppState>`（`app.rs:1077`、`app.rs:1083`、`app.rs:1111`），窗口存活期不释放（见下条），故这是严格 Rust 别名模型下的 UB 隐患、注释与代码不一致，而非悬垂指针。实际单线程、字段访问基本不交错、FFI 为不透明调用，暂未见可利用的误编译路径，故定重要而非阻塞。
- 最小修复：`wnd_proc` 全程用裸 `*mut AppState` 按字段读写（不构造横跨调用的 `&mut`），或把状态包在 `UnsafeCell` 并在注释中写明单线程重入纪律；同时修正 `app.rs:887-888` 注释。至少应在同步调用前结束借用周期（分段借用）。

### F2【重要】显示真密码的宽字符副本未 Zeroizing（详见 §3）
- 证据：`wide()` 返回普通 `Vec<u16>`（`app.rs:151-153`），`set_text` 以之调 `SetWindowTextW`（`app.rs:191-193`），显示分支调用点 `app.rs:384`。与模块头声明（`app.rs:3-6`“真密码只存于 `Option<Zeroizing<String>>`”）不一致。最小修复见 §3。

### F3【次要】私有安全包装把 unsafe 前提写在注释、未以类型/`unsafe fn` 强制
- `send_message`（`app.rs:178-185`）为安全函数，注释称指针参数“仅用于专用 helper”，但其签名接受任意 `msg/wparam/lparam`，误传悬垂指针即 UB；`create_control`（`app.rs:212-235`）同理接受任意 `PCWSTR` 类名指针。当前全部调用点经逐一核对均正确（如 `WM_GETTEXT` 缓冲 `app.rs:203-208`、`CB_ADDSTRING` 缓冲 `app.rs:766-774`、各类 `WM_SETFONT`/整型参数），且函数私有、不对外暴露，故次要。
- 最小修复：将两者改 `unsafe fn` 并在调用点写 SAFETY，或按消息拆成类型化小 helper（字符串发送、结构体发送、纯整型发送）。

### F4【通过，核心所有权】`GWLP_USERDATA` 存入/清零、Box 唯一所有者、`hwnd==0` 不 deref
- 存入：`WM_NCCREATE` 读取 `CREATESTRUCT.lpCreateParams`（`app.rs:866-870`），空指针返回 0 放弃创建（`app.rs:871-873`），非空经 `SetWindowLongPtrW` 存入（`app.rs:876`）。符合 Win32 约定；`lparam` 非空由系统保证（防御性判空见次要项）。
- 取用防空：其余消息在 `app.rs:882-886` 取回指针，空则走 `DefWindowProcW`，不会 deref 空状态；`WM_DESTROY` 前为空指针的极早期消息亦然。
- 唯一所有者、只释放一次：全文件无 `Box::from_raw`/`into_raw`（grep 确认，仅 `app.rs:1077` 一处 `Box::new`）；`run()` 持有 `state_box` 直至消息循环结束后 `drop(state_box)`（`app.rs:1168`）。`WM_DESTROY` 只清指针不释放（`app.rs:1020-1022`），避免 `WM_CLOSE→DefWindowProc→WM_DESTROY` 嵌套重复释放。
- 创建失败路径：`CreateWindowExW` 返回空句柄时 `run()` 直接返回 1（`app.rs:1114-1116`），`state_box` 随作用域唯一 drop；若 `WM_CREATE` 返回 -1（`app.rs:900-905`），系统同步销毁窗口并送 `WM_DESTROY` 清指针后 `CreateWindowExW` 才返回空，同样只 drop 一次，此时字体尚未由 `WM_CREATE` 之外路径泄漏（见第 2 节）。
- 【次要】鲁棒性：`SetWindowLongPtrW` 返回值未检（`app.rs:876`）。若该调用真失败，创建仍继续但 USERDATA 为 0，全部消息走默认过程且 `WM_DESTROY` 的空指针分支（`app.rs:883-885`）不再 `PostQuitMessage`，消息循环可能挂起为空窗口。该失败在签名正确时实际不可达。最小修复：对 `msg == WM_DESTROY && state_ptr.is_null()` 特判 `PostQuitMessage`，或核验存入成功。此外 `WM_NCCREATE` 对 `lparam`（`app.rs:869`）、`WM_GETMINMAXINFO` 对 `lparam`（`app.rs:917`）未判空即解引用——系统按文档必传有效指针，属防御性次要，建议加判空返回 0/默认处理。

### F5【通过】其余 unsafe 前提与代码一致
- `MulDiv`：`app.rs:155-163` 调用方仅传小数值与常量非零分母（`scale` 的 96、`create_font` 的 72），且包装内有除零保护，注释属实。
- `set_text`/`show_message_box`/`create_font`：缓冲以 NUL 结尾、本次调用内存活（`app.rs:191-193`、`app.rs:330-334`、`app.rs:272-295`），注释属实。
- `enable_control`/`place`：先判空（`app.rs:246-252`、`app.rs:254-269`），属实。
- `get_text_zeroizing` 的 `WM_GETTEXT`：容量 `len+1`、写入不超过容量、复制数返回后夹取（`app.rs:203-209`），前提属实且有夹取兜底。
- `WM_GETMINMAXINFO` 仅写 `ptMinTrackSize`（`app.rs:914-922`）；`WM_DPICHANGED` 建议 RECT 已判 `lparam != 0` 后读字段并拷贝再 `SetWindowPos`（`app.rs:942-950`），前提属实。
- `run()` 内 DPI/类注册/指标：`SetProcessDpiAwarenessContext` 传哨兵上下文不解引用指针（`app.rs:1037-1038`）；`InitCommonControlsEx` 传栈上结构体（`app.rs:1041-1046`）；`GetModuleHandleW(null)`（`app.rs:1051-1052`）；`RegisterClassExW` 时类名缓冲存活至 `CreateWindowExW` 之后（`app.rs:1049-1050`、`app.rs:1069-1070`、`app.rs:1098-1113`），注释准确。类从未注销，进程单次注册属良性。
- `GlobalLock/GlobalUnlock` 与拷贝长度（clipboard 侧）：见 §4，通过。

### 字体句柄时机【通过】
- 无 `SelectObject` 直接调用（GDI 选择经 `WM_SETFONT` 消息完成，`app.rs:322-326`）。DPI 重建顺序为“建新字体→赋 `state.font`→`apply_font` 从全部 18 个控件撤下旧字体→`DeleteObject(旧)`”（`app.rs:928-937`），不存在删正在选用的字体。`WM_DESTROY` 删除且置空（`app.rs:1014-1018`），子控件先于父窗口 `WM_DESTROY` 销毁，删除时不被选用；重复 `WM_DESTROY` 因指针已清零走默认过程，不会二次删除。
- 【次要】`create_font` 失败（返回空）时 DPI 已更新但旧字体保留，且同 DPI 再来不会重试，字号可能不匹配：`app.rs:926-941`。仅视觉后果。另 `GetMessageW` 返回负值直接跳出循环（`app.rs:1148-1150`）而未走 `WM_DESTROY` 时，`state_box` 的 `font` 原始句柄无 Drop 清理，会漏到进程退出由 OS 回收——该路径在参数合法时不可达，定次要。

## 2. 控件句柄/状态一致性

### 控件创建失败处理【次要，功能面】部分处理、防崩
- 创建：`create_controls`（`app.rs:642-782`）建 18 个控件后 `apply_font`；`WM_CREATE` 只检查滑块/长度编辑框/生成按钮三个（`app.rs:900-905`），其余（如密码显示、复制按钮、超时下拉、各复选框）失败时窗口仍保留半残功能。好的一面：所有使用点经空句柄守卫（`send_message` `app.rs:179-181`、`set_text` `app.rs:188-190`、`place` `app.rs:254-257`、`enable_control` `app.rs:247-249`、`is_checked` 经 `send_message`），不会因空句柄崩溃。主窗口创建失败亦只返回 1、无提示（`app.rs:1114-1116`）。
- 最小修复：`WM_CREATE` 检查关键集合扩至密码显示/复制/下拉/复选框（或除静态标签外全检），失败返回 -1；主窗口失败给一次性 `MessageBoxW`（需有 owner 前用桌面消息框）或至少记录退出码区分。

### 字体重建（WM_DPICHANGED）【通过】
- 见 §1【通过】：无泄漏旧字体、无删在用字体的路径。重复 DPI 变化每次替换并删除前一字体（`app.rs:928-937`）。

### 定时器 SetTimer/KillTimer【通过为主，附次要】
- 通过：复制时先 `KillTimer` 再 `SetTimer` 并检查返回 0 降级提示（`app.rs:500-510`）；清除时 `clear_owned_clipboard` 先杀定时器再动作（`app.rs:413-414`），同一 `TIMER_ID`（`app.rs:68`）配对；窗口销毁由系统回收定时器。
- 【次要】`on_timeout_changed` 忽略 `SetTimer` 返回值却报“将在 N 秒后清除”（`app.rs:541-544`），设置失败时提示不实；且 `clear_owned_clipboard` 在 `clear_if_owned` 前 `take()` token（`app.rs:415-424`），`OpenClipboard` 失败（`Failed`）时 token 已被消费、关闭时无法重试，剪贴板内容可能滞留。最小修复：该路径检查返回值并在 `Failed` 时保留 token 供 `WM_CLOSE` 再试。

### 消息循环 IsDialogMessage【通过】
- `app.rs:1151-1155`：`consumed != 0` 则 `continue`（不翻译/分发），否则落入 `TranslateMessage/DispatchMessageW`（`app.rs:1161-1163`），符合对话框消息惯例；Esc 兜底（`app.rs:1156-1159`）覆盖焦点在主窗口自身、IsDialog 未消费的情形，与 `WM_KEYDOWN`（`app.rs:997-1005`）互为冗余但不冲突。
- 【次要】`GetMessageW` 返回负值与 `WM_QUIT` 同以 `break` 退出且退出码不可区分（`app.rs:1144-1150`）；`GetMessageW(hwnd=null)` 取线程全部消息，本单窗应用可接受。

## 3. 敏感内存

### Zeroizing<String> 真正 drop 的路径【通过】
- 初始为 `None`（`app.rs:112`，类型 `app.rs:77`）。生成成功赋值 `state.password = Some(password)` 时旧 `Zeroizing` 被 drop 擦除（`app.rs:463-464`）；生成失败显式置 `None`（`app.rs:472-475`）；参数实际变更经 `invalidate_password` 置 `None`（`app.rs:394-395`，触发面：复选框实际变化 `app.rs:819-832`、长度编辑合法新值 `app.rs:839-842`、滑块合法新位置 `app.rs:978-981`）；超时下拉不是生成参数，不失效，正确。关闭：`cleanup_on_close` 置 `None` 并清显示（`app.rs:429-433`），`WM_CLOSE` 与 `WM_DESTROY` 共用且幂等（`app.rs:1007-1014`）；循环结束 `drop(state_box)` 为第二道防线（`app.rs:1166-1168`）。失效后显示经 `refresh_password_display` 变空/圆点并禁用复制（`app.rs:381-390`）。

### STATIC 真密码的额外拷贝【重要，见 F2】及设计残余【次要】
- 【重要】`set_text(display, password)` 的宽字符 `Vec<u16>` 为普通堆分配，函数返回即释放但不擦除（`app.rs:151-153`、`app.rs:187-194`、`app.rs:384`）。`password.as_str()` 本身不拷贝、核心 `generate` 返回即 `Zeroizing<String>` 无多余 String 克隆（`app.rs:462-464`），故唯一进程内未擦副本就是这条宽字符路径。最小修复：新增 `set_password_text` 使用 `Zeroizing<Vec<u16>>`（可复用 clipboard 的 `to_wide_zeroized` 思路并提升为 `pub(crate)`），仅显示分支走该路径。
- 【次要，设计残余】`SetWindowTextW` 必然把真密码拷入 STATIC 控件的系统缓冲，应用无擦除 API；隐藏切换时系统释放旧缓冲但不保证清零（`app.rs:383-388`）。这是“屏显密码”的固有限制、不可由本代码完全消除，应在安全声明中注明，不算实现缺陷。隐藏态固定圆点串（`app.rs:72`、`app.rs:386`）不泄露长度，此点通过。
- 剪贴板路径通过：`copy_text` 本地宽字符为 `Zeroizing<Vec<u16>>`、拷贝后随返回擦除（`clipboard.rs:283-298`）。

### get_text_zeroizing 的 EDIT 读取缓冲【通过（用途限定），附次要】
- 仅用于长度数值框、文档明示禁用于密码（`app.rs:196-198`）；`buf[..copied]` 前有 `copied.clamp(0, len)`（`app.rs:208-209`）与容量 `len+1`，不会越界。缓冲 `vec![0u16; len+1]`（`app.rs:204`）为普通 Vec、`from_utf16_lossy` 再产一字符串（包 `Zeroizing`），对数字文本无敏感性。定通过，次要建议：改名或使内部缓冲亦 `Zeroizing` 以免误用。

### panic 路径【通过】
- 生产代码（排除 `#[cfg(test)]`）无 `unwrap()`/`expect()`：`app.rs` 仅 `unwrap_or`（`app.rs:539`）；`clipboard.rs` 仅 `unwrap_or`（`clipboard.rs:277`）与不可达的 `debug_assert`（见下）。索引仅 `buf[..copied]`（已夹取，`app.rs:209`）；下拉索引走 `.get()`（`app.rs:528`）。测试内 `unwrap_err`/下标（`clipboard.rs:464-465`、`clipboard.rs:480`）不入生产。
- release 为 `panic=abort`（`Cargo.toml:15`），wnd_proc 内 panic 只会整进程 abort（可用性损失非 UB）；debug 构建的 unwind 跨 `extern "system"` 回调（`app.rs:860`）理论上为 UB，但已审路径无可达 panic。算术溢出（debug 检查开启）面：`len+1`（控件文本长度有界，`app.rs:204`）、`suggested.right - x`（系统 RECT，`app.rs:947`）、`copied_at + Duration`（常量秒数，`app.rs:535`）均不可达溢出。`debug_assert!(!raw.is_null())`（`clipboard.rs:239`）由分配成功不变量保证（`clipboard.rs:187-190` 判空、`clipboard.rs:214-217` 原样交出），不可达；建议改为返回错误以彻底关闭 debug panic 面，定次要。

## 4. clipboard.rs 所有权

### OwnedGlobal release/Drop 防双重释放【通过】
- 分配（`clipboard.rs:180-192`）：0 字节拒、判空；锁定/解锁配对（`clipboard.rs:195-211`），`make_text_global/make_dword_global` 均在成功 `lock` 后无条件 `unlock`（`clipboard.rs:290-296`、`clipboard.rs:305-311`），锁失败不增加引用、Drop 释放未锁定的块安全。`release`（`clipboard.rs:213-218`）先交出句柄并把自有字段置空，随后 `self` 的 Drop 看到空便不释放；`Drop`（`clipboard.rs:221-232`）非空才 `GlobalFree` 一次并置空。双重释放条件不成立。
- 【次要】`lock(&self)/unlock(&self)` 以共享引用暴露，理论可双锁；当前私有调用点各仅锁一次。建议改 `&mut self` 或加锁计数断言。
- 成功/失败转移（`clipboard.rs:237-253`）：`SetClipboardData` 成功后绝不再触碰/释放该句柄（系统接管）；失败按 MSDN 语义句柄仍自有，`GlobalFree` 恰一次。标记循环中任一失败经 `?` 上抛，调用方 `empty_clipboard_best_effort` 清除半成品（`clipboard.rs:337-340`、`clipboard.rs:362-366`），不会留下未标记文本（仅当二次清空亦失败时残留，属次要，见下）。

### ClipboardGuard Drop 与手动路径【通过】
- `CloseClipboard` 全模块仅出现在 Guard 的 `Drop`（`clipboard.rs:132`），grep 确认无手动关闭；Guard 仅由 `open_clipboard` 在 Open 非 0 时构造（`clipboard.rs:137-146`），且为私有单位结构体不可复制。`copy_text` 中 guard 活到内层作用域末、关闭后才读序号（`clipboard.rs:358-376`）；`clear_if_owned` 早退/出错都经 guard 关闭（`clipboard.rs:386-394`）。同线程构造与析构、未存入 `AppState`，不会重复 Close 或漏 Close。模块的持锁读序号/关锁后读序号设计（`clipboard.rs:15-17`、`clipboard.rs:373-375`）与路径一致。
- 【次要】序列号等值判拥有在“关锁后另一进程恰在读序号前写入”的小窗口内可能把他人内容误判为自有并在定时清除时清空（仅误清、非泄密）；且 `clear_owned_clipboard` 侧 token 先 take 再清除，Open 失败时丢失重试机会（见 §2 次要项）。
- 【次要】`copy_text` 失败二次 `empty_clipboard_best_effort` 忽略失败（`clipboard.rs:361-366`）：正常同会话清空必成，极端失败时未标记残留可能存留。建议二次清空失败时至少在状态栏走 app 侧既存“请手动清除”文案（当前调用方只收到原错误）。

### RegisterClipboardFormatW 宽缓冲与 GlobalAlloc 大小【通过】
- 格式名缓冲带 NUL、本调用内存活、同步只读（`clipboard.rs:266-269`），为非敏感静态名，普通 `Vec` 可接受；结果校验 `0xC000..=0xFFFF` 并以 `OnceLock<u16>` 缓存、失败不缓存重试（`clipboard.rs:262-278`，校验在 `clipboard.rs:120-122` 与 `clipboard.rs:270-271`）。
- 大小：文本字节长用 `checked_mul(size_of::<u16>())`（`clipboard.rs:285-288`），分配层另拒 0（`clipboard.rs:181-183`）；`copy_nonoverlapping` 长度为宽单元数、源目的互不别名（新建堆块 vs 本地缓冲，`clipboard.rs:291-295`），DWORD 用 `write_unaligned` 不假设对齐（`clipboard.rs:306-310`）。全局块均为 `GMEM_MOVEABLE|GMEM_ZEROINIT`（`clipboard.rs:186`），符合 `SetClipboardData` 须可移动的约定。含内 NUL 在打开前拒绝（`clipboard.rs:350-352`），格式注册在打开前完成避免误清用户剪贴板（`clipboard.rs:354-355`）。

### CreateWindowExW 的 lpParam 的 Box 创建失败处理【通过】
- 该路径在 app.rs（clipboard.rs 不建窗）：`lpParam` 指向 `run()` 的 Box（`app.rs:1083`、`app.rs:1111`），创建失败（空 HWND 或 `WM_CREATE` -1）时由系统在返回前完成窗口销毁与 `WM_DESTROY` 清零，`run()` 见空句柄直接返回（`app.rs:1114-1116`），Box 只释放一次（`app.rs:1168` 作用域/显式 drop），见 §1【通过】条。无任何 `Box::from_raw` 重新接管，故不存在失败时泄漏或二次释放。

## 5. 32/64 位与 ARM64

### 【通过，整体】WPARAM/LPARAM、hwnd 字段、TBM_GETPOS、GetWindowLongPtrW
- 类型均取 `windows-sys` 的架构别名：`WPARAM`（= `usize`）、`LPARAM`（= `isize`）、`HWND`（不透明指针）（导入 `app.rs:16`）。拆包 `loword/hiword` 以 `usize` 移位（`app.rs:170-176`），`WM_SIZE`/`WM_DPICHANGED` 取值（`app.rs:909-910`、`app.rs:925`）在 32/64 位一致。`lparam as HWND` 比对轨道条（`app.rs:962`）、指针经 `as LPARAM`/`as isize`/`as WPARAM` 传递（`app.rs:207`、`app.rs:325`、`app.rs:773`、`app.rs:876`、`app.rs:882`）均为同宽转换、位模式保持；ID 以 `isize` 存（`app.rs:54-66`）、`id as HMENU`（`app.rs:230`）对小正数与静态 -1 的 Win32 约定在两架构均成立。`TIMER_ID: usize`（`app.rs:68`）与 `SetTimer/KillTimer`/ `wparam == TIMER_ID`（`app.rs:987`）一致。
- hwnd 字段全为 `HWND` 并以 `null_mut()` 初始化、`is_null()` 判空（`app.rs:88-105`、`app.rs:121-138`），未自定义整数句柄类型。`AppState` 无 `repr(C)`、仅以指针在 Rust 侧访问，Win32 只接触 `windows-sys` 的系统结构体（`CREATESTRUCTW/MINMAXINFO/RECT`），无布局假设。
- `TBM_GETPOS: u32 = WM_USER`（`app.rs:51-52`）：核对本地 windows-sys 0.59 源码，`TBM_SETPOS=1029`、`TBM_SETRANGE=1030`，即 `WM_USER(=1024)+5/+6`，故 `WM_USER+0` 的本地常量正确，且位数无关。
- `GetWindowLongPtrW/SetWindowLongPtrW`（`app.rs:876`、`app.rs:882`、`app.rs:1022`）用指针宽变体 win32 上由 windows-sys 内部正确映射，非误用 32 位 `GetWindowLongW`。ARM64 Windows 为 64 位小端，`u16/u32` 拷贝与 DWORD 标记均为原生进程内格式。
- 【次要（理论）】`dpi as i32`（`app.rs:167`、`app.rs:275`）在 DPI 超过 i32 上限时回绕，但 DPI 来自系统 API 且实际有界，不可达。
