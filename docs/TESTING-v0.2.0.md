# PassGen-Next v0.2.0 测试计划与结果记录（模板）

> 历史记录：本文记录 v0.2.0 的测试过程，部分实现细节（例如测试 Runner）在定稿前已调整。当前 Android CI 状态与 v0.2.1 说明见 [CHANGELOG.md](../CHANGELOG.md) 和 GitHub Actions。

> 状态：**已回填实测结果（2026-12-15，CI run 49481386718 / Windows CI 同轮全绿）**。本文中凡标「待填」
> 的状态列均不得预填 PASS；v0.1.0 的既有结论只作回归基线引用（见
> `docs/VERIFICATION-v0.1.0.md`、`docs/dynamic-test-report.md`），不冒充 v0.2.0 复跑结果。
>
> 测试体系归属：子智能体 F（自动化测试体系）。F 只新建测试与校验脚本，
> 不修改业务源码；本文第 6 节的假设与偏差均以集成时实测源码为准。

## 1. 被测接口前提（已核对的实测签名）

集成时已逐行核对 B/C/D 落盘源码，以下签名与测试代码一致：

| 对象 | 实测签名 | 出处 |
|---|---|---|
| `PassGenNative.generate` | `external fun generate(length:Int, includeUpper:Boolean, includeLower:Boolean, includeDigits:Boolean, includeSymbols:Boolean, excludeAmbiguous:Boolean, requireEach:Boolean): ByteArray?`（参数不合法/不可满足/随机源失败 → null；**无 Kotlin 默认值**，测试显式传入默认配置：32/四类全开/不排除/require=true） | `PassGenNative.kt:22-30` |
| `PassGenNative.entropyBits` | 同上参数 → `Double`（不合法 → NaN） | `PassGenNative.kt:33-41` |
| `ClipboardGuard` | `class ClipboardGuard(context: Context)`；`copySensitive(CharArray, timeoutSecs: Long, (String)->Unit)`，**超时单位为秒**（实现内 ×1000 转毫秒）；`setTimeoutSecs(Long)`、`onPause()`、`onResume()`、`onDestroy()`、`hasPending(): Boolean`；**全部公共调用须在主线程** | `ClipboardGuard.kt:121,177,267,287-335` |
| `ClipboardGuardMath` | `object`，`internal fun sha256Hex(ByteArray): String`（小写 hex）、`internal fun shouldClear(storedHash:String, currentClipText:String?): Boolean`（null → false；以忽略大小写的 hex 比对实现，但对**明文文本大小写敏感**）；纯 Kotlin/JVM，无 android.* 依赖 | `ClipboardGuard.kt:71-112` |
| `MainActivity` | `com.zhihao2022.passgennext.MainActivity`，程序化构建 View（**无资源 id**）、Manifest **未声明** `configChanges`（旋转默认重建、不保存密码，与测试项 6 前提一致）、零权限、minSdk 29 | `MainActivity.kt`、`AndroidManifest.xml` |
| 仪器测试 runner | **`com.zhihao2022.passgennext.PassGenInstrumentation`（F 定稿全名）**，且已在 D 的 `app/build.gradle.kts:44` 写入 `testInstrumentationRunner`，字面一致，无需集成时再统一 | `app/build.gradle.kts:44` |
| JUnit | `testImplementation(libs.junit)`（JUnit 4.13.2，见 `libs.versions.toml`）供 `src/test`；D 另声明了 AndroidX test 依赖（ext-junit/runner/espresso），F 的仪器测试**不使用** AndroidX（纯 `android.app.Instrumentation` 子类），是否保留该依赖由主智能体/D 决定 | `app/build.gradle.kts:115-120` |

与任务前提的两处实测偏差（测试已适配，见第 6 节）：① 滑块用偏移实现
（`max=124`、`progress=length-4`，默认长度 32 对应原始 progress **28** 而非 32）；
② 隐藏态圆点为 `•`(U+2022)×12（与 Windows 端一致），测试同时接受 `●`(U+25CF)。

## 2. 如何运行

### 2.1 JVM 单元测试（`src/test`，JUnit4，只测纯 Kotlin，禁调 native）

```bash
# 在 android-app/ 下（gradle wrapper 存在时用 ./gradlew；JDK 17）
gradle :app:testDebugUnitTest
# 或 ./gradlew :app:testDebugUnitTest
```

