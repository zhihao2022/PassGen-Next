# v0.2.0 Android 安全静态审查（第二批 R2）

- 审查对象：提交 `9b607ec`（`git rev-parse HEAD` 核对一致）
- 审查方式：只读静态审查，未构建、未运行模拟器；唯一新建文件为本文档
- 范围：`AndroidManifest.xml`、备份/数据提取规则、`themes.xml`、`ClipboardGuard.kt`、
  `MainActivity.kt`、`SECURITY.md` Android 章节；CI 权限门禁作为零权限结论的证据一并核对
- 行号缩写：`MAN`=`android-app/app/src/main/AndroidManifest.xml`；
  `CG`=`.../passgennext/ClipboardGuard.kt`；`MA`=`.../passgennext/MainActivity.kt`；
  `SEC`=`SECURITY.md`；`BG`=`res/xml/backup_rules.xml`；`DER`=`res/xml/data_extraction_rules.xml`

## 总体结论

核心声明（零权限、禁止备份、`FLAG_SECURE`、敏感剪贴板标记、哈希归属确认、读不到不清除、
后台延迟重试）与代码基本一致，**未发现高/严重问题**。发现 1 项中等问题（旋转等配置变更销毁后
剪贴板定时清除静默失效且披露未点名）和若干低/信息项。

| 编号 | 严重度 | 问题 | 位置 |
| --- | --- | --- | --- |
| R2-01 | 中 | 旋转等配置变更销毁 Activity 时取消剪贴板定时清除，配置变更后密码无限滞留；`SECURITY.md` 只以“进程退出”框架表述 | `MA:149-157`、`CG:321-330`、`SEC:74` |
| R2-02 | 低 | `copySensitive` 在新内容写入成功前先取消旧待清除任务；新写入失败时旧密码失去定时清除 | `CG:187` vs `CG:220-227` |
| R2-03 | 低 | `onResume` 同步补做清除且读不到即永久丢弃任务；此时窗口焦点未必就绪，一次失败即失去自动清除机会（安全侧无误清，仅失效） | `CG:299-310`、`CG:356-360` |
| R2-04 | 低 | 生成路径字节数组清零不在 `finally`，`String/CharArray` 转换抛异常时字节副本不清零 | `MA:589-592` |
| R2-05 | 低 | CI 只对最终 APK 门禁权限，未门禁合并后导出的组件集合/`debuggable`（现状无依赖注入，属纵深缺口） | `.github/workflows/android.yml:150-162`、`release.yml:411-416` |
| R2-06 | 信息 | `removeCallbacksAndMessages(token)` 对 `postDelayed` 消息实际不按 token 匹配，注释高估 token 隔离作用（靠 Runnable+nonce 已足够） | `CG:138`、`CG:427-430` |
| R2-07 | 信息 | 切后台仅隐藏显示、不擦主副本；`SECURITY.md` 未明说，读者可能误读为后台即擦除 | `MA:125-139`、`SEC:70` |
| R2-08 | 信息 | 备份规则仅以 `root/.` 排除，未枚举 `external` 等域（当前无任何落盘，实际覆盖） | `BG:4`、`DER:5,8` |
| R2-09 | 信息 | 无仪器断言验证 `EXTRA_IS_SENSITIVE` 经 Binder 后仍在系统剪贴板描述中 | `CG:210-214`；测试 `PassGenInstrumentation.kt:855-936` |
| R2-10 | 信息 | `SECURITY.md` 两处措辞偏保守（授权捕获、IME 副本），方向安全，可选收紧 | `SEC:50`、`SEC:70-71`、`SEC:76` |

---

## 逐项核查（对应审查重点 1–7）

### 1) 零权限是否属实 — 属实，且最终 APK 有门禁

- 源清单 `MAN:1-27` 无任何 `uses-permission`（全文仅 `MAN:4` 注释提及），只有一个
  `<application>` 和唯一 Activity（`MAN:15-23`）。
- 合并后清单风险现状可控：`android-app/app/build.gradle.kts:115-118` 无任何
  `implementation` 依赖，仅 `testImplementation(libs.junit)`；`gradle/libs.versions.toml:9-10`
  仅 JUnit。无 AndroidX/三方库的 manifest 合并注入面。
