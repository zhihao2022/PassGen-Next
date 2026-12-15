# Windows 敏感剪贴板格式调研（交接备忘，给实现者 C）

> 调研范围：只读核实 Win32 剪贴板敏感标记的正确调用方式；未修改任何 Rust 代码，
> 本文件是本次唯一新建文件。联网核实于 2026-12-14：Microsoft Learn 页面逐页抓取，
> 并对照 Chromium、KeePassXC 的公开实现行为（只看行为，未抄代码），以及本机
> `windows-sys 0.59.0` 源码逐行核对签名。文中每节按「结论 → 依据 → 风险」组织。
> 微软文档未定义之处明确标注「未定义」，不要把惯例当规范。

## 0. 一页结论（TL;DR）

密码文本走标准格式 `CF_UNICODETEXT`，同时在**同一次** `OpenClipboard…CloseClipboard`
会话内额外放 3 个注册格式标记。三格式推荐参数：

| 格式名（注册名，大小写敏感按原文写，系统比较大小写不敏感） | 第二参数实参（`SetClipboardData(fmt, ?)`） | 载荷布局 | 效果 |
|---|---|---|---|
| `ExcludeClipboardContentFromMonitorProcessing` | HGLOBAL（非 NULL、非零大小） | 4 字节小端 DWORD = `1`（推荐统一按 DWORD 写） | 整份剪贴板内容不进历史、不云同步 |
| `CanIncludeInClipboardHistory` | HGLOBAL | 4 字节小端 DWORD = `0` | 不进本机剪贴板历史（Win+V）；不影响云同步 |
| `CanUploadToCloudClipboard` | HGLOBAL | 4 字节小端 DWORD = `0` | 不云同步到其它设备；不影响本机历史 |
| `CF_UNICODETEXT`（标准格式 13） | HGLOBAL | UTF-16LE 文本 + 结尾 NUL，字节数 `(码元数+1)*2` | 实际密码文本 |

推荐时序（§3 有完整论证）：

```text
启动时（锁外）: RegisterClipboardFormatW ×3，缓存 u32 结果，任一为 0 即失败上报
复制时:
  1. 预分配 4 个 HGLOBAL 并填好（锁外；任一失败 → 释放未转移者，整体中止，不动剪贴板）
  2. OpenClipboard(真实 HWND)         ← 必须传真实窗口，禁止 NULL（§6）
  3. EmptyClipboard()                ← 清掉此前一切格式（含自定义格式）
  4. SetClipboardData 三个标记        ← 任一失败：释放该块、Close、整体报错（fail-closed）
  5. SetClipboardData(CF_UNICODETEXT) ← 失败：释放该块、Close、报错
  6. GetClipboardSequenceNumber()    ← 锁内捕获一次（seq_in）
  7. CloseClipboard()
  8. GetClipboardSequenceNumber()    ← 锁外再捕获一次（seq_out），两者都存（§5）
```

铁律：`SetClipboardData` 成功 ⇒ 系统接管 HGLOBAL，永不 `GlobalFree`、永不写入；
失败（返回 NULL）⇒ 仍归调用方，立即 `GlobalFree`。`GetLastError` 必须紧跟失败调用
读取，后续任何调用都会覆盖它（§8 有所有权矩阵表）。

---

## 1. `ExcludeClipboardContentFromMonitorProcessing` 的第二参数

### 结论（推荐做法）

传**指向 DWORD 的 HGLOBAL**，块内容写小端 DWORD `1`，块大小 4 字节，
`GlobalAlloc(GMEM_MOVEABLE, 4)`。绝不传 NULL，绝不传零大小块，不要把密码文本放进该格式。

### 依据

- 微软《Clipboard Formats》「Cloud Clipboard and Clipboard History Formats」一段
  原文对三格式的定义分工明确（[S1]）：Exclude 一项只写「Place any data on the
  clipboard in this format」（在该格式放**任意数据**）即可阻止历史与同步；
  另两项则明确要求「serialized DWORD value of zero / one」。微软刻意不定义
  Exclude 的载荷语义——按文义，监控方只需**检测该格式存在**，不读内容。
  这与「NULL = 延迟渲染」的定义冲突：`SetClipboardData` 文档规定第二参 NULL
  表示「窗口在被请求时再渲染该格式」（delayed rendering），不是「空标记」
  （[S3]）；真传 NULL 的后果见下条风险。
- 开源惯例（行为）：
  - **KeePassXC**：其 `Clipboard::setText` 在 Windows 分支同时放三格式——
    Exclude 放字节串 `"1"`（1 字节内容），另两个放 4 个零字节
    （[S16]，其维护者在 issue 中澄清 2.7.10 起三格式齐放 [S19]）。
  - **KeePass 2.x 作者**：公开说明其实现同时使用全部 3 个格式，理由正是
    「older Windows 10 versions might know the other 2 clipboard formats only」
    （[S18]）——即三格式齐放是为兼容不同系统版本是否认得某格式。
  - **Chromium**：并不使用 Exclude 格式；其保密写入只放
    `CanIncludeInClipboardHistory` 与 `CanUploadToCloudClipboard` 的 DWORD 0
    （`WriteConfidentialDataForPassword`，[S14]），且全文件未注册
    `ExcludeClipboardContentFromMonitorProcessing`（格式注册见 [S15]）。
    说明微软系统历史服务认「两个 DWORD 0」即可，Exclude 是新增的最强单标记。
  - Signal Desktop：公开代码走 Electron `clipboard.writeText`（[S17]），
    未见其显式设置三格式——不作为正面依据，Electron/Chromium 下层行为另计。