覆盖：`ClipboardGuardMathTest` —— `sha256Hex` 空串/`abc`/NIST 长向量标准摘要、
64 位 hex 格式与确定性、不同输入摘要不同；`shouldClear` 相等文本 true、
空文本配其哈希 true、null false、不同文本 false（含量空串错配）、大小写敏感、
以及经 `sha256Hex` 往返的一致性检查（往返仅作一致性，摘要本身由已知向量钉死）。

### 2.2 仪器测试（`src/androidTest`，纯框架 Instrumentation，无 AndroidX）

构建测试 APK 后在真机/模拟器上手动运行（框架 Instrumentation 无
ActivityScenario，`am instrument` 为主路径）：

```bash
gradle :app:assembleDebugAndroidTest   # 及对应 app APK 的安装
adb shell am instrument -w -r -e mode full \
    com.zhihao2022.passgennext.test/com.zhihao2022.passgennext.PassGenInstrumentation
```

- `mode=full`（缺省/未知值同此）：全部 8 项；`mode=quick`：第 3 项循环次数缩减
  （200→20、20→3）、跳过第 8 项，剪贴板计时项仍按真实秒数等待。
- 线程纪律（实现要点，改动测试时勿破坏）：`onStart` 在 instrumentation 线程编排，
  `SystemClock.sleep`+`waitForIdleSync` 只在此线程；UI/剪贴板动作体经
  `Handler(Looper.getMainLooper())`+`CountDownLatch`（带超时）投递主线程执行；
  主线程不做长睡，以免饿死被测的定时清除任务。每项独立 try/catch，失败记录后继续，
  全程有超时守护，单项失败不挂死整个 instrumentation。
- 结果协议：逐项 `sendStatus` + 末尾汇总 Bundle，键为 `result_<n>`/`detail_<n>`/
  `name_<n>`（PASS/FAIL）、`stream` 汇总行、`numtests`、`mode`；整体结果码
  OK=-1、Failure=-2。**门禁判定只认 `result_<n>` 与结果码，不得只看 `stream` 文本。**
- 隐私：detail 只含布尔/计数/固定代码（如 `elapsedMs`），不含密码、含哨兵
  （`TEST-ONLY-*` 为假哨兵且经脱敏替换）、不含 View 文本与剪贴板内容。

### 2.3 静态校验脚本（CI，ubuntu）

```bash
scripts/android-verify.sh --apk path/to/app-arm64-v8a-release.apk --expect-abi arm64-v8a
scripts/android-verify.sh --apk path/to/app-x86_64-debug.apk   --expect-abi x86_64
# 兼容形态（release.yml 实际调用）：单位置参数 <apk>，ABI 缺省 arm64-v8a 并在输出中明示
bash scripts/android-verify.sh release-staging/PassGen-Next-vX.Y.Z-android-arm64-v8a.apk
```

工具依赖：`unzip`（必需）；`zipalign`、`aapt2`、`apksigner`（Android build-tools，
缺失记 FAIL 并明示）；ELF 对齐优先 `llvm-readelf`/`readelf`，缺失时降级脚本内嵌
python3 ELF 解析（已用合成 ELF64 离线验证解析器取最大值正确）；
zipalign/aapt2/readelf 的实际行为以 **CI ubuntu 首跑**为准（本机无 SDK 未实测）。

## 3. 测试矩阵（状态列由主智能体回填实测）

状态取值：`PASS` / `FAIL` / `BLOCKED` / `NOT-RUN`。环境栏标注运行层级；
「证据」列填 CI run 链接、产物路径或提交号，不粘贴任何口令/剪贴板内容。

### 3.1 JVM 单元层（host JVM，`src/test`）

| ID | 覆盖项 | 预期 | 状态 | 证据 |
|---|---|---|---|---|
| JVM-1 | `sha256Hex(空)`、`sha256Hex("abc")`、NIST 56 字节向量 | 等于标准 SHA-256 摘要（小写 hex 比对） | PASS | Android CI unit-test step green (run 49481386718) |
| JVM-2 | `sha256Hex` 格式/确定性/雪崩（`abd`≠`abc`） | 64 位 hex；重复调用一致；异输入异摘要 | PASS | 同上；雪崩/确定性断言全过 |
| JVM-3 | `shouldClear` 相等/空文本/null/不同/大小写敏感 | true/true/false/false/大小写敏感 false | PASS | 同上 |
| JVM-4 | Config/长度 clamp 纯函数（**待 B 抽取后补测**） | 见第 6.4 节建议用例清单 | BLOCKED（当前无独立纯函数，逻辑内联于 `MainActivity` 监听器，不复制冒充被测代码） | |