- CI 三层对**最终 APK**（即合并后清单）校验，非仅查源码：
  - `android.yml:154-162`：对 `release/*.apk` 逐个 `aapt2 dump permissions | grep -q uses-permission`，命中即失败；
  - `release.yml:411-416`：正式发布流水线 `grep -q '^uses-permission'`，命中退出 1；
  - `scripts/android-verify.sh:169-173`：检查 `android\.permission\.`（口径最宽，含 `ACCESS_NETWORK_STATE`）。
  三者均能覆盖 `uses-permission-sdk-23` 类变体（前缀匹配）。`SEC:68`“发布构建以 aapt2 校验为空为门禁”准确。
- 唯一缺口见 R2-05（组件/debuggable 未门禁），不影响当前零权限事实。

### 2) exported 与禁止备份 — 属实（双规则写法正确）

- **exported**：仅 `MainActivity` 以 `exported=true`（`MAN:17`），且只带 `MAIN/LAUNCHER`
  intent-filter（`MAN:19-22`），为 targetSdk 必须声明的启动入口。清单中无
  `service/receiver/provider`，`MainActivity.onCreate` 不读取 Intent extras，无深链面；
  任意应用可拉起该 Activity 本身（启动器必然要求），但不构成数据面。
- **allowBackup=false**（`MAN:7`）+ API<31 的 `fullBackupContent`（`MAN:9` → `BG:3-5`
  `<exclude domain="root" path="."/>`）+ API31+ 的 `dataExtractionRules`（`MAN:8` →
  `DER:4-9`，`<cloud-backup>` 与 `<device-transfer>` 均排除 `root/.`）。
  - 关键点核对：仅 `allowBackup=false` 不能阻止 API31+ 的设备迁移（D2D），本清单显式写了
    `<device-transfer>` 排除，双保险成立；
  - API31+ 上 `fullBackupContent` 被忽略但无害，API<31 上 `dataExtractionRules` 被忽略但无害，
    两规则并存是正确写法；
  - `SEC:69` 表述准确，但注意其边界也已如实写明：只防系统备份通道，不防 root 直读文件系统。
- 形式完备性见 R2-08：规则未逐域枚举（`external`/`device_root` 等）。当前代码不落任何文件
  （无 SharedPreferences/文件写入，密码与待清除哈希仅内存），实际覆盖成立；未来新增外部存储时须复核。

### 3) FLAG_SECURE 生命周期 — 覆盖完整，含最近任务缩略图

- `MA:112` 在 `onCreate` 中于 `setContentView`（`MA:116`）**之前** `window.addFlags(FLAG_SECURE)`，
  窗口自首帧起即受保护；Activity 重建（新窗口）时同样先置标志。全文无 `removeFlags`。
- 窗口级标志的语义决定：普通截屏/录屏看不到内容，最近任务界面（含明文时的系统快照）为黑屏，
  `SEC:70`“阻止含明文的窗口缩略图留在最近任务界面”成立。`themes.xml:6` 仅平台 DayNight
  父主题，无覆盖窗口安全属性的样式，代码标志为唯一且充分的来源。
- 双保险：`MA:129-139` 在 `onPause` 同步切回隐藏（勾选取消+圆点串），即使个别厂商缩略图在
  pause 前后取帧，`FLAG_SECURE` 黑屏兜底。时序上隐藏与快照的竞态被标志消除，无缺口。
- 密码本身不在 IME 窗口内（见第 4 点），Spinner 下拉等弹出窗不承载密码，不构成绕过面。

### 4) 自动填充/选择/输入法 — 无进入路径；API 等级守卫无遗漏

- 密码显示控件是普通 `TextView`（`MA:294`，非 `EditText`），不可编辑、无 InputConnection；
  `setTextIsSelectable(false)`（`MA:299`）禁用长按选择/选择工具栏。`TextView` 默认
  不可聚焦，不会被点选获得输入焦点，IME 不会为其拉起。
- 自动填充：`MA:308` 对密码控件、`MA:269` 对（仅输数字的）长度编辑框调 `disableAutofill`；
  `MA:384-390` 守卫为 `>= Build.VERSION_CODES.O`（API 26）。`setImportantForAutofill` 与
  `setAutofillHints(null)` 均为 API 26 提供，**本应用 minSdk=29（`build.gradle.kts:38`）时
  恒真**，不存在“漏 API29 分支”问题——反而在 API29 上更无条件执行。无关的 Q/R 分支守卫
  （如 `MA:204-216` 的 insets 处理）是版本差异真实的 API，不可类推为此处遗漏。