### 风险（微软未定义处）

1. 载荷、大小、取值（1 字节 "1"？DWORD 1？1 字节 0？）微软均未定义，现有实现
   不一致（KeePassXC 用 1 字节，博客/Delphi 示例用 DWORD 1）。选择 DWORD `1`
   的理由：任何按 DWORD 解读的第三方监控读到非零即放行排除逻辑；任何只看
   「格式是否存在」的监控同样命中。若某监控按 1 字节读，第一字节为 `0x01`
   非零，语义不变。三格式块统一 4 字节也便于实现者用同一分配辅助函数。
2. 传 NULL 的真实风险：格式会以延迟渲染形式出现在枚举中，历史/第三方监控
   一旦 `GetClipboardData(Exclude)`，系统便向本窗口投递 `WM_RENDERFORMAT`；
   本程序若不处理该消息，该格式无数据——监控按「Get 失败」处理就可能**放行**
   密码进历史（fail-open）。且窗口销毁后延迟格式直接失效。微软文档也没说
   NULL 能触发排除语义。**结论：Exclude 必须传真实 HGLOBAL。**
3. 不要误放文本「顺带排除」：早期 Stack Overflow 答案曾把密码塞进 Exclude
   格式，后在评论中被纠正为「任意数据即可，甚至空白缓冲也可以」
   （[S11]）——塞文本既无必要，还让一个本应只做标记的地方多留一份明文副本。

---

## 2. `CanIncludeInClipboardHistory` / `CanUploadToCloudClipboard` 值 0 的传法

### 结论（推荐做法）

两格式各传一个 **4 字节、内容为小端 DWORD `0` 的 HGLOBAL**：

```text
GlobalAlloc(GMEM_MOVEABLE, 4)          // = sizeof(DWORD)
GlobalLock → *mut u32 = 0 → GlobalUnlock
SetClipboardData(fmt_history, h)       // h 为 HGLOBAL(cast 为 HANDLE)，绝非 NULL
SetClipboardData(fmt_cloud,   h2)
```

可选 `| GMEM_ZEROINIT`（或等价的 `GHND = 0x0042`）预清零——结果字节相同，
下文说明为何仍推荐显式 Lock+写入。

### 依据

- 微软原文（[S1]）：「Place a serialized DWORD value of zero on the clipboard
  in this format … or place a value of one … to explicitly request inclusion」。
  「serialized DWORD」即 4 字节 DWORD 的字节序列（Windows 小端序）。
  **「值 0」修饰的是载荷 DWORD，不是句柄**——与 NULL 句柄（延迟渲染）
  是三回事。
- **Chromium** 的实现行为正是如此：`WriteClipboardHistory` /
  `WriteUploadCloudClipboard` 各写 `DWORD value = 0` 的 4 字节经
  `GlobalAlloc(GMEM_MOVEABLE, size)` + Lock + memcpy + Unlock 放入
  （[S14]）。其 `WriteData` 对用完即弃的句柄在 `SetClipboardData` 失败时
  `GlobalFree`（同源）。
- KeePassXC 在 Qt 层放 `{4, '\0'}` 四个零字节（[S16]），与 DWORD 0 等价。
- 零初始化变体：流传很广的 Stack Overflow 答案用
  `GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, sizeof(DWORD))` 后直接
  `SetClipboardData`（不 Lock 不写入）[S12]——字节结果为 4 个零，等价成立。
  微软 `GlobalAlloc` 文档确认 `GMEM_ZEROINIT` 使内存零初始化、
  `GHND = GMEM_MOVEABLE|GMEM_ZEROINIT`（[S8]）。
- 第三方监控的判读惯例与此一致：CopyQ 文档把「`CanIncludeInClipboardHistory`
  或 `CanUploadToCloudClipboard` 为 0」列为机密标记而跳过存储
  （[S20][S21]），判读前提是能读到 4 字节 DWORD。

### 风险

1. **传 NULL 句柄是 fail-open 陷阱**：监控方做「格式存在 → GetClipboardData →
   读 DWORD」时，NULL 延迟渲染格式 Get 得到空句柄或触发渲染请求，监控可能
   按「无标记」处理。此外 NULL 格式要靠 `WM_RENDERFORMAT` 兑现，
   本程序不兑现则内容等于不存在。
2. 块小于 4 字节（如 1 字节 0）：微软未定义长度不足时的行为；第三方监控
   若按 `GlobalSize==4` 校验（已有开源工具如此判读），会判为「未知/缺失」。
   块大于 4 字节（如 8 字节）：按 DWORD 读首 4 字节多半无碍，但仍是未定义，
   无必要。**锁死 4 字节。**
