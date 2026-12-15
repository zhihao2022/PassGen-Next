# PassGen-Next v0.2.0 静态审查报告 R4（供应链与跨平台回归）

- 审查对象：提交 `9b607ec6d2199a27725e480e9d334e2ab4350c32`（基线 `2243b63`）
- 审查范围：`Cargo.lock`、`Cargo.toml` 与各 crate 清单、`deny.toml`、
  `android-app/gradle/libs.versions.toml` 与 Gradle wrapper、
  `.github/workflows/` 三个文件、`.github/dependabot.yml`、
  `scripts/windows_gui_test.py` 的网络/下载面、
  `docs/VERIFICATION-v0.1.0.md` 结论是否被 v0.2.0 改动破坏
- 方法：只读静态审查；`git diff 2243b63..9b607ec` 分文件核对、
  `cargo tree` 分目标核对、`cargo metadata` 许可核对、
  `cargo audit --deny warnings` 只读运行（退出码 0）、
  以 `git ls-remote` 复核全部 action pin 的 tag↔SHA 对应、
  以 `raw.githubusercontent.com/<pin SHA>/action.yml` 逐项核对 action 输入名
- 日期：2026-12-15
- 说明：审查期间工作树出现他人未提交修改（`.github/workflows/android.yml`、
  `release.yml` 各一处，及兄弟审查报告文件），非本审查所为。
  本报告全部行号以已提交的 `9b607ec` 版本为准；该未提交改动在第 3 节单独标注。

---

## 结论摘要

### 阻断项：无

未发现必须阻止 v0.2.0 发布（打 tag）的供应链阻断缺陷。Rust 外部依赖集合、
许可证集合与 v0.1.0 完全相同（17 个外部包，版本/checksum 未变），
`crates/passgen-core` 与 `crates/passgen-windows` 源码 diff 为空，
Windows v0.1.0 安全机制在代码层面原样保留；workflow 的 40 处 `uses:`
全部为完整 40 位 SHA pin 且 tag 对应经独立复核无误。

### 建议项（按优先级）

| 编号 | 级别 | 内容 |
|---|---|---|
| S-1 | 中 | `android.yml:110-112` 的 `setup-gradle` 输入 `build-root-directory` 在 v4.4.4 与 v6.5.0 的 `action.yml` 中均不存在，是死输入（见第 3 节） |
| S-2 | 中 | 三个 workflow 的 action 大版本不一致本身不破坏已用输入名，但 `android.yml` 使用的 setup-android v3.2.2 对多行 `packages` 的处理与 v4 不同（审查期间工作树未提交改动已声称 CI 实测失败），且 v4/v3 系列为已弃用的 node20 运行时，与 release.yml 的 v6（node24）分叉（见第 3 节） |
| S-3 | 中 | `uses:` 之外的浮动安装面：taiki-e `tool:` 未钉版本（`ci.yml:58,66`、`android.yml:85`、`release.yml:291`）、`cargo install cargo-ndk --locked` 回退安装最新版（`android.yml:92`、`release.yml:298`）、rust-toolchain 的 `stable` 工具链本身浮动（设计如此，`release.yml:22-26` 已披露） |
| S-4 | 低-中 | Dependabot 未覆盖新增的 Gradle 生态：`dependabot.yml:1-10` 仅 `github-actions` + `cargo`，AGP/Kotlin/JUnit 与 wrapper 版本无人自动提议升级（见第 5 节） |
| S-5 | 低 | `THIRD_PARTY_LICENSES.md` 内部矛盾：`windows_x86_64_msvc` 同时出现在 x64 链接集注（第 16 行）与「未链接进任一正式产物」表（第 27、39 行），无遗漏但分类错误（见第 7 节） |
| S-6 | 低 | Gradle wrapper 未钉发行包 SHA：`gradle-wrapper.properties` 全文 7 行无 `distributionSha256Sum`，仅靠 TLS + CI 的 `validate-wrappers` 默认校验 wrapper JAR（见第 2 节） |
| S-7 | 低 | SBOM 生成脚本许可缺失时静默降级为 `NOASSERTION`（`generate-sbom.py:144`），release 流水线未断言无 `NOASSERTION`（见第 7 节） |

以下各节按任务重点编号给出证据。

---