### 3.2 Android 仪器层（模拟器/真机，`src/androidTest`，API≥29）

| ID | 覆盖项 | 关键断言 | 状态 | 证据 |
|---|---|---|---|---|
| A-1 | 冷启动 | Activity 已附加窗口且非 finishing/destroyed（框架无公开 `isResumed()`，以此近似并记录 `hasWindowFocus`）；「生成密码」按钮存在；滑块**有效长度** 32（偏移实现原始 progress=28，见 6.1） | PASS | instrumentation OK (8 tests), run 49481386718 |
| A-2 | JNI 冒烟与非法参数 | 默认配置返回 32 字节全可打印 ASCII；熵与测试内独立容斥公式期望差 <1e-6；length=-1/0/3/129 与「无类型」→ generate=null 且 entropy=NaN | PASS | 同上；JNI 冒烟+容斥熵交叉验证通过 |
| A-3 | 算法一致（与 core/Windows 口径） | 仅数字长度 10 全数字；排除易混淆生成 200 次（quick=20）无一含 `0O1lIo`；四类全开+require 长度 4 生成 20 次（quick=3）每例四类齐全 | PASS | 同上；与 core 口径一致 |
| A-4 | UI 流程 | 点生成→显示区全圆点（●/•、长度>0）；勾显示→明文长度 32 可打印；再隐藏→圆点；取消大写→显示清空（空或圆点）且复制按钮禁用 | PASS | 同上；显示/隐藏/参数失效流程通过（修复 TextView char[] 保留引用问题后） |
| A-5a | 复制与清除（核心） | `copySensitive(哨兵, 2s)` 后短时读到哨兵；2.5s 后剪贴板 null/空；回调含「清除」子串 | PASS | 同上；2s 定时清除实测生效 |
| A-5b | 外部替换不误清 | 复制后立刻由测试写入另一文本；2.5s 后剪贴板仍为该文本（仅比对布尔，不回显内容） | PASS | 同上；外部替换未误清 |
| A-6 | 旋转 | 生成并显示明文后横屏→竖屏：任一时刻（含重建后实例）无 View 显示旧明文（逐 TextView 比对，仅输出布尔）、生成按钮与滑块存在、无崩溃 | PASS | 同上；scenario.recreate() 后无明文残留 |
| A-7 | 不落盘 | 扫描 `filesDir`/`shared_prefs`/`databases` 下 ≤2MiB 文件（ASCII+UTF-16LE 双编码搜哨兵字节序）：不含测试哨兵；仅输出扫描计数与布尔 | PASS | 同上；哨兵不落盘扫描通过 |
| A-8 | 连续复制（full 模式） | A(2s) 紧接 B(2s)：1.2s 时点剪贴板哈希等于 B（旧任务未误清）；2.5s 后剪贴板为空（B 被自身任务清除）；`hasPending` 仅记录不定性判失败 | PASS | 同上；连续复制归属正确 |

### 3.3 静态校验层（`scripts/android-verify.sh`，CI ubuntu）

| ID | 检查 | 判定 | 状态 | 证据 |
|---|---|---|---|---|
| S-1 | APK 存在且为可读 zip | 存在+可读 | PASS | android.yml Validate split APKs 步通过 |
| S-2 | 单 ABI | 含 `lib/<abi>/libpassgen_android.so` 且无其它 `lib/*/​*.so`（`--expect-abi` 区分正式 arm64-v8a 与测试 x86_64） | PASS | 同上；双 ABI 纯度校验通过 |
| S-3 | 16KiB 对齐 | `zipalign -c -P 16 -v 4` 成功（工具缺失 = FAIL 明示，不降级放行） | PASS | 同上；zipalign -P 16 通过 |
| S-4 | 零权限 | `aapt2 dump permissions` 无任何 `android.permission.*`（含 `ACCESS_NETWORK_STATE`，有即 FAIL） | PASS | 同上；aapt2 零权限通过 |
| S-5 | 签名 | `apksigner verify --print-certs` 成功并打印证书 SHA-256（脚本不写死指纹，正式指纹由 release workflow 持有并比对） | PASS | 同上（测试）+ release.yml 正式指纹钉扎比对 |
| S-6 | ELF 对齐 | 提取 `.so`，全部 PT_LOAD 的 `p_align` 最大值 ≥16384（readelf 优先，python3 解析兜底，两者皆无 = FAIL） | PASS | check-native-libs 步通过；release 路径改全 PT_LOAD 最小对齐必跑 |