- 残余面仅一条且已披露：`IMPORTANT_FOR_AUTOFILL_NO` 只约束自动填充框架，阻止不了无障碍服务
  读取节点文本（`SEC:49` 已列为不防御项）。
- 建议（信息级）：显式 `passwordView.isFocusable=false` / `isFocusableInTouchMode=false`
  作为不依赖 `TextView` 默认值的自证，成本一行。

### 5) ClipboardGuard — 主体正确，三处边际问题

**敏感标记设置方式（通过）**：`CG:209-214` 以固定标签 `PassGen-Next`（不含密码）建
`ClipData.newPlainText`，`Build.VERSION.SDK_INT >= Q`（API 29 = minSdk）时把
`EXTRA_IS_SENSITIVE=true` 写入描述 extras。采用新 `PersistableBundle` 赋值
`description.extras = ...` 走 `ClipDescription.setExtras`，与官方写法等价成立。
`SEC:71` 将其定性为“声明非强制”、范围含预览/历史/云同步、最终取决于系统与厂商，表述准确。
不足见 R2-09（无运行时断言）。

**nonce + 哈希归属（通过，含一条注释级瑕疵）**：
- 任务仅存 nonce（`UUID.randomUUID`，`CG:229`）、密码 UTF-8 的 SHA-256 十六进制
  （`CG:192-198`，字节算完在 `finally` 填零）、复制时刻与状态回调引用（`CG:131-143`），
  无明文字段；`SEC:72`“只保存哈希与随机标记”属实。`ClipboardGuardMath.shouldClear`
  （`CG:101-111`）null 返回 false 且字节副本在 `finally` 清零。
- 到期回调先核 nonce（`CG:243-247`：当前任务 nonce 不等于自身则退出），与哈希比对
  （`CG:363`）构成双重归属确认。
- 瑕疵（R2-06，信息）：`CG:138` 的 `token` 即 nonce 字符串，但 `postDelayed` 投递的
  Message 的 `obj` 为 null，`removeCallbacksAndMessages(token)`（`CG:429`）并不能按 token
  取消这类消息；`CG:127-129` 注释高估了 token 的隔离作用。实际防线是
  `removeCallbacks(runnable)`（`CG:428`）+ nonce 检查，结论不受影响，但注释会误导后续重构
  （若有人删掉 Runnable 取消只留 token，将失效）。

**连续复制取消（通过，失败路径有 R2-02）**：`CG:187` 先取消旧任务再写新内容（主线程串行，
中间无穿插点），旧定时器不可能在后来误清新内容；仪器测试 `itemConsecutiveCopy`
（`PassGenInstrumentation.kt:1113-1163`）覆盖此场景。

**后台延迟（通过，时机有 R2-03）**：`onPause` 仅置 `foreground=false`（`CG:287-289`）；
到期回调在后台触发时 `attemptClear` 在读剪贴板前返回、保留任务（`CG:350-353`）；
`onResume` 在已到期时补做一次（`CG:299-310`）。无 Service/Timer/后台线程（全文检索无命中，
`SEC:73` 属实）。

**读不到即不清除（通过）**：前台读取返回 null（空剪贴板/无文本项/异常，`CG:387-407`）时
`CG:356-360` 丢弃任务并提示手动清除，不盲目清除、不无限重试；哈希不匹配（已被替换）时
`CG:374-378` 绝不清当前内容。与 `SEC:72` 完全一致。

**竞态披露与代码一致（通过）**：读（`CG:355`）→ 算哈希（`CG:363`）→ 清除（`CG:367`）三步无
原子 API，窗口内被他进程替换可能误清，替换在读取前则哈希不等不清。`CG:20-26` 与 `SEC:75`
措辞一致且如实（后果为误清而非泄密）。

**Handler 泄漏与 `removeCallbacksAndMessages(null)` 作用范围（通过，系预期确认项）**：
- `CG:155` 为 `Handler(Looper.getMainLooper())` 且是本实例私有的 `val`；本类只向它投递
  `scheduleTask` 的回调（`CG:444`）。
