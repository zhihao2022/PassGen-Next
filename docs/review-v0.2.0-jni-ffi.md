# 第二批静态审查 R1：JNI 与 FFI 内存安全（v0.2.0，提交 9b607ec）

- 审查范围：`crates/passgen-android/src/lib.rs`、`PassGenNative.kt`、`proguard-rules.pro`、根 `Cargo.toml`（含 `android-release` profile），以及与第 2/5/6 项直接相关的 CI 构建命令、README 本地构建命令与 `MainActivity.kt` 生成/复制路径。
- 方式：只读静态审查，未修改任何源码；本文件为唯一新建文件。
- 复核命令（本机实际运行）：
  - `cargo test -p passgen-android`：6 passed，0 failed（`length_boundaries`、`maps_to_passgen_core_default`、`boolean_mapping_all_64_combinations`、`boolean_mapping_noncanonical_nonzero_is_true`、`exported_entropy_bits_null_and_valid`、`exported_generate_with_null_env_returns_null`），doc-tests 0。
  - `cargo clippy -p passgen-android -- -D warnings`：Finished，零警告。
- 外部规范对照：Oracle JNI 规范 Functions 章的 `JNINativeInterface` 索引表（`NewBooleanArray`=175、`NewByteArray`=176、`SetBooleanArrayRegion`=207、`SetByteArrayRegion`=208，0 起编号），以及 Android NDK "JNI tips" 对 pending 异常期间可调用函数的列举。
- 结论速览：**无 Critical/High。** 出货 CI 产物的 vtable 槽位、签名、profile、局部引用均正确；发现 2 个中等级别（pending OOM 契约、本地构建 profile 误用）与 3 个低等级别问题，详见下。

## 发现汇总

| # | 严重度 | 问题 | 关键行号 |
|---|---|---|---|
| M1 | 中 | `NewByteArray` 失败时 JVM 已 pending `OutOfMemoryError`，直接返回 null 与文件头"不抛 Java 异常"契约冲突；Kotlin 侧只 catch `Exception`/`LinkageError`，OOM 不可达"生成失败"分支 | `lib.rs:22-29,279-285`；`MainActivity.kt:565-588` |
| M2 | 中（仅本地构建路径，不影响 CI 出货） | README 本地构建命令仍用 `--release`（`panic=abort`），产出的 .so 中 `catch_unwind` 失效；`lib.rs:332-336` 注释未提 `android-release` 出货 profile，易误导维护者 | `README.md:114`；`lib.rs:330-336`；`Cargo.toml:19,29-31` |
| L1 | 低 | Kotlin 转换经由不可清零的中间 `String`，且字节数组清零不在 `finally` 中，转换抛异常时跳过清零 | `MainActivity.kt:589-590` |
| L2 | 低 | `SetByteArrayRegion` 辅助函数只要槽位非空就返回 `true`，该 JNI 函数为 void 且可置 pending 异常，`ok` 不代表 JVM 已接受复制 | `lib.rs:200-226,289-298` |
| L3 | 低 | proguard 规则重复一对（无害但冗余）；CI 对 mapping.txt 的检查只匹配左侧原名，不能证明右侧未被混淆 | `proguard-rules.pro:6-11`；`.github/workflows/android.yml:176-178` |

## 逐项核对

### 1) 手写 JNIEnv vtable 槽位与签名 — 通过（含一处内部一致性说明）