## 1. Rust 依赖图变化：外部集合零变化，仅新增 workspace 成员

### 1.1 Cargo.lock 包数与内容 diff

`git diff 2243b63..9b607ec -- Cargo.lock` 全部内容仅三处：

1. 新增 `passgen-android 0.2.0` 包 stanza，依赖仅 `passgen-core`（`Cargo.lock:30-31`）；
2. `passgen-core` 版本 `0.1.0 → 0.2.0`（`Cargo.lock:37-38`）；
3. `passgen-windows` 版本 `0.1.0 → 0.2.0`（`Cargo.lock:45-46`）。

程序化解析两版 lockfile 对比：

| | 2243b63 | 9b607ec |
|---|---|---|
| 总包数 | 19 | 20 |
| 外部包（有 `source`） | 17 | 17 |
| workspace 包 | 2 | 3 |

17 个外部包在两版中的名称、版本、checksum 逐一相同（`cfg-if 1.0.5`
`Cargo.lock:6-7`、`getrandom 0.3.4` `:12-13`、`libc 0.2.191` `:24-25`、
`windows-sys 0.59.0` `:69-70`、`zeroize 1.9.2` `:148-149` 等），
全部 17 个均带 checksum，`source` 全部为
`registry+https://github.com/rust-lang/crates.io-index` 单一源，
无 git 依赖、无未知 registry，与 `deny.toml:38-40` 的 `unknown-registry = "deny"`、
`unknown-git = "deny"` 策略一致。

### 1.2 清单与直接依赖

- 根 `Cargo.toml:3-7` workspace 成员新增 `crates/passgen-android`；
  `:10` 版本 `0.2.0`；`:15-22` 的 `[profile.release]`（`panic = "abort"` 等）
  未改动，仅 `:29-31` 新增独立的 `[profile.android-release]`
  （`inherits = "release"`，`panic = "unwind"`）——Windows 构建仍走原 `release` profile。
- `crates/passgen-core/Cargo.toml:9-10`：`getrandom = "0.3"`、`zeroize = "1.8"`，未变。
- `crates/passgen-windows/Cargo.toml:13-27`：`passgen-core`（path）、`zeroize`、
  `windows-sys 0.59` 及 11 个 feature，未变。
- 新增的 `crates/passgen-android/Cargo.toml:12-13` 仅一条依赖
  `passgen-core = { path = "../passgen-core" }`，且 `:6` 声明
  "no jni crate"（手写 JNI FFI）。**新增成员没有引入任何新外部 crate。**

### 1.3 cargo tree 分目标核对

`cargo tree --locked -p <crate> --target <triple> --prefix none` 实测：

| 目标 | 外部链接集 |
|---|---|
| `aarch64-pc-windows-msvc`（passgen-windows） | cfg-if, getrandom, windows-sys, windows-targets, windows_aarch64_msvc, zeroize |
| `x86_64-pc-windows-msvc`（passgen-windows） | cfg-if, getrandom, windows-sys, windows-targets, windows_x86_64_msvc, zeroize |
| `aarch64-linux-android`（passgen-android） | cfg-if, getrandom, **libc**, zeroize |
| `x86_64-linux-android`（passgen-android） | cfg-if, getrandom, **libc**, zeroize |
| `wasm32-wasip2`（passgen-core） | cfg-if, getrandom, wasip2, wit-bindgen, zeroize |

要点：Android 目标多出的 `libc` 不是新增依赖——它在 v0.1.0 的 lockfile 中
已作为 getrandom 在 unix 目标下的传递依赖存在（两版 lock 中 getrandom 的
依赖列表均为 `cfg-if, libc, r-efi, wasip2`）；v0.1.0 时它只是「锁内未链接」，
v0.2.0 起被 Android `.so` 实际链接。`r-efi`、`wasip2`、`wit-bindgen` 及
各 `windows_*` 目标桩包仍只是 lock 内的多目标解析残留。

### 1.4 许可与既有 deny 结论

- `git diff 2243b63..9b607ec -- deny.toml` 为空：allow 清单仍为三项
  （`deny.toml:25-29`：MIT、Apache-2.0、Apache-2.0 WITH LLVM-exception），
  `unused-allowed-license = "deny"`（`:21`）、`multiple-versions = "deny"`（`:34`）
  等均未放宽。