3. `GMEM_ZEROINIT` 单独满足需求时可免 Lock/写入（少 2 次调用、少一个失败点），
   但显式写 0 与其它格式处理路径统一、可审计；且若忘加 ZEROINIT 而免写
   则内容是未定义堆垃圾。实现者二选一、不要混：推荐显式 Lock 写 0u32
   （`GMEM_MOVEABLE` 单独即可，与 Chromium 行为一致），调试期可加
   `GMEM_ZEROINIT` 双保险，无害。

---

## 3. 调用顺序与会话敏感性

### 结论（推荐做法）

- 顺序：同一会话内——标记在前、`CF_UNICODETEXT` 在后
  （`Empty → Exclude → CanInclude → CanUpload → CF_UNICODETEXT → Close`）。
  理由见风险 2；同时做真机验证（§「未决清单」）。
- **必须在同一次 `OpenClipboard` 会话内、在 `CloseClipboard` 之前**完成
  全部 4 次 Set。Close 后不得再「补设」标记。

### 依据

- `SetClipboardData` 文档：函数要求「window must be the current clipboard
  owner, and the application must have called OpenClipboard」；`CloseClipboard`
  文档明言「Do not place an object on the clipboard after calling
  CloseClipboard」（[S3][S6]）。微软《Clipboard Operations》给出的标准序列
  是 Open → Empty → 逐格式 Set → Close（[S10]）。
- 历史/云同步是系统侧监控进程在复制完成后（实际是 Close 后内容定型时）
  对「整份剪贴板格式集合」做判读；Close 后再开会话追加格式，既不成为 owner
  （owner 只在 Empty 时转移，[S22]），又会让监控在 Close 瞬间先判读一份
  **只有密码没有标记**的集合——机密泄漏窗口真实存在。
- 微软对「标记与正文谁先谁后」未做任何规定；一般性指引只是「把信息最丰富的
  格式放最前」以利枚举优先（[S10][S2]）。两种顺序在野外都有：
  - Chromium：Open → Empty → 正文/其它格式 → 隐私标记 → Close
    （其 ScopedClipboard 析构即 Close，标记写入在分发正文之后 [S14]）。
  - Delphi/C# 公开示例：Open → Empty → 三标记 → 正文 → Close
    （[S11]）。两者均报告在 Windows 10/11 上有效，说明顺序非判读条件，
    最终 Close 时四格式齐全即可。

### 风险

1. 若标记排在正文后、且标记分配/Set 中途失败而程序异常退出，
   已在剪贴板上的明文可能被系统监控先行捕获（Close 未执行时系统是否已
   判读，微软未定义）。标记前置 + 预分配全在锁外（§0 时序），把「带明文
   却无标记」的暴露面压到最小——这是推荐前置的唯一理由，不是文档规定。
2. 标记前置使 `EnumClipboardFormats` 的枚举顺序里注册格式在前；
   只认 `CF_UNICODETEXT` 的普通粘贴方按格式 ID 查找、不受顺序影响；
   按枚举顺序取「第一个认得的格式」的少数通用粘贴方会跳过不认识的
   0xC000 注册格式后继续找文本，同样无碍。风险可接受，以真机粘贴测试兜底。
3. 历史服务对格式集合的快照时机（Empty? 首个 Set? Close?
   WM_CLIPBOARDUPDATE 投递后？）微软未定义；只可确信「Close 后补设」不可靠。
   因此禁止补设，禁止分两次 Open 各放一半。

---

## 4. `RegisterClipboardFormatW`：范围、类型、重复、失败

### 结论

- 返回类型按 **UINT（u32）** 保存（windows-sys 绑定即 `-> u32`，下节签名表）。
  底层 CLIPFORMAT 时代它被定义为 WORD（u16）、范围
  `0xC000..=0xFFFF`；在 Rust 里保存为 u32、不截断、直接喂给同样取 u32 的
  `SetClipboardData` 即可。断言 `fmt != 0` 且 `0xC000 <= fmt <= 0xFFFF`
  可作防御性检查，非必需。
- 启动时注册一次并缓存（`OnceLock<u32>` 或进程级静态），不要每次复制都注册
  （重复注册同名不产生新格式、不耗资源，但白付一次调用且失败面无谓放大）；
  Chromium 的做法也是 static 缓存、且注册失败直接 CHECK 终止
  （`RegisterClipboardFormatChecked`，[S15]）。
- 失败即返回 **0**：立即 `GetLastError()`，整体中止本次复制并上报，
  绝不拿 0 去 `SetClipboardData`（格式 0 无效）。

### 依据

- 微软《RegisterClipboardFormatA》页：失败返回 0；同名再注册返回既有值、
  名称比较大小写不敏感；注册格式值域 `0xC000–0xFFFF`；在剪贴板上放置/取回的
  注册格式必须是 HGLOBAL 形态（[S4]）。W 版与 A 版仅字符串编码不同，
  语义相同。
- 《Clipboard Formats》亦确认：同名只注册一次、两次调用返回相同值，
  两应用可借同一值共享数据（[S2]）——即跨进程约定全靠这个名字。
- 注册总数上限约 16384 个 atom（Chromium 注释与文档引用，[S15]）；
  本应用只注册 3 个固定名，耗尽不在风险内（原子只增不减，故切勿在用户
  输入循环里以可变字符串注册格式名）。