- **槽位偏移真值**：`JNINativeInterface` 布局为 176 个填充指针（索引 0..=175，`lib.rs:83`）后接 `new_byte_array`（索引 176，`lib.rs:84`），再 31 个填充（177..=207，`lib.rs:86`）后接 `set_byte_array_region`（索引 208，`lib.rs:87-88`）。对照 Oracle 索引表：`NewBooleanArray`=175 在 `NewByteArray`=176 之前、`SetBooleanArrayRegion`=207 在 `SetByteArrayRegion`=208 之前（Boolean 排在 Byte 之前是易错点），代码的 176/208 **正确**。编译期断言 `lib.rs:93-99` 用 `offset_of! == index * size_of::<usize>()` 锁定本结构体排布，在 arm64/x86_64（指针宽 8）以及 32 位机型（指针宽 4）上均成立，因为填充与函数指针元素同为指针宽。
- **注意事项（非缺陷）**：该断言只证明"结构体排布与手写常数 176/208 自洽"，不能独立证明 JVM 规范数字；本次已按规范原文逐项核对，常数无误。建议（可选）在 `lib.rs:75-78` 旁补一行规范索引表出处注释即可，无需改代码。
- **函数签名与规范一致**：`NewByteArray` 规范原型为 `jbyteArray NewByteArray(JNIEnv*, jsize)`，对应 `lib.rs:84` 的 `unsafe extern "C" fn(*mut JNIEnv, jsize) -> jbyteArray` ✓；`SetByteArrayRegion` 规范原型为 `void SetByteArrayRegion(JNIEnv*, jbyteArray, jsize, jsize, const jbyte*)`，对应 `lib.rs:87-88` ✓。返回类型均为指针宽/void，`extern "C"` 调用约定符合 Android ABI。
- **JNIEnv 首字段**：`lib.rs:71-73` 取 `(*env).functions` 与 C 头中 `JNIEnv` 首字段为函数表指针一致；`jobject` 用零大小不透明类型（`lib.rs:59-66`），代码从不解引用，符合"只交回 JVM"的所有权约定。
- **空指针防线**：`env` 为空、函数表为空、槽位为 `None` 时分别返回 null/false（`lib.rs:174-190,207-223`），真实 JVM 上不会发生，属无害保守处理。读取索引 176/208 处指针位于 ART 函数表（230+ 项）分配范围内。

### 2) catch_unwind 与 profile — CI 出货路径正确，本地路径有误用

- **profile 定义**：根 `Cargo.toml:15-22` 的 `release` 为 `panic="abort"`（Windows 用）；`Cargo.toml:29-31` 的 `android-release` 继承 release 并改为 `panic="unwind"`，注释 `Cargo.toml:24-28` 说明理由正确。Cargo 对 workspace 级自定义 profile 允许 `panic` 覆盖（仅 per-package override 禁止），此处写法合法。
- **catch_unwind 生效条件**：两个导出函数分别在 `lib.rs:365-379`（异常降级为 null）与 `lib.rs:404-415`（降级为 NaN）用 `catch_unwind(AssertUnwindSafe(...))` 包裹内层实现。在 unwind 构建下，`passgen-core` 中的 panic 会沿 Rust 栈展开，`Zeroizing<String>` 的 Drop 擦除仍会执行，然后被捕获返回失败信号，**不会跨越 FFI 边界** ✓。在 abort 构建下 panic 直接终止进程，catch 永不运行——这是 profile 决定而非代码决定。
- **CI 确实用 android-release**：`.github/workflows/android.yml:118-122` 为 `cargo ndk ... build --profile android-release --locked -p passgen-android`；`.github/workflows/release.yml:330` 为 `cargo ndk ... build --locked --profile android-release ... -p passgen-android`。两处正式/测试 Android 构建均正确使用 unwind profile。Windows job（`release.yml:145,192`）用 `--release -p passgen-windows`，不构建 Android 库，不存在误用。Gradle 不构建 Rust（只打包预置的 `jniLibs`），无第二条 .so 来源。
- **M2 本地误用**：`README.md:114` 的本地构建示例仍是 `cargo ndk -t arm64-v8a ... build --release -p passgen-android`，照此构建的 .so 为 abort 语义，与 `lib.rs:330-336` 注释宣称的保护不一致。`lib.rs:332-336` 注释还写着 catch_unwind "effective in unwind builds such as cargo check/test on the host"，未提正式出货的 `android-release`，与 `Cargo.toml:24-28` 的现行设计脱节，可能误导后续维护者把包裹当死代码删掉。
  - 最小修复：把 `README.md:114` 改为 `--profile android-release`；把 `lib.rs:332-336` 注释更新为"出货 Android 构建走 `android-release`（unwind），catch_unwind 生效；abort 仅 Windows release"，并说明禁止用 `--release` 构建 Android 库。