- `cargo metadata --locked --offline` 列出的 17 个外部包 SPDX 表达式
  与 v0.1.0 相同：如 `getrandom` = `MIT OR Apache-2.0`、`zeroize` =
  `Apache-2.0 OR MIT`、`r-efi` = `MIT OR Apache-2.0 OR LGPL-2.1-or-later`
  （LGPL 只是 OR 的一个分支，由 MIT/Apache 分支满足，与 v0.1.0 时同构）、
  `wasip2`/`wit-bindgen` = `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`。
- 本机 `cargo audit --deny warnings` 复跑：加载 1650 条 advisory，
  扫描 20 包，**退出码 0、漏洞 0**。`cargo-deny` 本机未安装
  （`cargo deny` 非命令），无法本地复跑；但依赖图与 `deny.toml` 均未变，
  v0.1.0 的 deny 通过结论（`VERIFICATION-v0.1.0.md:22`）在图层面成立，
  CI 仍在 `ci.yml:63-69` 的 ARM 腿执行 `cargo deny check`。

## 2. Gradle 依赖：声明层面确实零 AndroidX

- `android-app/gradle/libs.versions.toml:9-10` 的 `[libraries]` 只有一项
  `junit`（`:6` 钉 `4.13.2`）；`:12-14` 的 `[plugins]` 为 AGP `8.7.3` 与
  Kotlin `2.0.21`。文件 `:1-2` 注释锁定组合为 JDK 17 / Gradle 8.9。
- `android-app/app/build.gradle.kts:115-118` 的 `dependencies` 块只有
  `testImplementation(libs.junit)` 一行：无 `implementation`/`api`/
  `androidTestImplementation`。rg 全仓 `androidx`（小写）在 `android-app/`
  下零命中；`android-app/gradle.properties:4` 显式 `android.useAndroidX=false`。
- 仓库范围（`android-app/settings.gradle.kts`）：`pluginManagement`（`:1-9`）
  为 `google()` + `mavenCentral()` + `gradlePluginPortal()`；
  `dependencyResolutionManagement`（`:10-16`）设
  `RepositoriesMode.FAIL_ON_PROJECT_REPOS`（`:11`）且只允许 `google()` +
  `mavenCentral()`——项目级 build 文件无法私自加仓库把 AndroidX 偷渡进来。
  `google()` 仓库本身存在，但没有任何声明引用它发布的东西。
- 平台主题用平台命名空间样式 `android:Theme.Material.DayNight.NoActionBar`
  （`res/values/themes.xml`），非 AndroidX AppCompat。
- 仪器测试走框架原生 API：自定义 runner 类名见
  `app/build.gradle.kts:44`（`testInstrumentationRunner = "...PassGenInstrumentation"`），
  其 import 全部为 `android.app.*` 等平台包（如 `PassGenInstrumentation.kt:3-4`），
  无 AndroidX Test。

两点限定（如实标注）：

1. 这是**声明层面**证明。AGP/Kotlin 插件本身的构建类路径包含 Google
   维护的构建期库，不等于 APK 运行时依赖；最终权威证据是发布流水线在
   `release.yml:356-360` 生成的 `releaseRuntimeClasspath` 清单文件，
   本审查环境无 Android SDK 未实际跑 Gradle。
2. Gradle wrapper 为已提交二进制 `gradle-wrapper.jar`（43504 字节），
   `gradle-wrapper.properties:3` 钉 `gradle-8.9-bin.zip`（HTTPS）、`:5`
   `validateDistributionUrl=true`，但全文 7 行无 `distributionSha256Sum`：
   发行 zip 的完整性只靠 TLS，而非哈希钉扎。CI 侧 mitigation 存在——
   `setup-gradle` 的 `validate-wrappers` 输入在 v4/v6 默认均为 `true`
   （两版 `action.yml` 均有声明），会校验 wrapper JAR；本机直跑
   `./gradlew` 不受此保护。见建议 S-6。

## 3. 三个 workflow 的 action 大版本不一致：输入名兼容，但有两处实质差异

9b607ec 中三处对照点：