### 风险

- 格式名必须逐字精确（比较大小写不敏感是系统特性，不是鼓励写错大小写）；
  三个名字在 §0 表中照抄微软原文。写错名 = 注册出一个新格式，
  系统监控永远等不到正确名字，等于标记全丢。
- 缓存的 u32 切勿在某处被误存为 i32 再符号扩展后回传：值域最高
  `0xFFFF`，存 i16 会变负数、存 i32 则无碍——但直接存 windows-sys 的
  u32 返回值最省心。

---

## 5. `GetClipboardSequenceNumber` 语义与「持锁读序比对」

### 结论

- 扣锁读取序列号做变更检测**站得住**，但应与文本内容比对双保险，
  而不是只依赖序列号。推荐协议：
  - 写入：锁内捕获 `seq_in`（全部 Set 成功之后、Close 之前）；
    Close 后捕获 `seq_out`；同时保存两个值（uint32，`0` 视作「未知」丢弃，见风险 3）。
  - 自动清除判断（定时到点时）：Open(真实 HWND) → 读当前 seq →
    若当前 seq 等于 `seq_in` 或 `seq_out` **且** `GetClipboardData(CF_UNICODETEXT)`
    读到的文本与当初写入的密码逐字相等 → 才 EmptyClipboard 清除；
    任一不符 → 认为用户已改过剪贴板内容，不动它。

### 依据

- 微软文档（[S7]）：系统按 window station 维护序列号，内容变更或剪贴板被
  清空时递增；可用于检测变化、优化缓存；延迟渲染格式在真正渲染前不递增；
  无 `WINSTA_ACCESSCLIPBOARD` 权限时返回 0。
- 微软《Using the Clipboard》「Query the clipboard sequence number」：
  32 位值，比对两次返回值即可判变；并提示它不是通知机制、不应轮询，
  应配格式监听器（[S10] 引文页）。Raymond Chen 同文亦以
  `GetClipboardSequenceNumber() != cached` 做缓存失效判据（[S23]）。
- 「持锁原子快照」的立论：`OpenClipboard` 期间其它应用不能修改剪贴板
  （[S5]），故锁内读到的「seq + 数据」是一致快照；离开锁后读 seq 再读数据
  是两个时刻的拼凑，中间可被他人写入插入——自动清除这类「借我写的动你写的」
  操作必须在同一把锁内完成比对+清空决策。
- 两种捕获时机都有真实先例：
  - SDL（锁内）：Open → Empty → Set → `clipboard_count = GetClipboardSequenceNumber()`
    → Close（[S24]）——即本备忘推荐的 `seq_in` 做法。
  - golang-design/clipboard（锁外）：Close 后再读 seq 并轮询变化
    （[S25]）；Chromium 的 Clear 注释放言 seqno 在剪贴板析构（Close）之后
    已经变更（[S14]）。
  两者并存正说明微软未定义递增发生的确切点（见风险 1），故双捕获。

### 风险

1. **递增发生的时刻/次数未定义**：是 Empty 时、每次 Set 时还是 Close 时
   递增，一次事务递增几次，文档只字未提。仅捕获 `seq_in` 时若递增在 Close，
   定时比对永远不等 → 自动清除永不触发（fail-safe，但功能失效）；
   仅捕获 `seq_out` 时 Close→捕获之间若被他人抢写，会误记他人 seq →
   可能误清用户新内容（fail-dangerous）。双捕获+文本比对同时挡住两种失效：
   文本相等才是清除的最终闸门（KeePassXC 的 `clearCopiedText` 正是
   「现剪贴板文本 == 当初写入文本才清」，[S16]）。
2. 溢出回绕：DWORD 32 位，`2^32` 次变更后回到原值。人类复制速率下要数十年；
   在自动清除窗口（秒～分钟级）内恰好回绕 2^32 次且文本恰好相同，
   概率可忽略。微软文档未承诺不回绕、亦未承诺回绕语义——按模 2^32 等值
   比较即全部处理。
3. 返回 0 有歧义：可能是权限不足的哨兵，也可能是初始值。实现上把捕获到的
   `0` 当「未知、放弃仅靠 seq 判断」，退回文本比对；不要把 `0 == 0` 当
   「未变更」。
4. 我们全程立即渲染（从不传 NULL 句柄），不受「延迟渲染时不递增」条款影响；
   若将来有人为标记传 NULL，此条立即作废（又一条禁止 NULL 的理由）。
5. 多线程注意：Open/seq/Get/Close 必须在同一线程（同一 task）内成对完成；
   GUI 程序天然在 UI 线程串行即可。不要在后台线程生成一个「读好 seq」
   的结果再回 UI 线程据此操作——中间隔着锁的释放，判断已过期。

---

## 6. `EmptyClipboard` / `CloseClipboard` 配对与 `OpenClipboard` 失败

### 结论

- 事务模板：`OpenClipboard(真实 HWND)` 成功后**必须**恰好配对一次
  `CloseClipboard()`，哪怕中途失败也 Close；用 RAII 守卫保证。
- **`OpenClipboard` 写路径必须传真实 HWND（主窗口或消息窗口），禁用 NULL。**
- Open 失败 = 大概率被别的进程短暂持有 → 短重试；放弃时给用户可理解的
  报错，不要静默失败、不要无限自旋。