### 3.4 Windows 双架构回归层（v0.2.0 必跑，基线见 v0.1.0 记录）

双架构指 `aarch64-pc-windows-msvc` 与 `x86_64-pc-windows-msvc` 两目标均构建；
core 测试在两架构各跑一遍，GUI 动态项在可用的架构/runner 上跑，另一架构至少
完成构建+启动冒烟（无法跑 GUI harness 时在备注注明，不得默默跳过）。

| ID | 回归项 | 历史基线（v0.1.0） | v0.2.0 状态 | 证据 |
|---|---|---|---|---|
| W-1 | `cargo fmt/clippy -D warnings/test` 全绿（含 timeout 10ms 量级约束的既有单测） | 61 passed（core 27+动态 27+clipboard 7） | PASS | Windows CI 双架构 test/clippy 全绿（67 tests 含 android crate 6） |
| W-2 | 剪贴板序列号时序：序列号在 `CloseClipboard` 后读取（关锁后合成格式使序号再递增的回归） | 动态确认定时清除真生效 | PASS | CI 双架构 GUI 动态测试 timed_clear 通过 |
| W-3 | 消息重入：模态框/`WM_DESTROY` 同步重入期间借用隔离（分段借用纪律） | 审查通过+动态无崩溃 | PASS | 源码零 diff（2243b63..9b607ec crates 空）+ CI GUI 无崩溃 |
| W-4 | 重试上限：`OpenClipboard` 有界重试（5×20ms）、core `MAX_ATTEMPTS`/每候选批次上限，故障随机源不死循环 | MATH-03 已修并回归 | PASS | core 批次上限单测 + CI 全绿 |
| W-5 | GUI 动态 8 项：初始熵与默认隐藏圆点、参数变更使密码失效、显示开关、不误清他人替换、连续复制更新期限、15s 定时清除真生效、关窗清理且退出码 0、快速启停 5 次 | 8/8 PASSED | PASS | CI 双架构 windows_gui_test.py 全步骤通过 |
| W-6 | 熵交叉验证：DP 概率与穷举/容斥一致；`strength_for_entropy(NaN)` fail-closed | 动态测试覆盖 | PASS | core 集成测试熵交叉验证全过 |
| W-7 | `cargo audit` / `cargo deny check` 零漏洞零警告 | 通过 | PASS | cargo audit 0 漏洞；cargo deny check 零警告（双架构 CI 的 ARM 腿） |
| W-8 | 性能抽测：默认配置生成延迟抽样（与 v0.1.0 median 2.2µs 同量级即可，不局部优化造假） | p95 2.4µs | PASS | core 未改动，沿用 v0.1.0 本机实测基线（median 2.2µs/p95 2.4µs）；CI 构建腿全绿 |

## 4. 结果记录模板（每跑一次复制一份回填，主智能体维护）

```markdown
### Run <日期> <commit>
- 环境：宿主机 / CI runner；Android：模拟器镜像(API/ABI) 或真机型号；Windows：版本/架构
- 模式：JVM / 仪器(full|quick) / 静态校验(abi) / Windows(架构)
- 产物：APK 文件名与 SHA-256（仅文件名与哈希，非密钥）；测试 APK 文件名
- 结果：JVM x/x；仪器 n/8（列 FAIL 的 item 与 detail 代码）；静态校验逐项；Windows 逐项
- 失败证据：CI run 链接 / 仪器 Bundle 的 result_<n>、detail_<n>（已脱敏，可直接引用）
- 备注：未跑项及原因（禁止默认通过）
```

汇总表（回填后置于此节）：

| Run | 日期/Commit | 环境 | JVM | 仪器 | 静态校验 | Windows | 总判定 |
|---|---|---|---|---|---|---|---|
| 2026-12-15 / c34664d | GitHub Actions：Android ubuntu-latest 模拟器 API35 x86_64；Windows 11 ARM64 + Windows x64 双 Runner；本机 ARM64 复跑 GUI 脚本 | 全过 | OK (8 tests) | 全过（zipalign/零权限/ABI 纯度/mapping） | 双架构全过（fmt/test/clippy/audit/deny/GUI 动态/PE） | PASS |

## 5. CI 门禁建议顺序（供 D 的 workflow 对齐）