| Action | android.yml | release.yml |
|---|---|---|
| setup-java | v4.9.1（`android.yml:52`）`cf277c60…` | v6.3.0（`release.yml:265`）`d1374f8a…` |
| setup-android | v3.2.2（`android.yml:58`）`9fc6c4e9…` | v4.0.4（`release.yml:274`）`be39fa83…` |
| setup-gradle | v4.4.4（`android.yml:110`）`748248dd…` | v6.5.0（`release.yml:334`）`e8fca55a…` |

逐项以 pin SHA 处的 `action.yml`（raw 文件）核对输入名，结果：

### 3.1 setup-java：已用输入在两版都存在，兼容

- android.yml（`:53-55`）用 `distribution`、`java-version`；
  release.yml（`:266-268`）用 `java-version`、`distribution`（仅顺序不同）。
- v4.9.1 与 v6.3.0 的 `action.yml` 均声明这两个输入；区别是 v4 中
  `distribution` 为 `required: true`、v6 改为非必填——两边都显式提供了，
  不受影响。
- 真实差异在运行时与维护状态：v4.9.1 的 `action.yml` 自带
  `deprecationMessage: 'setup-java v4 is deprecated … migrate to actions/setup-java@v5'`，
  且 `runs.using` 为 node20；v6.3.0 为 node24。SHA 钉扎冻结的是代码，
  冻结不了 runner 对 node20 的支持周期。

### 3.2 setup-android：输入名相同，但 v3 的多行 `packages` 语义不同

- 两边都只用 `packages` 输入（`android.yml:60-64`、`release.yml:276-280`），
  两版 `action.yml` 都声明该输入。
- 默认值不同但无关紧要：v3.2.2 的 `cmdline-tools-version` 默认 `12266719`、
  `packages` 默认 `tools platform-tools`；v4.0.4 分别为 `15859902` 与
  `platform-tools`。两边都在 `packages` 中显式列了 `platform-tools`，
  默认值不起作用。
- **实质差异（超出输入名层面）**：9b607ec 中两边都使用多行块标量
  `packages: |` 逐行列包。审查期间工作树出现一处未提交修改
  （非本审查所为，见文首说明），其注释称 v3.2.2 在多行输入下把整块
  当作单个包名传给 sdkmanager、CI 实测失败，故将 android.yml 升至
  v4.0.4 并把两处改为单行空格分隔。本审查未独立复现该 CI 失败，
  但该现象与「输入名兼容 ≠ 行为兼容」一致，应采纳该未提交修正方向：
  统一到 setup-android v4 并使用单行格式，然后以首次 CI 运行确认。
  在 9b607ec 原样打 tag 时，android.yml 的 SDK 安装步存在失败风险
  （此为建议 S-2 的核心，不列为阻断是因为 release 工作流用的是 v4，
  正式发布路径不受 v3 该缺陷影响）。

### 3.3 setup-gradle：android.yml 有一个死输入，release.yml 的输入是 v6 独有

- android.yml（`:111-112`）传 `build-root-directory: android-app`。
  但 v4.4.4 与 v6.5.0 两版 `setup-gradle/action.yml` 的输入清单中
  **都没有** `build-root-directory`（该输入属于另一个
  `gradle/wrapper-validation-action`，疑为混淆）。后果是该输入被忽略
  （runner 至多给出 unexpected-input 警告），setup-gradle 按工作区根
  扫描 wrapper；后续 Gradle 步骤自己设了
  `working-directory: android-app`（`android.yml:133,144`），故构建本身
  不依赖这个输入。属误导性死配置，建议删除（S-1）。
- release.yml（`:335-339`）传 `cache-provider: basic` 与
  `dependency-graph: disabled`。其中 `cache-provider` 只在 v6 存在
  （`enhanced`/`basic`/`external` 三选一），v4 无此输入——**release 的
  这一步不能降级回 v4 而不改输入**。反之 `dependency-graph` 两版都有
  且默认均为 `disabled`，android.yml 不传即默认禁用，与 release 的
  显式 `disabled` 等价。
- 附带差异：v4 无 `cache-provider` 时走默认 enhanced（商业缓存实现），
  release 的 v6 则显式选开源 `basic`（`release.yml:336-338` 注释说明
  了理由）。两条流水线缓存实现不同，只影响 CI 缓存行为，不影响产物。

### 3.4 小结