- `MA:149-158` 的 `onDestroy` 先于 `super.onDestroy()` 调 `clipboardGuard.onDestroy()`；
  `CG:321-330` 置 `destroyed=true`、以 null 令牌取消**本 Handler 的全部消息**后丢弃任务。
  null 的作用域止于该 Handler 实例本身，不触及任何其他 Handler/Looper 消息——在此无副作用，
  因为调用方不共用该 Handler，同时亦无漏取消（全部到期回调都在其上）。
- 销毁后回调已取消：主线程串行保证 `onDestroy` 与已投递回调不并发执行，执行中的
  `attemptClear` 之后不存在残留消息；`destroyed` 标志再封堵 `copySensitive`/`onResume`/
  `attemptClear` 的后续入口（`CG:178`、`CG:300`、`CG:347`）。
- 是否延长 Activity 生命周期：Guard 只持 `applicationContext`（`CG:150`）；待清除任务的
  `onStatus` 捕获 Activity，但消息在销毁时被全量移除，持有窗口 ≤ 60 秒且不跨销毁残留，非泄漏。

### 6) 配置变更/销毁/后台的敏感状态清理 — 主线完整，两处边际

通过项：
- 擦除时机：参数变更即调 `invalidatePasswordAfterParamChange`（`MA:629-636`，复选框
  `MA:482-492`、长度终值 `MA:408-411/425-428/461`）→ `wipePassword`（`MA:638-644`
  数组填零并置 null）+ 显示回空 + 复制禁用。生成覆盖在 `MA:591-592`（新写入前先擦旧）。
- 显示态回隐藏：生成强制隐藏（`MA:594`）、`onPause`（`MA:129-133`）、参数变更、生成失败
  （`MA:583-585`）。
- 副本清零：显示副本 `MA:655-660`、复制副本 `MA:610-622` 均 `try/finally` 填零；
  Guard 内哈希字节 `CG:196-198`、比对字节 `CG:108-110` 均在 `finally` 清零。
- 销毁：`MA:149-153` 先擦主副本再把 `TextView` 文本替换为空串（内部 String 引用丢弃，
  副本待 GC，见第 7 点披露）；不重写 `onSaveInstanceState` 且清单未声明 `configChanges`
  （`MAN:15-23`），框架自动保存的视图状态中 `TextView` 默认 `freezesText=false`，
  不含明文，`EditText` 仅长度数字。
- 生命周期转发完整：`MA:125-147` 与 Guard 三方法一一对应，无漏转发。

问题项：
- **R2-01（中）**：旋转重建触发旧 Activity 的 `onDestroy` → `CG:321-330` 取消待清除任务且不清除
  剪贴板；进程未退出、剪贴板中的密码却无限滞留（直到被覆盖/手动清除），新实例状态仅“就绪”
  （`MA:120-122`），无任何续期待清除提示。`SEC:74` 以“进程退出”领起、举例为系统回收/划掉，
  未点名旋转这类高频普通销毁，用户读后可能误以为旋转后定时仍在。`MA:161-163` 对重建的注释
  也只谈密码为空状态，未谈剪贴板定时丢失。
  - 最小修复（二选一）：① 披露修复——`SEC:74` 与用户须知（`SEC:87-88`）增一句“旋转等配置
    变更同样会取消定时清除，请在旋转前等待清除或手动清除”；② 代码修复——让 Guard 跨重建存活
    （如保留实例并在新实例重绑状态回调、仅在 `isFinishing` 时真销毁；注意 `PendingTask.onStatus`
    捕获旧 Activity，须重绑且重置 `destroyed` 标志），成本高于改披露，建议先①。
- **R2-02（低）**：旧任务取消点（`CG:187`）先于 `setPrimaryClip` 成功点（`CG:221`）。
  若写入抛异常（`CG:222-227`）或系统服务缺失（`CG:201-204`），剪贴板仍是上一次的旧密码，
  其定时清除却已被取消且不恢复，用户仅见泛化失败文案。另 `String(text)` 等（`CG:191`）在
  取消之后才执行，该处异常亦使旧任务丢失。
  - 最小修复：把 `discardTask(oldTask)` 移到 `setPrimaryClip` 成功之后（主线程串行，无穿插风险），
    哈希计算亦可相应前移。
- **R2-04（低）**：`MA:589-590` 的 `Arrays.fill(bytes,0)` 不在 `finally`；`String(bytes,UTF_8)`
  或 `toCharArray()` 抛异常时该字节数组副本未清零（异常路径概率极低，且为内存副本待 GC，
  但与本项目“finally 清零”的其余写法不一致）。
  - 最小修复：`val chars = try { String(...).toCharArray() } finally { Arrays.fill(bytes, 0) }`。