### 3) 局部引用与 pending 异常状态 — 局部引用正确，pending 契约有一处不一致

- **局部引用（通过）**：整个 `generate_inner` 只创建一个局部引用（`NewByteArray` 结果，`lib.rs:279`），在同次调用内用完后作为返回值交回 Java（`lib.rs:294-295`），符合"返回的局部引用转为调用方局部引用"的标准语义；数量 1 个，远低于 JNI 保证的 16 个。不缓存 `JNIEnv*`、不跨线程使用、不保存任何引用到静态位置（`lib.rs:167-172` 的 Safety 注释与实际用法一致）。`ok=false` 路径直接返回 null 而不显式 `DeleteLocalRef`（`lib.rs:296-298`）亦无泄漏：native 方法返回时 JVM 自动释放局部引用帧。
- **M1：NewByteArray 失败后的 pending OOM**：`New<PrimitiveType>Array` 在分配失败时按规范抛 `OutOfMemoryError` 并返回 NULL。代码在 `lib.rs:280-285` 检测到 null 后擦除副本、直接返回 null。**没有在 pending 状态下继续调用任何 JNI 函数**（返回前唯一的擦除是纯 Rust 操作），因此不违反 Android 规则"pending 时不得调用大多数 JNI 函数"，CheckJNI 也不会因此中止——这一半是合规的。问题在契约层：返回时 pending 异常未被清除，JVM 会把 `OutOfMemoryError` 作为本次 native 调用的异常抛给 Java，**null 返回值被丢弃**。文件头 `lib.rs:22-29` 声称"不抛 Java 异常、只用 null/NaN 信号"，在这一路径上不成立。而 Kotlin 调用侧 `MainActivity.kt:575-580` 只 catch `Exception` 与 `LinkageError`；`OutOfMemoryError` 属于 `Error`，不在捕获范围内，会冲出点击处理（`MainActivity.kt:581-588` 的"生成失败，请重试"分支不可达），实际表现为崩溃而非失败提示。触发条件是分配 ≤128 字节失败，处于系统严重 OOM 状态，概率低，但契约与行为不一致是确定的。
  - 最小修复（二选一，推荐 A 以保留既定 null 契约）：
    - A：在 Rust 侧为 `ExceptionCheck`（槽 228）与 `ExceptionClear`（槽 17，均属 pending 时允许调用的函数）补两个槽位/辅助函数；`NewByteArray` 返回 null 时（`lib.rs:280-285`）以及 `SetByteArrayRegion` 后若 pending（见 L2），先 `ExceptionClear` 再返回 null，使"null-only 信号"真正成立。清除前不插入其他 JNI 调用。
    - B：保留 pending 语义，修正 `lib.rs:22-29` 与 `PassGenNative.kt:10-12` 的契约注释，并在 `MainActivity.kt:575-580` 旁补 `catch (e: OutOfMemoryError)` 转入失败分支（注意 catch OOM 后只做 wipe/置状态这类极少分配操作）。
- **L2：SetByteArrayRegion 的成败不可知**：`lib.rs:217-225` 中只要槽位是 `Some` 就返回 `true`；而该 JNI 函数返回 void，规范只声明索引非法时抛 `ArrayIndexOutOfBoundsException`。本调用点参数恒为 `start=0, len=数组长度, buf` 为存活切片（`lib.rs:289-290,266-267`），索引非法不可达，故实际风险低；但语义上 `ok`（`lib.rs:289-294`）不能证明 JVM 已接受复制，若真发生 pending（如内部 OOM），带着 pending 返回数组时 Java 侧仍以异常为准、数组被丢弃，不会交付错误密码——无错误交付风险。
  - 最小修复：与 M1 方案 A 合并实现——调用后用 `ExceptionCheck` 查 pending，pending 时视为失败（按 A 清除后返回 null，按 B 直接返回 null 让异常传播）。

### 4) jsize/jsize 转换、256 上限与布尔解释 — 通过