大版本不一致**对已用的显式输入名不构成兼容破坏**（setup-java 两输入、
setup-android 的 `packages`、setup-gradle 的 `dependency-graph` 均经核对），
风险集中在三处：死输入 `build-root-directory`、v3 多行 `packages` 行为、
node20 与 node24 的运行时分叉。建议把 android.yml 的三件套对齐到
release.yml 的大版本（setup-java v6、setup-android v4、setup-gradle v6）
并同步输入、删除死输入，一次性消除分叉（S-1、S-2）。

## 4. ci.yml 的 SHA pin 是否齐全：40/40，且 tag 对应全部复核无误

rg 统计三文件 `uses:` 行数：`ci.yml` 11 处、`android.yml` 10 处、
`release.yml` 19 处，共 40 处；`uses:.*@[0-9a-f]{40}` 匹配 40 处，
**无 `@v4`、`@stable` 等浮动 tag 残留**。对照
`git diff 2243b63..9b607ec -- .github/workflows/ci.yml`，
v0.1.0 的浮动引用（`actions/checkout@v4`、`dtolnay/rust-toolchain@stable`、
`taiki-e/install-action@v2`、`actions/upload-artifact@v4`）已全部换为
完整 SHA + 行尾版本注释。

tag ↔ SHA 对应以 `git ls-remote` 独立复核（annotated tag 取 `^{}` peeled
commit，与 `release.yml:17-18` 的维护说明一致），13 个不同 pin 全部相符
（节选行号为 ci.yml 首次出现处）：

| Pin（前 8 位） | 注释 tag | 复核结果 |
|---|---|---|
| `11d5960a`（ci.yml:19,34,75,110） | v4.4.0 | `refs/tags/v4.4.0` 精确一致 |
| `e3de266d`（ci.yml:22,37,78,113） | stable | 与 `refs/heads/stable` 当前头一致 |
| `062d8285`（ci.yml:56,64） | v2.91.1 | 精确一致 |
| `ea165f8d`（ci.yml:179） | v4.6.2 | 精确一致 |
| `d3f86a10`（release.yml:483,489,497） | v4.3.0 | 精确一致 |
| `0057852b`（android.yml:98） | v4.3.0 | 精确一致 |
| `cf277c60` / `d1374f8a` | setup-java v4.9.1 / v6.3.0 | 均精确一致 |
| `9fc6c4e9` / `be39fa83` | setup-android v3.2.2 / v4.0.4 | 均精确一致 |
| `748248dd` / `e8fca55a` | setup-gradle v4.4.4 / v6.5.0 | annotated tag，peeled `^{}` 一致 |
| `a421e438`（android.yml:211） | v2.38.0 | annotated tag，peeled `^{}` 一致 |

（注：复核期间 `api.github.com` 返回 403，故改以 `git ls-remote` +
raw `@SHA/action.yml` 内容核对，两者均不依赖未鉴权 API 配额。）

残余浮动不在 `uses:` 引用上，而在引用内部安装的东西，见第 5 节 S-3。

## 5. Dependabot 配置是否仍有效：对已 pin 项有效，但有两处缺口

### 5.1 现状与 v0.1.0 对照

`git diff 2243b63..9b607ec -- .github/dependabot.yml` 为空，配置原样：
`dependabot.yml:3-6` `github-actions` 生态、目录 `/`、周更；
`:7-10` `cargo` 生态、目录 `/`、周更。

v0.1.0 时浮动 tag（`@v4`/`@v2`/`@stable`）靠 Dependabot 追踪，
`VERIFICATION-v0.1.0.md:38` 明确将其列为「未验证项」。v0.2.0 改为 SHA pin 后
风险模型变化：

- **action 代码**不再随浮动 tag 漂移（第 4 节已证 40/40 为完整 SHA）。
- 带语义版本注释的 pin（如 `# v4.4.0`）仍可由 Dependabot 的
  github-actions 生态提议升级（新 SHA + 新注释），`release.yml:19-21`
  已正确要求维护者合入时重新实查 tag 对应 SHA 并同步注释，
  不得只改其一。