- Empty 失败（返回 0）立即中止：不继续 Set，直接 Close 上报。
  Empty 成功意味着原内容已被系统销毁——后续 Set 再失败，
  剪贴板只剩已放入的标记（或全空），属于预期内的失败态，向用户报「复制失败」
  即可，不要试图回滚原内容（已不可恢复）。

### 依据

- 《EmptyClipboard》（[S6]）：先 Open 才能 Empty；成功返回非零；
  Empty 后当前打开者成为 owner 且旧数据句柄被系统释放。
- 《OpenClipboard》（[S5]）：另一窗口打开着时失败；每个成功的 Open 都应
  配一个 Close；HWND 指定的窗口不自动成为 owner，须 Empty 才成为。
- **NULL 陷阱**（[S5][S3][S6] 三页同述）：`OpenClipboard(NULL)` + `EmptyClipboard`
  ⇒ owner 被设为 NULL ⇒ 其后的 `SetClipboardData` 失败。网传大量以 NULL
  打开再 Set 的博客代码与此相悖（古早「bonus data」路径对 Set 执法不严，
  Raymond Chen 有专文 [S22]），但微软现行文档明文警告、Chromium 在 UI 线程
  直接断言 owner HWND 非空（[S14]）。密码应用不应赌历史兼容行为：
  **写路径永远传真实 HWND。** （只读图省事可用 NULL，但本应用自动清除也要
  先比对再 Empty，同样走写路径，一律真实 HWND。）

### 风险与重试建议

- 无法一次打开的常见原因（按微软定义）：同一时刻只有一个持有者——
  另一个应用/远程桌面剪贴板重定向进程（rdpclip）正在打开中、剪贴板监控
  工具在变更通知后抢读、某应用长时间不 Close 甚至挂死持有。`GetLastError`
  可记录给日志，但重试策略按「瞬态占用」处理。
- 可引用先例（均为短退避、有限次）：
  - Chromium：5 次尝试，间隔 `Sleep(5)`ms，并注明 RDP 场景下 rdpclip
    读取会短暂持锁（[S14]，`ScopedClipboard::Acquire`）。
  - 微软 PowerToys：10 次 × 100ms（[S26]）。
  - golang-design/clipboard：10ms 轮询至 5s 超时（[S25]）。
  - 微软问答区的通案建议：短延迟重试 3 次 ×100ms（[S27]）。
- 给 C 的具体建议（GUI 点击触发，勿长时间阻塞 UI 线程）：
  同步重试 8–10 次、间隔 10–20ms（总时长 ≲200ms）即可覆盖 rdpclip/监控
  工具的瞬态持锁；仍失败则结束本次操作提示「剪贴板正被其它程序占用，请稍后
  再试」，或用消息定时器在后台再试 ≤2s。不要在 UI 线程 `Sleep` 秒级，
  不要 100% CPU 自旋，不要无限重试。
- Close 细节：所有在锁内 Lock 过的块必须在 Close 前 Unlock（`SetClipboardData`
  文档：可读到 Close 为止，但内存须在关锁前解锁 [S3]）；本实现习惯在每个
  Set 之前就 Unlock，天然满足。

---

## 7. `GlobalAlloc` 与 windows-sys 0.59 签名核对（64 位 / ARM64）

### 结论

- 文本块：`GlobalAlloc(GMEM_MOVEABLE, (utf16_code_units + 1) * 2)`，
  写入全部码元 + 显式结尾 U+0000；不需要为对齐二次补齐。
- 标记块：`GlobalAlloc(GMEM_MOVEABLE, 4)`，写入小端 u32。
- 每个 `GlobalLock` 成功都配一次 `GlobalUnlock`，且 Unlock 在 Set 之前。
- 架构差异仅在指针宽度：aarch64-pc-windows-msvc 下 `usize`=8 字节、
  DWORD 仍 4 字节（Windows LLP64）、**大小端为小端**（x86/ARM64 的
  Windows 均为小端）；签名与 x64 完全一致。

### 本机 windows-sys 0.59.0 实际签名（逐行核对）

路径：`~/.cargo/registry/src/index.crates.io-*/windows-sys-0.59.0/src/Windows/Win32/`