- **类型**：`jint = i32`、`jsize = i32`、`jboolean = u8`、`jbyte = i8`、`jdouble = f64`（`lib.rs:50-54`），与 `jni.h` 的 typedef 一致；`jboolean` 的 C 语义（0 为假、非零为真）已在 `lib.rs:46-47` 注释说明。
- **长度防线**：`build_config` 先在 `lib.rs:131-133` 以 `(0..=256).contains(&length)` 拒绝负值与超 256（在任何 `usize` 转换之前），再在 `lib.rs:134` 用 `try_from` 安全转换，最后以核心范围 `MIN_LENGTH..=MAX_LENGTH`（`crates/passgen-core/src/lib.rs:11-12`，即 4..=128）复核（`lib.rs:135-137`）。有效接受集只有 4..=128；129..=256 由核心范围拒、257+ 由 JNI 层拒，与 `lib.rs:110-114` 注释一致。`i32::MIN/MAX` 均被拒，测试 `lib.rs:431-438` 覆盖边界。`bytes.len()` 到 `jsize` 的转换（`lib.rs:267-275`）在核心上限内不可能失败，且保留了擦除后返回的防御分支。
- **布尔映射**：六个布尔以 `!= 0` 解释（`lib.rs:140-145`），非规范的非零字节按真处理；参数顺序与 Kotlin 签名（`PassGenNative.kt:22-30`、`lib.rs:357-363`）逐一对应，`require_each` 映射到 `require_each_type` 正确。测试 `lib.rs:452-481` 以位掩码覆盖全部 64 种组合及非规范非零值（2/255/42/7），并以 `Config::default()` 对拍（`lib.rs:441-450`）。
- **附带确认**：`entropy_inner` 对非有限结果返回 NaN（`lib.rs:322-324`），Kotlin 侧再查 NaN/Inf/负数（`MainActivity.kt:687`），双层一致。

### 5) Kotlin String→CharArray 路径与副本清零 — 字节数组清零属实，中间 String 是缺口

- **生成路径**（`MainActivity.kt:564-599`）：原生返回的 `ByteArray` 在 `MainActivity.kt:589-590` 转为 `CharArray` 后立即 `Arrays.fill(bytes, 0)` 清零，与类注释（`MainActivity.kt:40-42`）及 `PassGenNative.kt:11-12` 的要求在正常路径上一致；生成失败时旧密码被擦除（`MainActivity.kt:583-585`），`wipePassword` 本身用 `Arrays.fill` + 置 null（`MainActivity.kt:638-644`）。
- **L1 缺口**：`MainActivity.kt:589` 的表达式是 `String(bytes, StandardCharsets.UTF_8).toCharArray()`——转换先构造一个不可变 `String` 临时对象，其存储无法清零，只能等待 GC，与类注释 `MainActivity.kt:44-47` 对 TextView 的 String 副本所作的披露不对称（生成路径的中间 String 未披露）。且 `MainActivity.kt:590` 的清零不在 `try/finally` 中（外层 try 只包 `generate` 调用，`MainActivity.kt:565-580`），若构造抛异常（实际只可能是 OOM 类 Error），字节数组不会被清零。鉴于进程内存读取本就在声明的防御范围之外（`MainActivity.kt:46-47`），定为低。
  - 最小修复：绕开 String 直接建 CharArray 并把清零放进 finally。密码字符集为纯 ASCII（`lib.rs:263-266`），可写为：
    ```kotlin
    val chars = try {
        CharArray(bytes.size) { bytes[it].toInt().toChar() }
    } finally {
        Arrays.fill(bytes, 0.toByte())
    }
    ```
    并在类注释补一句"生成路径不经 String 中间副本"。
- **复制路径（通过）**：`MainActivity.kt:610-622` 传入副本 `copyOf()`，在 `finally` 中 `Arrays.fill(copyForGuard, '\u0000')`，与注释 `MainActivity.kt:53-54,609` 一致；主密码数组不受影响。显示路径同样是副本 + finally 清零（`MainActivity.kt:655-660`），TextView 内部 String 副本的披露（`MainActivity.kt:44-47`）属实。

### 6) R8 keep 规则是否足以保住宿主类与 INSTANCE — 足够，附两处低等级清理项