- `dtolnay/rust-toolchain` 的 pin 注释是 `# stable`（非版本 tag），
  Dependabot 无法据此推导升级目标；`release.yml:22-26` 已给出人工流程
  （`gh api .../git/ref/heads/stable` 查最新 SHA 后更新 pin），
  `android.yml:78` 的注释亦标注了 "branch head at pin time"。
  本审查以 `git ls-remote` 确认 `e3de266d…` 截至审查日仍等于
  `stable` 分支头，注释（`# stable`）目前属实。
  但 ci.yml / android.yml 的文件头未同步这条手动维护流程，
  知道这条规则的人只看 release.yml——建议在三文件头统一写明（S-4 附带）。

### 5.2 仍在浮动的不是 action 代码，而是其安装物（S-3）

- **Rust 工具链**：`dtolnay/rust-toolchain@<SHA>` 的 `action.yml` 中
  `toolchain` 输入默认 `stable`，动作最终执行
  `rustup toolchain install "$toolchain"`。ci.yml（`:23-25`）只传
  `targets`/`components`，连 `toolchain` 都不显式写，靠默认值；
  release.yml 则显式写 `toolchain: stable`（`release.yml:141,188,285,477`）。
  结果：action 代码已钉、rustc 版本仍随运行日浮动。`release.yml:22-26`
  已诚实披露此语义，不算隐瞒，但「可复现构建」目标在工具链维度不成立。
- **taiki-e 工具版本**：`ci.yml:58`（cargo-audit）、`:66`（cargo-deny）、
  `android.yml:85`、`release.yml:291`（cargo-ndk）均为 `tool: <name>`
  无版本号，install-action 将安装当次最新发布版；其回退路径
  `cargo install cargo-ndk --locked`（`android.yml:92`、`release.yml:298`）
  同样装最新版（`--locked` 只钉该版自身的依赖，不钉版本选择）。
  这些是构建期工具、不进产物库，但 cargo-ndk 直接参与 `.so` 链接、
  cargo-audit/deny 是门禁本身，版本浮动损害构建可复现性与门禁可重复性。
  建议以 `tool: cargo-ndk@<ver>` 形式钉版本（install-action 支持 `@` 版本语法）。

### 5.3 新生态缺口：Gradle 不在 Dependabot 覆盖内（S-4）

`dependabot.yml` 未新增 `gradle` 生态（其 `directory` 应指向 `/android-app`）。
结果：`libs.versions.toml:4-6` 的 AGP 8.7.3 / Kotlin 2.0.21 / JUnit 4.13.2 与
wrapper 的 Gradle 8.9（`gradle-wrapper.properties:3`）不会收到自动升级 PR，
只能靠人工留意。这些版本目前均为写死钉扎（非浮动），故不构成即时风险，
但与 cargo/github-actions 的周更纪律不一致。

## 6. Windows v0.1.0 安全机制回归点：源码 diff 为空，机制原样在位

### 6.1 决定性证据：两 crate 零改动

```
$ git diff 2243b63..9b607ec -- crates/passgen-core crates/passgen-windows
（无任何输出，退出码 0）
```

`git diff --name-status` 亦确认该范围内无修改文件；v0.2.0 新增的只有
`crates/passgen-android/`（新增）与根 `Cargo.toml`/`Cargo.lock` 的版本与成员
变动。因此下述三处机制不是「看起来还在」，而是**字节级未被触碰**：

### 6.2 剪贴板序列号关锁后读取（VERIFICATION:44-45 的集成期阻塞 bug 修复）

`crates/passgen-windows/src/clipboard.rs`：

- 模块文档 `:15`：「序列号在 `CloseClipboard` **之后**读取」；
- helper `:175-179` `clipboard_sequence_number()` 仅调用
  `GetClipboardSequenceNumber()`，注释区分「清除比对持锁调用」与
  「复制登记关锁后调用」两种语义；
- 复制路径 `:370-383` 中 `_clipboard` guard 作用域在 `:382` 注释处结束
  （Drop 关闭），`:384` `outcome?` 之后 `:386-388` 才读取序列号，
  `:389-396` 序列号为 0 时按失败报告并尽力清空。
- 动态测试脚本侧有一致镜像：`scripts/windows_gui_test.py:13-15` 与
  `:289-293`（`clipboard_state` 在 `CloseClipboard()` 之后读序列号）。

### 6.3 app.rs 分段借用（VERIFICATION:29-31 的 FFI 重要修复）