| 函数/类型 | windows-sys 绑定 | 出处 |
|---|---|---|
| `RegisterClipboardFormatW` | `fn(PCWSTR) -> u32`（UINT） | `System/DataExchange/mod.rs:75` |
| `SetClipboardData` | `fn(u32, HANDLE) -> HANDLE` | 同上 `:78` |
| `OpenClipboard` | `fn(HWND) -> BOOL` | 同上 `:72` |
| `CloseClipboard` / `EmptyClipboard` | `fn() -> BOOL` | 同上 `:5` / `:44` |
| `GetClipboardSequenceNumber` | `fn() -> u32`（DWORD） | 同上 `:55` |
| `GlobalAlloc` | `fn(GLOBAL_ALLOC_FLAGS, usize) -> HGLOBAL` | `System/Memory/mod.rs:30` |
| `GlobalLock` | `fn(HGLOBAL) -> *mut c_void` | 同上 `:33` |
| `GlobalUnlock` | `fn(HGLOBAL) -> BOOL` | 同上 `:36` |
| `GlobalFree` | `fn(HGLOBAL) -> HGLOBAL` | `Foundation/mod.rs:7` |
| `GetLastError` | `fn() -> WIN32_ERROR`（=u32） | 同上 `:6`、`:10179` |
| `HANDLE` / `HGLOBAL` / `HWND` | 三者皆 `*mut c_void` 的类型别名 | 同上 `:10232/:10234/:10243` |
| `BOOL` | `i32`（判失败用 `== 0`，不要用 `== TRUE`（1）以外的假设） | 同上 `:10185` |
| `GLOBAL_ALLOC_FLAGS` | `u32`；`GMEM_MOVEABLE=2`，`GMEM_ZEROINIT=64`，`GHND=66` | `System/Memory/mod.rs:253`、`:125-128` |
| `CF_UNICODETEXT` | `CLIPBOARD_FORMAT(=u16) = 13`，位于 Ole 模块 | `System/Ole/mod.rs:653`、`:1658` |

- HGLOBAL 与 HANDLE 在 Rust 中是同一底层类型（皆 `*mut c_void` 别名），
  传参互通；为可读性可写 `h as HANDLE`，显式标注「已移交/待移交」更清晰。
- `GlobalLock` 失败返回空指针；对零字节块返回 NULL——永不分配 0 字节
  （`GlobalAlloc(MOVEABLE, 0)` 返回「已丢弃」对象，文档明言 [S8]）。
- `GlobalUnlock` 返回值语义反直觉（[S9]）：解锁后计数归零时返回 **0 且
  `GetLastError()==NO_ERROR` 表示成功**；仍在锁定时返回非零；
  真失败亦返回 0 但错误码非 NO_ERROR。代码不要把「Unlock 返回 0」当错误
  处理；成对调用、恪守次数即可。
- 本项目 `crates/passgen-windows/Cargo.toml` 现有 feature 列表含
  `Win32_System_DataExchange`、`Win32_System_Memory`、`Win32_Foundation` 等，
  但**不含** `Win32_System_Ole`——`CF_UNICODETEXT` 常量在当前 feature 下
  不可见。实现者二选一：① 在本地写 `const CF_UNICODETEXT: u32 = 13;`
  （与微软标准格式表一致 [S28]，`SetClipboardData` 本就取 u32），
  推荐此法、零 feature 变更；② 给 windows-sys 加 `Win32_System_Ole` 后用
  `CF_UNICODETEXT as u32`，会顺带引入整个 Ole 模块，收益为零，不推荐。
- 大小计算注意：`(chars + 1) * 2` 里的 chars 是 **UTF-16 码元数**
  （Rust `s.encode_utf16().count()`），不是 Unicode 标量数、不是字节数；
  星平面字符占 2 码元。密码通常 ASCII，两者相同，但通用代码按码元算，
  并用 `checked_mul` 防溢出（密码长度下溢出不可能，仍建议 checked）。
  块的起始地址微软保证 8 字节对齐（[S8]），把块当 `*mut u16` / `*mut u32`
  写均无对齐问题。

### 依据

微软 API 页：`GlobalAlloc`（flags 取值、MOVEABLE 返回句柄需 Lock、零字节
丢弃对象、8 字节对齐保证 [S8]）、`GlobalLock`（计数增减、零字节/已丢弃
返回 NULL [S8 同页族]）、`GlobalUnlock`（返回 0 有两种含义 [S9]）、
`GlobalFree`（成功返回 NULL、失败返回原句柄 [S29]）；Chromium 的
`CreateGlobalData` 是 `(size+1)*sizeof(charT)` + 显式补 NUL 的标准做法
（[S14]）。

---

## 8. 所有权矩阵（失败路径归属）

### 结论 / 矩阵

设 `h` 为一块刚分配并填好的 HGLOBAL，`fmt` 为目标格式：

| 阶段 | 状态 | 所有权 | 动作 |
|---|---|---|---|
| `GlobalAlloc` 失败（`h` 为空） | 无对象 | 无 | 整体中止本次复制；不调用后续任何与 `h` 相关的清理 |
| `GlobalLock` 失败（返回空） | 块仍归调用方 | 调用方 | `GlobalFree(h)` 后中止该格式（文本失败＝整单中止；标记失败＝整单中止，见 fail-closed） |
| Lock 成功、写入完成、`GlobalUnlock` 后 | 块仍归调用方 | 调用方 | 尚未移交，失败可任意处置；记得本地副本（如 Rust `Vec<u16>` 明文）用毕 zeroize |
| `SetClipboardData(fmt, h)` 成功（返回非空） | 已移交 | **系统** | 忘掉 `h`：不 Free、不写、不再 Lock 长期持有；本地守卫置 `transferred=true` |
| `SetClipboardData(fmt, h)` 失败（返回 NULL） | 未移交 | **调用方** | 立刻读 `GetLastError`，`GlobalFree(h)`，Close 后上报失败 |
| 剪贴板随后被他人 `EmptyClipboard` 清空 | 系统释放 | 系统 | 应用无事可做；`CF_UNICODETEXT` 等标准格式由系统以 `GlobalFree` 回收（[S10] 表格）。注册格式见风险 2 |
| 本进程退出时仍为 owner | 立即渲染的格式 | 系统持有的数据快照 | 数据可被他进程粘贴（这正是复制的用途）；不需要、也不能在退出时 Free 已移交块 |

