# PassGen-Next v0.2.0 验收记录

> 历史记录：本文仅记录 v0.2.0。v0.2.1 的发行资产、CI 状态与已知问题见 [CHANGELOG.md](../CHANGELOG.md) 和 GitHub Releases。

日期：2026-12-15。基线：v0.1.0（提交 `2243b63`）；v0.2.0 发布提交以最终 Tag 为准。

## 范围

在 v0.1.0 全部功能与安全机制不回退的前提下新增：Android 原生客户端（Kotlin + 原生 Views，经
JNI 复用同一 `passgen-core`）、Windows x64 发行、双架构 Windows CI、Android 模拟器仪器测试、
SHA-pinned Actions 与签名 Release 流水线（含 SBOM）。

## 版本组合（锁定）

JDK 17 / Gradle 8.9 / AGP 8.7.3 / Kotlin 2.0.21 / compileSdk=targetSdk=35 / minSdk=29 /
NDK 28.2.13676358 (r28c) / cargo-ndk 4.1.2 / Rust stable。applicationId
`com.zhihao2022.passgennext`，versionCode 2，versionName 0.2.0。

## 静态审查结论（第二批，详见 docs/review-v0.2.0-*.md）

- JNI/FFI（R1）：无 Critical/High。保留 `catch_unwind`，Android 正式构建经工作区
  `android-release` profile（`panic="unwind"`，继承 release 优化）使 unwind 真正生效；
  `NewByteArray` 失败后以 `ExceptionClear` 清除 pending 异常再返回 null（修复 M1）；
  vtable 槽位 16/176/208 有编译期偏移断言。
- Android 安全（R2）：无高危。修复：配置变更时经 `onRetainNonConfigurationInstance`
  保留剪贴板守卫（旋转不丢定时清除）、新复制写入成功后才取消旧任务、前台读空有界重试；
  `SECURITY.md` 已披露进程退出/竞态/不可完全擦除副本等边界。
- 签名与发布（R3）：无发布阻断项。正式构建改双 ABI cargo-ndk（防空 split）、
  `android-verify.sh` 改为正式路径必跑且校验全部 PT_LOAD 的最小 p_align、
  证书 SHA-256 指纹与固定值钉扎比对（不符拒绝发布）。
- 供应链（R4）：Rust 外部依赖零新增（lock 仅多 workspace 成员）；AndroidX 仅用于
  测试 Runner（标准 `AndroidJUnitRunner` 路径）；Gradle 依赖已按审查收紧；
  wrapper 钉了 `distributionSha256Sum`，cargo-ndk 钉 4.1.2，Dependabot 增 gradle 生态。
- Windows 双架构（R5）：`crates/passgen-core`、`crates/passgen-windows` 相对 v0.1.0
  **零逻辑改动**（git diff 为空）；CI 产物改为先上传再跑 GUI 测试（证据不丢失）。

## CI 迭代中发现并修复的真实缺陷

1. setup-android v3 多行 `packages` 被整块当单个包名 → 统一 v4.0.4 + 单行包列表。
2. `kotlinOptions` 写在 `android{}` 外导致 Kotlin DSL 脚本编译错误 → 移入块内。
3. 主题 `android:Theme.Material.DayNight.NoActionBar` 在 compileSdk 35 不存在 →
   自建 `values/` 浅色 + `values-night/` 深色父主题的同名风格。
4. lint ResourceType 对 `obtainStyledAttributes` 属性数组报错 → 改逐属性 `resolveAttribute`。
5. 自定义 `Instrumentation` 子类在 API35 绑定阶段挂起（零输出）→ 改标准
   `AndroidJUnitRunner` + JUnit4 + ActivityScenario（8 项原逻辑全迁移）。
6. 构建缓存恢复的 androidTest APK 签名与现场 debug 密钥不一致被系统拒绝 →
   同一步骤同一密钥同时重签主 APK 与测试 APK；debug.keystore 缺失时现场生成标准测试密钥。
7. **显示密码文本被毁坏（真实功能 bug）**：`TextView.setText(char[])` 后调用方随即清零
   临时数组，仪器测试发现显示内容被清成范围外字符 → 改为先转 `String` 再清零数组。

CI 迭代记录（Android 工作流）：`49452625268`（SDK 包名）→ `49453379986`（DSL 作用域）→
`49454240574`（主题资源）→ `49454555978`（lint styleable）→ `49455225292`（KVM 未启用）→
`49457049982`（runner 逐行执行丢变量）→ `49457683248`（签名不匹配）→
`49458209253`（release R8 裁剪标准库，改 debug 变体跑功能测试 + release 冒烟）→
`49458844879`（自定义 Runner 挂起）→ `49471313141`（启动 API 误用）→
`49473417167`（绑定阶段挂起）→ `49475617945`（uses-library 位置错误）→
`49476406038`（同上已修，转标准 Runner）→ `49479073015`（7/8 通过，显示文本 bug）→
`49481386718`（**8/8 全过**）。