`crates/passgen-windows/src/app.rs`：

- 设计说明 `:824-832`：`CommandAftermath` 枚举把模态框与 `DestroyWindow`
  推迟到借用释放后执行；`:965-969` 的 `wnd_proc` 分段借用纪律注释；
- `WM_COMMAND` 分支 `:1058-1065` 在作用域内仅借用并 `handle_command`，
  作用域结束（`:1065` 的 `}`）后才在 `:1066-1075` 执行
  `ShowMessage`/`DestroyWindow`；
- `WM_CREATE` 对 18 个控件句柄的非空检查 `:983-1003` 完整在位。

### 6.4 core 批次上限（VERIFICATION:27-28 的 MATH-03 修复）

`crates/passgen-core/src/lib.rs`：常量 `MAX_BATCHES_PER_CANDIDATE = 100`
（`:19`，含来源注释 `:14-18`）；强制点 `:253-258`
（`batches` 递增后超限即返回 `RetryLimitExceeded`）；回归测试断言
`rg` 定位于 `:723`（`assert_eq!(rng.calls, MAX_BATCHES_PER_CANDIDATE)`）。

### 6.5 VERIFICATION-v0.1.0.md 结论逐项对照

该文件在 diff 中未被修改（属 2026-12-14 的历史记录，`:3`），
v0.2.0 没有改写它，而是使其中部分数字成为历史值。逐项判定：

| v0.1.0 结论 | 出处 | v0.2.0 后状态 |
|---|---|---|
| MATH-03 批次上限已修 | `:27-28` | 仍在（6.4），且源码未动 |
| wnd_proc 分段借用、Zeroizing 宽字符、18 句柄检查 | `:29-31` | 仍在（6.3），且源码未动 |
| 剪贴板标记前置、重试、token 回退等 | `:32-34` | 同 crate 零 diff，结论的代码前提不变 |
| 直接依赖仅三项、deny 收紧、`--locked` | `:35-37` | 外部直接依赖仍三项（1.2）；CI 的 `cargo test/clippy/build` 均带 `--locked`（`ci.yml:45,48,84,87,118`）；deny 配置未变（1.4） |
| action 标签未做 SHA pin、靠 Dependabot，列入未验证 | `:38` | **已被 v0.2.0 取代**：40/40 SHA pin 且经复核（第 4 节）；原文作为 v0.1.0 历史记录仍属实，不应据此认为现状未 pin |
| 序列号必须在关锁后读 | `:44-45` | 仍在（6.2），且源码未动 |
| 测试 61 passed、audit 扫 19 包 | `:20-21` | 历史数字：lock 现为 20 包（本审查 audit 复跑 0 漏洞，1.4）；workspace 新增 android 成员后测试总数必然变化，须以 v0.2.0 自己的验收记录为准，不构成功能回归 |
| GUI 8/8、性能/内存数字 | `:49-65` | 静态审查无法复验动态结论；代码前提未变，但 v0.2.0 二进制仍需走自身验收（CI 已有阻塞式 GUI 测试 `ci.yml:126-127`，脚本本次入库，见第 6.6 节） |
| 未验证项（真实输入轨迹、DPI 视觉、CI 首跑等） | `:67-74` | 依然开放，特别是 GitHub Actions 首跑未验证一项在 v0.2.0 仍未关闭——本报告第 3.2 节的 setup-android v3 行为问题正是首跑才会暴露的类型 |

### 6.6 scripts/windows_gui_test.py 的网络/下载面：零

该脚本在 v0.2.0 首次入库（新增 662 行）。核查：

- import 仅标准库：`argparse`、`ctypes`、`ctypes.wintypes`、`subprocess`、
  `sys`、`time`、`pathlib`（`:53-59`）；
- rg `http|socket|urllib|requests|urlopen|download` 在该文件零命中；
  唯二的系统调用面是 `ctypes.WinDLL("user32"/"kernel32")`（`:107-108`）与
  `subprocess.Popen([str(self.exe)], …)`（`:390`）——只启动 `--exe` 指定的
  本地路径，不下载、不联网；
- CI 直接 `python scripts/windows_gui_test.py --exe …`（`ci.yml:127`），
  无 pip 安装步骤，靠 runner 预装 Python（`ci.yml:120-122` 注释明示）。