实现要点：用一个持有 `(HGLOBAL, transferred: bool)` 的守卫类型封装每块，
`Drop` 时仅当 `!transferred && !null` 才 `GlobalFree`；Set 成功后立即置位。
四个块在 Open 前预建，守卫数组统一管理，中途任一失败由 Drop 自动回收
未移交者——正好对应上表。

### 依据

- `SetClipboardData` 文档（[S3]）：成功则系统拥有该对象，应用不得再写/释放
 （Close 前可 Lock 读，且必须在关锁前解锁）；对象须以 `GMEM_MOVEABLE`
 分配。失败返回 NULL，细节取 `GetLastError`。
- 《Clipboard Operations》「Memory and the Clipboard」：放入剪贴板后所有权
  转系统；清空时系统按格式以 `GlobalFree` 等对应方式释放，`CF_UNICODETEXT`
  在 `GlobalFree` 一列（[S10]）。
- Chromium `WriteToClipboard`「Free handle on failure」、
  PowerToys 等实现均同形（成功不 Free、失败 Free）（[S14][S26]）。

### 风险（微软未把话说全之处）

1. 上表对 `CF_UNICODETEXT` 有微软表格背书；对**注册格式**（0xC000+）
   系统在清空时是否一定 `GlobalFree`，微软表格未单列——只在
   《Clipboard Formats》提到「私有格式（0x0200–0x02FF）句柄系统
   **不**自动释放、须 owner 在 `WM_DESTROYCLIPBOARD` 时自理」，
   注册格式不在私有区段之列（[S2]）。全部在野实现（含 Chromium 的
   DWORD 标记、KeePass 的注册格式）都按「成功移交、永不自理」行事并无
   泄漏报告，故按系统回收置信度高；但这是**惯例级确定性**，非文档级承诺，
   已列入未决清单待真机长稳观察（反复复制后检查进程句柄/内存是否增长）。
2. fail-closed 取向：任一标记 Set 失败即整单失败并 Close——宁可没有文本，
   不可有「可能进历史的文本」。文本 Set 失败但标记已移交时，
   剪贴板落得一堆只有标记的残局，用户感知是「复制失败」，可接受。
3. 不要在失败路径对已移交块做任何「补偿性」操作（再次 Set 同块、
   Lock 改写）：系统可能已把该块发布给监控进程读取。

---

## 附：未决问题清单（需真机验证，勿凭本文档默认通过）

目标环境：Windows 11 ARM64（项目目标 `aarch64-pc-windows-msvc`）。

1. **Win+V 实测**：复制后按 Win+V，确认密码不在历史；有跨设备同步环境时
   确认另一设备收不到。此测同时验证三格式在 Win11 的认读情况——文档只承诺
   到「Some versions of Windows include Cloud Clipboard」（1809+）[S1]。
2. **顺序验证**：本文推荐「标记前置」，Chromium 用「标记后置」；两者在
   Win10 均有报告有效。真机上以推荐顺序验收即可，若验收不过优先考虑换
   Chromium 顺序复测，不要在未验证时混用。
3. **第三方剪贴板管理器**：Ditto 历史上有不认 Exclude 的报告（KeePassXC
   issue [S19]）；CopyQ 9 起认全三格式（同 issue 后续 [S21]）。三格式只
   约束微软监控进程与自律的第三方软件——残余风险靠「自动清除定时器」
   覆盖活剪贴板，但已被不自律管理器捕获的历史副本无能为力。
   是否额外放老式 `Clipboard Viewer Ignore` 格式以扩大覆盖面：
   KeePass 作者指出该格式经 `OleSetClipboard` 路径可能让老版 Office
   剪贴板工具崩溃（其现用裸 `SetClipboardData`）（[S18]）——默认**不放**，
   产品决策后再议。
4. **序列号递增点**：Empty/Set/Close 何时递增、每次事务几次（§5 风险 1）——
   真机上在锁内、外两点各读一次并比差值，用数据敲定后可简化捕获策略
   （但仍保留文本比对闸门）。
5. **OpenClipboard(NULL) 诡异差异**：现行文档称必失败，旧博客称可用；
   本设计已绕开（恒传真实 HWND），仅当将来出现「无窗口后台线程复制」
   需求时才需复议并建消息窗口。
6. **注册格式块的系统释放**：长稳测试观察反复复制后私有内存/句柄是否
   增长，间接验证 §8 风险 1 的惯例成立。
7. **空密码/极长文本**：长度 0 的文本不做复制（直接拒绝）；超长文本
   `GlobalAlloc` 可能失败，按失败路径整体中止，不截断写入。
8. **seq 返回 0 的场景**：目标机权限正常时 seq 应非恒 0；若恒 0，
   定位 window station 权限问题，不靠猜测绕行。

### 来源清单

- [S1] Microsoft Learn, Clipboard Formats（Cloud Clipboard and Clipboard History
  Formats 一节）: https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats
- [S2] 同上：注册格式同名只注册一次、两应用同值；私有/GDI 对象区段的释放差异。
- [S3] SetClipboardData: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setclipboarddata
- [S4] RegisterClipboardFormatA/W: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerclipboardformata
  （W 版： …/nf-winuser-registerclipboardformatw）
- [S5] OpenClipboard: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-openclipboard
- [S6] EmptyClipboard / CloseClipboard:
  https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-emptyclipboard
  · https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-closeclipboard
- [S7] GetClipboardSequenceNumber: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboardsequencenumber
- [S8] GlobalAlloc / GlobalLock:
  https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-globalalloc
  · https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-globallock
- [S9] GlobalUnlock（返回 0 双含义）:
  https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-globalunlock
- [S10] Clipboard Operations（时序、格式化顺序、清空释放表）与 Using the Clipboard
  （序列号轮询提示）: https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-operations
  · https://learn.microsoft.com/en-us/windows/win32/dataxchg/using-the-clipboard
- [S11] Stack Overflow「How can I copy something … without it showing up in the
  history?」（Delphi 示例：三标记 DWORD 1/0/0 + 同一 Open 会话本文 §3 引文与评论纠正）:
  https://stackoverflow.com/questions/79612431/how-can-i-copy-something-to-the-clipboard-without-it-showing-up-in-the-history
- [S12] Stack Overflow「Bypass Clipboard History…」（GMEM_ZEROINIT 放 DWORD 0 的流行写法）:
  https://stackoverflow.com/questions/53190273/bypass-clipboard-history-in-the-windows-10-october-2018-update
- [S14] Chromium ui/base/clipboard/clipboard_win.cc（ScopedClipboard 5×5ms 重试、
  CreateGlobalData、WriteData、WriteConfidentialDataForPassword、WriteToClipboard
  失败释放）: https://raw.githubusercontent.com/chromium/chromium/main/ui/base/clipboard/clipboard_win.cc
- [S15] Chromium ui/base/clipboard/clipboard_format_type_win.cc（注册缓存与失败
  CHECK、CanIncludeInClipboardHistory / CanUploadToCloudClipboard 注册）:
  https://raw.githubusercontent.com/chromium/chromium/main/ui/base/clipboard/clipboard_format_type_win.cc
- [S16] KeePassXC src/gui/Clipboard.cpp（Win 分支三标记行为、清除前文本比对）:
  https://raw.githubusercontent.com/keepassxreboot/keepassxc/develop/src/gui/Clipboard.cpp
- [S17] Signal Desktop ts/main/clipboardMain.main.ts（仅见 Electron writeText，
  未见三标记设置）: https://github.com/signalapp/Signal-Desktop/blob/main/ts/main/clipboardMain.main.ts
- [S18] KeePass SourceForge Patch #120 讨论（Dominik Reichl：三格式齐放为旧版
  Windows 兼容；Clipboard Viewer Ignore 不走 OleSetClipboard）:
  https://sourceforge.net/p/keepass/patches/120
- [S19] KeePassXC Issue #7127（Ditto 不认 Exclude 的报告；维护者澄清三标记引入版本）:
  https://github.com/keepassxreboot/keepassxc/issues/7127
- [S20] CopyQ 安全文档（四标记跳过逻辑）: https://copyq.readthedocs.io/en/latest/security.html
- [S21] CopyQ Issue #2679 / Commit（多格式机密识别，9.0 起验证有效）:
  https://github.com/hluk/CopyQ/issues/2679
- [S22] The Old New Thing, How ownership of clipboard is tracked in Win32
  （owner 只在 Empty 转移、NULL opener 特殊路径）:
  https://devblogs.microsoft.com/oldnewthing/20210526-00?p=105252
- [S23] The Old New Thing, …（序列号比对做缓存失效的示例）:
  https://devblogs.microsoft.com/oldnewthing/20110919-00?p=9613
- [S24] SDL_windowsclipboard.c（锁内 Set 后读序列号、Close）:
  https://github.com/google/filament/blob/main/third_party/libsdl2/src/video/windows/SDL_windowsclipboard.c
- [S25] golang-design/clipboard clipboard_windows.go（10ms 轮询重试至 5s；
  Close 后读序列号）: https://github.com/golang-design/clipboard/blob/main/clipboard_windows.go
- [S26] Microsoft PowerToys ClipboardHelper.cs（重试 10×100ms）:
  https://github.com/microsoft/PowerToys/blob/main/src/modules/launcher/Plugins/Microsoft.PowerToys.Run.Plugin.Calculator/ClipboardHelper.cs
- [S27] Microsoft Q&A（OpenClipboard 0x800401D0 瞬态失败与短延迟重试建议）:
  https://learn.microsoft.com/en-us/answers/questions/1695747/occasional-system-exception-openclipboard-failed-e
- [S28] Standard Clipboard Formats（CF_UNICODETEXT = 13）:
  https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats
- [S29] GlobalFree（成功 NULL、失败返回原句柄）:
  https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-globalfree
- 本地：windows-sys 0.59.0 源码行号见 §7 表格；本项目
  `crates/passgen-windows/Cargo.toml` feature 列表见 §7 注。