## 动态测试结果

- Android 模拟器（API 35 / google_apis / x86_64，release 原生 `.so`）：
  `OK (8 tests)`、`INSTRUMENTATION_CODE: -1`，无 FAILURES/FATAL/ANR/UnsatisfiedLinkError。
  覆盖：冷启动、JNI 冒烟与非法参数（含容斥熵交叉验证）、算法一致（200 次排除易混淆等）、
  UI 显示/隐藏/参数失效、复制定时清除、外部替换不误清、旋转不留明文、不落盘扫描、连续复制。
  取舍说明：功能仪器测试跑 debug 变体（release 的 R8 会裁剪测试引用的 Kotlin 标准库方法，
  目标进程出现 NoClassDefFoundError）；release 变体在同一模拟器上先做安装与冒烟启动，
  且 release 的 `.so`、签名、mapping、对齐、零权限均在 CI 静态校验门禁内。
- Windows 双架构 CI（`windows-11-arm` 与 `windows-latest` 原生）：fmt、test（67 项含
  android crate 6 项纯逻辑测试）、clippy `-D warnings`（含 x86_64 target）、
  `cargo audit`（0 漏洞）、`cargo deny check`（零警告）、双架构 release 构建、
  两腿 GUI 动态测试（生成/失效/复制/15 秒清除/哨兵不误清/关窗退出码 0）、PE Machine 校验全部通过。
- 本机 ARM64 复跑 `scripts/windows_gui_test.py` 全路径通过（含 14.8s 定时清除实测）。

## 产物体积与架构（CI 实测，正式资产以 Release 页为准）

- Windows ARM64 EXE：CI 产物 147,968 字节，PE `0xAA64`（≤1 MiB ✓）。
- Windows x64 EXE：CI 产物 152,064 字节，PE `0x8664`，本地用 `verify-pe.ps1 -ExpectMachine 0x8664` 复验通过（≤1 MiB ✓）。
- Android ARM64 APK：release 体积以 Release 附件为准（目标 ≤2 MiB）；
  校验项：仅 `lib/arm64-v8a/libpassgen_android.so`、zipalign `-P 16`、
  `.so` 全部 PT_LOAD 的 `p_align >= 16384`、零权限、JNI 符号与 R8 mapping 保名。
- Android 正式证书 SHA-256：
  `1C:3A:E2:DF:E0:81:84:D1:94:21:B0:F6:FF:F5:A1:21:06:7D:D8:11:29:CD:E1:72:0B:6A:F2:15:3C:58:D5:B2`
  （发布工作流以该公开指纹做比对，不符拒绝发布；Windows EXE 未做 Authenticode 签名，如实声明于 SECURITY.md。）
- Windows 性能：core 未改动，沿用 v0.1.0 本机实测基线（默认生成 median 2.2µs）；
  私有工作集 2.32 MiB、总工作集约 16.4 MiB 的结论与 v0.1.0 记录一致（不以修剪粉饰）。

## 未验证项

1. Android ARM64 真机（含 16KB 页真机、深浅色与字体缩放视觉、真实旋转手势）未验证：
   模拟器 x86_64 通过不等于真机通过，发布后由维护者补验。
2. Android API 29/30 低版本仅由 minSdk/lint 的 NewApi 门禁覆盖，未跑对应版本模拟器镜像。
3. Windows x64 本机仅 `cargo check/clippy`（无 x86_64 链接器），链接与运行证据来自 CI 原生 Runner（已全绿），非本机实测。
4. 正式 Release 工作流已在 tag `v0.2.0`（提交 `3c6a1ef`）执行成功（run 49483271554：
   verify-version 与三构建 job、publish 全绿；首次运行因 `gradlew` 执行位失败后修复并重指向
   未发布的 Tag，publish 未产生不完整发布）。Release 资产经本地复验：三产物与
   `SHA256SUMS.txt` 哈希一致，ARM64 EXE 147,968 字节（`0xAA64`）、x64 EXE 152,064 字节
   （`0x8664`）、Android APK 370,126 字节且仅含 `lib/arm64-v8a/libpassgen_android.so`，
   `apksigner-cert.txt` 指纹与上文钉扎值一致。SBOM 两件与 `THIRD_PARTY_LICENSES.md`
   随 Release 一并发布。