## 7. SBOM 与 THIRD_PARTY 与 lock 的一致性：实质一致，一处分类错误

### 7.1 SBOM 生成脚本本身

`scripts/release/generate-sbom.py`：仅收录 lock 中有 `source` 的包
（`:175-178`），即本仓库的 17 个外部包，workspace 成员正确排除；
每项输出 CycloneDX 组件与 `pkg:cargo/<name>@<version>` purl（`:187-199`）；
许可来自本机 registry 缓存（`:106-132`），查不到时降级 `NOASSERTION`
（`:144`）；serial 由 purl 列表哈希确定性派生（`:202-206`）；
应用版本从根 `Cargo.toml` workspace 读取（`:226-232`）。
脚本自述离线运行（`:4-5`），release 流水线先 `cargo fetch --locked`
（`release.yml:479-480`）填充缓存、再生成（`:507-508`）。

本审查本地实跑至临时目录：输出 **17 components**，17/17 许可全部解析成功
（无 `NOASSERTION`，与 `cargo metadata` 的 SPDX 列表逐项相同，
含 `r-efi` 的完整三分支表达式），metadata 组件版本为 `0.2.0`。

范围声明（与脚本行为一致，非缺陷）：SBOM 不含 workspace crate、
不含 Gradle 构建工具（AGP/Kotlin/JDK），后者由
`sbom-android-dependencies.txt` 单独承载
（`release.yml:356-360` 的 `releaseRuntimeClasspath` 任务；
因唯一 Gradle 依赖是 `testImplementation` 的 JUnit，该清单本就应为空外部集）；
`THIRD_PARTY_LICENSES.md:42` 亦明示构建工具不在其范围。

### 7.2 THIRD_PARTY_LICENSES.md 与分目标链接集

将文件三张表与 `cargo tree` 四目标实测（1.3）对照：

- Windows ARM64 表（`:9-15`，6 项）与 aarch64 链接集完全一致；
  x64 注（`:16`）正确写明以 `windows_x86_64_msvc` 替换
  `windows_aarch64_msvc`，与 x86_64 实测一致；
- Android 表（`:22-25`，4 项）与 aarch64-linux-android 实测一致
  （`libc` 已从 v0.1.0 的「未链接」表中移入此节，正确）；
- 全部 SPDX 字符串与 `cargo metadata` 一致；17 个外部包在文件中
  无一遗漏、无一多出（去重后恰为 lock 的 17 个外部包）。

**唯一不一致（S-5，低）**：`windows_x86_64_msvc` 同时被
`:16` 列为 x64 链接集成员、又出现在 `:27` 标题为
「未链接进任一正式产物」的表中（`:39`）。按 x64 正式产物口径，
该行应从未链接表移出（移出后该表为 9 项而非 10 项），
或在标题中注明例外。属文档分类错误，不影响许可覆盖完整性。

另注意 release 流水线对该文件是「用已提交版本」
（`release.yml:510-513` 注释与 `cp` 步骤），不重新生成——
发版时维护者须确保其内容与当次 tag 的 lock 一致，
本版经核对一致。建议在流水线加一条机器断言：
THIRD_PARTY 去重后的 crate 集 == lock 外部包集，且 SBOM 无 `NOASSERTION`（S-7），
把「人工确保」升级为门禁。

---

## 附：本审查实际运行的只读命令

- `git diff --stat / --name-status / 2243b63..9b607ec`（含
  `-- crates/passgen-core crates/passgen-windows` 空 diff 确认）
- `cargo tree --locked`（5 个目标组合）、`cargo metadata --locked --offline`、
  `cargo audit --deny warnings`（1650 advisories / 20 包 / 退出码 0）
- `git ls-remote` 复核 13 个 action pin 的 tag↔SHA 与 dtolnay stable 头
- `python scripts/release/generate-sbom.py Cargo.lock <临时目录输出>`（17 组件）
- rg 系列：`uses:` 计数与 SHA 形匹配、`androidx`、网络面关键词、
  三处 Windows 安全机制的行号定位

未运行 `cargo deny`（本机未安装，见 1.4）、未运行 Gradle/Android 构建
（本机无 Android SDK，见第 2 节限定）、未触发任何 CI。