- **宿主类与 native 方法**：`proguard-rules.pro:6-8` 的 `-keep class ...PassGenNative { native <methods>; }` 同时保类名不被混淆/裁剪、保 native 方法名不被混淆——动态 JNI 发现（本实现无 `RegisterNatives`/`JNI_OnLoad`，靠符号名 `Java_com_..._PassGenNative_generate/entropyBits` 查找，`lib.rs:8-20`）取决于宿主类全名与方法名，这条规则正好覆盖。Kotlin `object` + `@JvmStatic external` 的编译形态无论是"静态 native 方法在宿主类"还是"实例 native 方法 + 静态转发"，native 方法本体都在宿主类内且被同一规则保住，`lib.rs:16-20` 关于绑定的论述成立。`proguard-rules.pro:15-17` 的 `-keepclasseswithmembernames class * { native <methods>; }` 提供兜底（防类名被改）。
- **INSTANCE**：`proguard-rules.pro:20-22` 的 `-keepclassmembers ... { public static final *** INSTANCE; }` 与 Kotlin object 生成的 `public static final PassGenNative INSTANCE` 字段匹配；字段被保留则其初始化（`<clinit>` 中构造单例并执行 init 块里的 `System.loadLibrary`，`PassGenNative.kt:17-19`）不能被裁剪。宿主类本身已被 `-keep class` 保留，两条规则叠加足以让静态转发路径与单例路径都存活。
- **L3 冗余与验证缺口**：
  - `proguard-rules.pro:9-11` 与 `:6-8` 作用相同，仅多 `allowoptimization`。native 方法无方法体可优化，不影响正确性，但属冗余且容易让读者怀疑第一条是否被第二条"放宽"。最小修复：删除 `:9-11`（可选再在 `:20-22` 规则内加 `<clinit>;` 作为显式保险，非必需）。
  - `.github/workflows/android.yml:176-178` 用 `grep -q 'com.zhihao2022.passgennext.PassGenNative' mapping.txt` 检查"类名已保留"：mapping.txt 每行是 `原名 -> 混淆名` 格式，左侧原名恒存在，这个检查即使类被混淆也会通过，证明不了右侧。最小修复：改为匹配整行形式，如 `grep -E '^com\.zhihao2022\.passgennext\.PassGenNative -> com\.zhihao2022\.passgennext\.PassGenNative:' mapping.txt`。规则本身无缺口，这只是验证手段偏弱；CI 随后在模拟器用 release APK 跑仪器测试（`android.yml:222-230`）构成运行时兜底。

## 范围外已核对但不展开的相邻证据

- `crates/passgen-android/Cargo.toml:8-10` 声明 `crate-type = ["cdylib", "rlib"]`，两个导出为 `#[no_mangle] pub extern "C"`（`lib.rs:348-350,391-393`），短符号命名对无重载的方法可唯一解析（`lib.rs:11-14`），`entropyBits` 的大小写与 Kotlin 方法名一致（`PassGenNative.kt:33`）。
- Rust 侧临时字节副本在交给 JVM 后擦除再 drop（`lib.rs:266,291-293`），原密码为`Zeroizing<String>`自擦（`lib.rs:154-155,293`）；`zeroize_bytes` 的 `black_box` 用法（`lib.rs:156-159`）属既有实现约定，本批不重复评议。

## 审查局限

- 本机无 Android SDK/NDK/Device，未实际构建 .so、未跑模拟器/CheckJNI；第 1 项偏移的真值来自规范索引表对照而非运行时加载，第 6 项 R8 结论为静态规则分析（CI 的仪器测试是运行时证据，本次未复跑）。
- 宿主机 `cargo test` 只能以 null `JNIEnv` 覆盖导出函数的防线分支（`lib.rs:529-544`），真实 JVM 函数表调用路径未在本机执行。

## 总结论

出货路径（CI 的 `android-release` unwind + 正确槽位/签名 + 单局部引用）无内存安全阻断项。建议优先处理 M1（pending OOM 契约二选一修复）与 M2（README 与注释里的 `--release`），L1/L2/L3 为可选硬化。