- 另观察（信息）：滑动拖动期暂存值不失效旧密码（`MA:403-410`，松手才提交）；`onPause` 把
  `sliderTracking` 置 false（`MA:127`）却不提交也不回退滑块，拖动被切后台打断时控件位置与
  已提交参数可能不一致（仅一致性问题，无泄密面）。最小修复：`onPause` 将进度回退到
  `currentLength-MIN_LENGTH` 或按终值提交失效。

### 7) SECURITY.md 披露准确性 — 准确为底，两处可补、两处偏保守

准确（逐条对码验证）：
- `SEC:72` 哈希归属、读不到不清除不无限重试并提示手动清除 ↔ `CG:345-378`；
- `SEC:73` 后台不读不清、保留任务、`onResume` 补一次、不启动服务/后台线程绕过 ↔ `CG:287-310`；
- `SEC:74` 销毁时取消任务、不强行清剪贴板、进程到期前退出则滞留至覆盖/手动清除 ↔
  `CG:321-330`（唯旋转场景见 R2-01）；
- `SEC:75` 读后清除竞态、替换在读取前不误清、后果为误清非泄密 ↔ `CG:20-26,355-367`；
- `SEC:76` JVM 不可变 String 不可擦、只能丢引用+清字节副本、`TextView` 内部持 String 副本 ↔
  `MA:655-660` 的应用层清零与框架内部副本并存，属实；
- `SEC:71` 敏感标记为声明、非加密非访问控制 ↔ `CG:37-43` 注释口径一致；
- `SEC:70` 的 `FLAG_SECURE` 与后台自动隐藏 ↔ `MA:112,129-133`。

应补（信息/低）：
- 后台仅隐藏不擦主副本（R2-07）：`SEC:70` 写了“切后台自动切回隐藏”，未言明 `passwordChars`
  在后台仍留在进程内存、回前台后仍可（隐藏状态下）直接复制，返回前也无需重新生成。
  这与“明确不防御”的本地内存读取口径并不冲突，只是边界表述可更精确。
  最小修复：`SEC:70` 或用户须知补半句“后台仅隐藏显示，密码副本仍在内存直至失效/销毁”。
- 旋转销毁取消定时清除（R2-01），同上。

偏保守（信息，不削弱安全，可选修订）：
- `SEC:50`/`SEC:70` 称授权捕获“仍可获取画面”：普通 `FLAG_SECURE` 目的即让 MediaProjection
  等普通捕获路径黑屏，被用户授权的普通捕获应用通常**拿不到**该窗口像素，能绕过的实际是
  root/系统级工具。现措辞是高估风险方向，安全上无害；可收紧为“普通授权捕获亦被黑屏，root/系统级不在保护内”。
- `SEC:76` 称输入法持有副本：本应用密码从不进入 IME（第 4 点），IME 副本仅在用户把密码
  粘贴进他处输入框后才可能成立；系统剪贴板服务的副本表述属实。现表述为泛化警告，可选限定语境。

---

## 建议修复顺序

1. R2-01：先补 `SECURITY.md` 旋转披露（零代码风险）；保留 Guard 跨重建为后续可选增强。
2. R2-02：将旧任务取消移至写入成功后（一行移动）。
3. R2-04：生成路径改为 `try/finally` 清零字节数组。
4. R2-03（可选）：将 `onResume` 的补清推迟到窗口获得焦点时（`onWindowFocusChanged`）或
   经 Handler 再投递一次，避免焦点未就绪时一次读空即永久丢弃任务。
5. R2-05：CI 增加对最终 APK 的 `aapt2 dump xmltree` 检查（导出组件仅 `.MainActivity`、
   `allowBackup=false`、无 `debuggable:true`），统一权限匹配口径为 `android\.permission\.`。
6. R2-06/R2-09：修正 token 注释口径；仪器测试在复制后、到期前断言
   `primaryClip.description.extras.getBoolean(EXTRA_IS_SENSITIVE)==true`。
7. R2-07/R2-08/R2-10：文档措辞类小修（后台保留副本、备份域枚举、捕获/IME 表述收紧），可随下个版本一并处理。

> 说明：本报告不改变任何源码；行号均以提交 `9b607ec` 的工作区文件为准。