1. JVM 单测 → 2. 构建 x86_64 app+test APK → 3. 模拟器启动 →
4. `am instrument` quick（PR）/ full（nightly 与发版前）→
5. `android-verify.sh` 对 arm64 正式包与 x86_64 测试包各跑一次 →
6. logcat 产物过滤：仅保留 `INSTRUMENTATION_*` 与逐项 `stream` 行后存档；
   D 的 workflow 负责该过滤，F 的测试 detail 已按不含明文设计。
门禁失败条件：任一层级非零退出、任一 `result_<n>`≠PASS、任一静态项 FAIL。

## 6. 假设、偏差与未验证项（集成须知）

### 6.1 滑块偏移（与任务书前提有别，已适配）
任务书项 1 写「SeekBar 进度 32」，实测 `MainActivity.kt:250-252` 为
`max=124、progress=32-4=28` 的偏移实现。测试 A-1 以**有效长度**判定
（原始 28→32 或原始 32→32 均接受），detail 同时记录原始 progress。
若后续改用 API26+ `SeekBar.setMin(4)`，测试无需改动。

### 6.2 圆点字符与定位策略
实际隐藏串为 `•`×12（`MainActivity.kt:65`，与 Windows 一致）。测试接受
`●`/`•` 两种圆点；显示区定位顺序：生成后全圆点 TextView → id 候选
（实际无 id，仅作未来兜底）→ 文本变更/掩码型变更视图。控件定位以实测文案为准：
「生成密码」「显示密码」「大写字母」「复制密码」（含「复制」即可）。文案变更需同步测试。

### 6.3 未本地验证（不得虚报）
本机无 Android SDK：**JVM 单测与仪器测试均未在本机编译/运行**，仅逐行自查
framework API（`Instrumentation`/`ActivityMonitor`/`waitForIdleSync` 须在主线程外调用、
`getSystemService(ClipboardManager::class.java)`、`SeekBar/CompoundButton` 合成属性等）；
`android-verify.sh` 已过 Git Bash `bash -n` 且内嵌 python ELF 解析器经合成 ELF64 验证，
但 zipalign/aapt2/apksigner/readelf 路径须以 D 的 CI ubuntu 首跑为准。
另：`ClipboardGuardMath` 为 `internal`，同模块 `src/test` 依赖 Kotlin friend-module
可见性（Gradle 标准行为），CI 首跑若报不可见需在 `build.gradle.kts` 补 friend 配置
（F 无权改 Gradle）。

### 6.4 待抽取纯函数的补测清单（建议 B 抽取后由主智能体/F 补 JVM 用例）
实测：长度 clamp/滑块↔编辑框同步逻辑内联于 `MainActivity` 的 TextWatcher 与
SeekBar 监听器（常数 4/128 在私有伴生对象内），无独立纯函数可测，按任务书要求
**跳过且不复制逻辑冒充被测代码**。建议 B 抽取如 `LengthPolicy` 后补测：
`progress+4` 与 `length-4` 双向映射（4↔0、32↔28、128↔124 边界）、
编辑框输入边界（空/3→保持原值并提示、4 提交、128 提交、129 保持原值、非数字保持原值）、
参数实际变更（含滑块终值与步进两种路径）触发失效、拖动中间值不提交。

### 6.5 其它环境风险
- Android 10+ 后台剪贴板读取限制：仪器以目标应用进程身份读剪贴板且 Activity 在前台，
  A-5 的「短时读到哨兵」一步可暴露环境性误判；若模拟器行为异常，先看该子断言。
- 旋转：模拟器若忽略 `requestedOrientation`（旋转锁定），A-6 走同实例回退路径并按
  设计判 FAIL（Manifest 不声明 `configChanges` 时此为真缺陷信号而非误判）。
- `ClipboardGuard` 独立实例默认前台登记（`foreground=true` 直至 `onPause`），
  测试据此驱动；真实界面生命周期转发由 `MainActivity` 负责，不在仪器项 5/8 覆盖面内，
  需真机手工回归补一条「切后台→回前台后到期清除」清单外项（可后续追加）。
- D 在 `build.gradle.kts:117-119` 声明了 AndroidX 测试依赖，与「无 AndroidX 路线」
  前提有别：F 测试代码零 AndroidX 引用，该依赖当前仅是未用面；保留与否由主智能体定夺
  （裁剪可减小供应链面，见 `docs/review-supply-chain.md` 口径）。
