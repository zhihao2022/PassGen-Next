# R3 静态审查（第二批）：ABI / 签名 / CI 发布流程

- 基线：`9b607ec`（审查时 `HEAD` 一致）
- 范围：`.github/workflows/release.yml`、`.github/workflows/android.yml`、
  `android-app/app/build.gradle.kts`、`scripts/android-verify.sh`、
  `scripts/android/check-native-libs.sh`、`scripts/release/generate-sbom.py`、
  `.github/release-notes.md`
- 方法：只读静态审查 + `gh api` pin 复核 + SBOM 脚本本地试跑（输出到仓库外临时目录）。
  未读取仓库外签名目录，未接触/输出任何密钥值；仅核对 CI Secrets 名称与流程。

## 结论（置顶）

> **未发现确定性的 release 阻断项。** 签名 fail-closed、普通 CI 不接触 release secrets、
> keystore 不进 artifact、publish 资产恰为正式八件等方面均成立；
> 最坏情况下现有缺口表现为构建/校验失败（fail-closed），不会静默发布未签名或错 ABI 资产。
> 以下 3 项为建议在正式打 tag 前处理的中风险项（首跑可用性 / 校验完整性），其余为低风险加固。

| 编号 | 严重度 | 问题 | 位置 | 最小修复 |
|---|---|---|---|---|
| R3-01 | 中 | release 只建 arm64 `.so`，但 splits 含 x86_64；空 ABI split 的 AGP 行为未经本机实跑确认 | `release.yml:330`、`build.gradle.kts:84` | cargo-ndk 改双 ABI（与 `android.yml:118` 一致），仍只挑/传 arm64 |
| R3-02 | 中 | 16KB 的 ELF 层在 release 路径可跳过且只查 max p_align | `release.yml:434-444`、`android-verify.sh:299-304` | android-verify 改必跑；ELF 改“所有 PT_LOAD ≥16384” |
| R3-03 | 中 | 签名证书指纹只记录未钉扎比对，与脚本注释承诺不一致 | `release.yml:408-410`、`android-verify.sh:23-25` | 公开指纹（非密钥）作 env，`apksigner` 输出与之比对 |
| R3-04 | 低 | keystore 先以默认 umask 创建再 `chmod 600`，有短暂窗口 | `release.yml:311-312` | 解码前 `umask 077` |
| R3-05 | 低 | publish 用 glob 且无最终资产白名单断言；publish checkout 默认持久化写 token | `release.yml:470`、`release.yml:544` | 发布前断言恰 8 件；checkout 加 `persist-credentials: false` |
| R3-06 | 低 | 发布说明版本号靠人工维护，工作流不校验与 tag 一致 | `release-notes.md:1`、`release.yml:544` | verify-version 增加 notes 含 tag 版本断言 |
| R3-07 | 低 | Gradle 签名门只看 base64 非空，空白/缺密码在下游才失败 | `build.gradle.kts:19-20`、`release.yml:251-252` | 检查改 trim 后非空，或 Gradle 端齐全才启用 |
| R3-08 | 低 | SBOM 边界：git 源许可静默 NOASSERTION、同名同版不同源去重、表达式不校验 | `generate-sbom.py:106-144,183-186` | publish 断言 registry 源无 NOASSERTION；去重键含 source |
| R3-09 | 低 | proguard mapping / JNI 符号仅在 android.yml 覆盖，release job 本身不查 | `release.yml:390-429` | release 校验步补 mapping 类名 grep（可顺带补 JNI 符号） |
| R3-10 | 信息 | 两工作流工具链 action 版本不一致（均已 pin，非漏洞） | 见 §5 | 可选：对齐 pin 使 CI 路径与 release 路径一致 |

---

## 1. Secrets 缺失时正式发布是否 fail-closed — 通过（低风险残余 R3-07）

- `release.yml:56-58` 仅 `push.tags: v*.*.*` 触发，无 `workflow_dispatch`/PR 触发面。
- android job 第一步即检查（`release.yml:243-260`），在 checkout（`:262`）之前：
  四个 secret 以 env 注入（`:245-248`，仅名称），`[ -z "${!name:-}" ]` 逐个判空，
  缺失只打印名称（`:257`）并 `exit 1`（`:258`）。
- Gradle 端（`build.gradle.kts:19-20,52-74`）：`hasReleaseSigning` 仅当
  `ANDROID_KEYSTORE_BASE64` 非空才创建 release signingConfig；无签名时
  `signingConfig = null`（`:73`），**不回退 debug key**（debug 签名 AGP 只作用于 debug 变体，
  release job 只跑 `assembleRelease`，`release.yml:353`）。路径缺失时 `error()`（`:24-27`），fail-closed。
- 双重兜底：挑包步拒绝 `-unsigned` 后缀（`release.yml:378-382`），
  内联校验 `apksigner verify` 对未签名包非零退出（`:408`，`set -e` 下终止 job）。
- publish 的 `needs`（`:461`）含 android-arm64，任一构建失败 publish 不运行（§4）。

残余（低，R3-07）：release 首检用 `-z`（`:252`）不 trim，纯空白值能通过首检、
在 Gradle 的 `isNullOrBlank()`（`build.gradle.kts:20`）处被判无签名，
最终仍被 `-unsigned` 拒绝与 `apksigner` 拦下——只是失败更晚。
另外 Gradle 门只看 base64（`:20`），密码/别名缺失时是“尝试签名并失败”而非提前报错，
同样不回退。最小修复：首检 trim 后判空；或 Gradle 端 base64 存在时要求四项齐全。

## 2. 普通 PR/push 的 android.yml 永不接触 release secrets — 通过

- 全仓 grep `secrets.` 仅 11 处，全部在 `release.yml`（`:245-248,307,347-350,533,543`）；
  `android.yml` **零处**引用 `secrets.*`。其触发面为 push/PR（路径过滤）与
  `workflow_dispatch`（`android.yml:11-30`），顶层权限 `contents: read`（`:32-33`）。
- 全局 env 只有 NDK 版本与 `RUSTFLAGS`（`:35-39`），Gradle 步不注入
  `ANDROID_KEYSTORE_BASE64`，故 `hasReleaseSigning=false`，release 产物为未签名测试包
  （文件头 `:4-7` 与 `:139-148` 注释）。
- 模拟器 x86_64 测试包用 debug keystore 临时重签名（`:184-207`，口令为仓库内公开的
  debug 证书口令、非 release 密钥），文件名与 artifact 名均标 `-test-debugsigned`
  （`:205,263-268`），不可能与正式签名混淆；`android.yml` 全程无 `continue-on-error`（`:9`）。

## 3. keystore 临时文件权限/清理、artifact 路径、base64 回显 — 通过（低风险 R3-04）

- 解码步（`release.yml:305-313`）：`printf '%s'`（bash 内置，不经进程参数）管道喂
  `base64 -d > "$dest"`，全步无 `set -x`、无 echo 值；`test -s` 仅判非空。
  与之对照，android.yml 的 `set -eux` 步不持有任何 secret（§2）。
- 落点 `$RUNNER_TEMP/passgen-release.keystore`（`:310`），与 Gradle 默认（`build.gradle.kts:23`）
  和构建步显式 `ANDROID_KEYSTORE_PATH`（`:352`）一致；构建用 `--no-daemon`（`:353`），
  避免密码滞留 daemon。
- 清理：`if: always()` 的 `rm -f`（`:455-457`）在失败时也执行，runner 结束销毁（`:453-454` 注释）。
- artifact 路径清单核对（全部 `release-staging/` 或显式测试文件，均无 keystore）：
  `release.yml:170-174`（windows-arm64 单 exe）、`:217-221`（windows-x64 单 exe）、
  `:447-451`（android：`release-staging/`）；`android.yml:264-268`（单个测试 APK）、
  `:272-279`（日志/证书文本，`if-no-files-found: warn` 的诊断 artifact）。
  keystore 在 workspace 外的 `$RUNNER_TEMP`，从不拷入 `release-staging`，无进入 artifact 的路径。

残余（低，R3-04）：重定向先以默认 umask 建文件、随后才 `chmod 600`（`:311-312`），
窗口极短且 runner 为单任务临时环境。最小修复：步首加 `umask 077` 再解码。

## 4. publish 权限 / needs / 重复创建 / 资产清单 — 通过（低风险 R3-05）

- 权限最小化：顶层 `contents: read`（`:61-62`），三构建 job 与 verify job 均只读
  （`:68-69,131-132,180-181,227-228`），仅 publish 为 `contents: write`（`:465-466`），
  其余权限按 GitHub 语义为无；publish 不注入任何签名 secret，仅 `GITHUB_TOKEN`（`:533,543`）。
- needs 完整性：publish `needs: [windows-arm64, windows-x64, android-arm64]`（`:461`），
  三者又各自 `needs: [verify-version]`（`:129,178,225`，传递完整）；
  verify-version 校验 tag↔Cargo↔versionName/versionCode（`:75-124`）。
- 重复创建保护：创建前 `gh release view` 存在即退（`:531-539`），
  且 `gh release create` 无 `--clobber`（`:544`），检查与创建间的 TOCTOU 窗口中
  第二次创建会被 API 以“已存在”拒绝，不会静默覆盖。
- 资产恰为八件（逐文件溯源）：windows 两侧各 staging 单个改名 exe（`:165,212`）；
  android staging 含改名 APK（`:384`）、`sbom-android-dependencies.txt`（`:360`）、
  `apksigner-cert.txt`（`:408`）、`zipalign-check.txt`（`:407`）、`aapt2-permissions.txt`（`:411`）；
  publish 下载三 artifact 到 `release-assets`（`:482-500`），删两件 CI 文本（`:505`），
  再加 `sbom-rust.cdx.json`（`:508`）、`THIRD_PARTY_LICENSES.md`（`:513`）、
  仅覆盖三件套的 `SHA256SUMS.txt`（`:522-526`），最终 `release-assets/*`（`:544`）恰为
  三件套 + SHA256SUMS + 双 SBOM + THIRD_PARTY_LICENSES + apksigner-cert，共 8 件。
  x86_64 测试 APK 只留在 `build/outputs`（§6），不进 staging/artifact/Release，
  与 `release-notes.md:11-21,38` 的资产表一致。

残余（低，R3-05）：publish 对最终 glob 无白名单/计数断言——若生成步漏产
`apksigner-cert.txt` 会静默只发 7 件（三件套缺失会被 `sha256sum` 拦下、THIRD_PARTY/SBOM 缺失会被
`cp`/生成步拦下，唯 cert 无人校验）。另 publish 的 checkout（`:470`）默认持久化写 token，
而后续 `gh` 用的是 env `GH_TOKEN`，token 持久化无必要。最小修复：创建前断言
`release-assets` 文件名集合恰等于按 tag 构造的 8 件期望清单；checkout 加 `persist-credentials: false`。

## 5. Pin 的 SHA 与 tag 注释一致性 — 通过（抽查 9 处一致；信息项 R3-10）

实查（`gh api`，annotated tag 取 peeled commit）与工作流 pin 逐字一致：

| action | pin（行） | tag 注释 | peeled SHA 核对 |
|---|---|---|---|
| actions/checkout | `11d5960a…`（release:71 等） | v4.4.0 | ✅ 一致 |
| actions/upload-artifact | `ea165f8d…`（release:170 等） | v4.6.2 | ✅ 一致 |
| actions/download-artifact | `d3f86a10…`（release:483 等） | v4.3.0 | ✅ 一致 |
| android-actions/setup-android | `be39fa83…`（release:274） | v4.0.4 | ✅ 一致 |
| actions/setup-java | `d1374f8a…`（release:265） | v6.3.0 | ✅ 一致 |
| gradle/actions/setup-gradle | `e8fca55a…`（release:334） | v6.5.0 | ✅ 一致（annotated tag 对象 `d9d69bd5…` 解引用） |
| taiki-e/install-action | `062d8285…`（release:289） | v2.91.1 | ✅ 一致 |
| dtolnay/rust-toolchain | `e3de266d…`（release:139 等） | stable | ✅ 与审查时 `heads/stable` 一致 |
| reactivecircus/android-emulator-runner | `a421e438…`（android:211） | v2.38.0 | ✅ 一致（annotated tag 解引用） |

release.yml 全部 19 个 `uses:` 与 android.yml 全部 `uses:` 均为完整 40 位 SHA + 行尾 tag 注释，
维护纪律见 `release.yml:15-26`，Dependabot 周更 github-actions（`.github/dependabot.yml:3-6`）。
唯 dtolnay 例外：action 代码钉在 stable 分支 commit，但 `toolchain: stable` 输入使实际 rustc 随运行时
“当前 stable”浮动（`release.yml:22-26,141` 已声明）——可复现性弱于完全钉死，属有意取舍，记信息项。

信息项（R3-10）：两工作流的 setup-java（v6.3.0 vs v4.9.1）、setup-android（v4.0.4 vs v3.2.2）、
setup-gradle（v6.5.0 vs v4.4.4）版本不齐；NDK 锁值一致（`28.2.13676358`：release:280 与 android:64）。
均已 pin、非漏洞，但 CI 测试路径与 release 构建路径的 SDK 搭建工具并不完全同版。
可选修复：对齐三处 pin，使“CI 测过的路径”与“发布路径”一致。

## 6. ABI splits 与 cargo-ndk 双 ABI / 只建 arm64 的后果 — 误传不会发生（中风险 R3-01）

- splits 定义为 arm64-v8a + x86_64、无 universal（`build.gradle.kts:80-87`），且不写死 abiFilters（`:46-48`）。
- 对照：android.yml 双 ABI 构建（`:118-122`）+ `check-native-libs.sh` 强制双 ABI 共存（脚本 `:40-46`）；
  release 只建 arm64：`cargo ndk -t "$ANDROID_ABI"`（`release.yml:330`，且有 `test -f` 断言 `:331`），
  仓库未提交任何 jniLibs `.so`（`git ls-files` 为空），随后 `assembleRelease`（`:353`）按 splits 配置出包。

分析：AGP 对“已配置但无对应 `.so` 的 ABI split”会产出无 `.so` 的 split APK 而非必然报错
（公开案例中同一行为下 assemble 成功、split 内缺库），本审查环境无 Android SDK 未能实跑确认
AGP 8.7.3 的具体表现，故定中风险“首跑不确定性”而非已证实阻断：
最坏情形是 `assembleRelease` 非零退出 → fail-closed、publish 不运行（只是发布延迟）；
**误传情形可排除**——挑包步只在 release 输出目录按 `*arm64-v8a*.apk` 查找（`:370`）、
要求恰 1 个（`:373-376`）、拒绝 `-unsigned`（`:378-382`）、只把该包改名拷入 staging（`:384`）；
内联校验再断言 staged APK 的 `.so` 清单恰为唯一的 arm64 库（`:422-426`）；
无 `.so` 的 x86_64 包留在 `build/outputs`，upload 路径仅 `release-staging/`（`:450`），
publish 只下载 android-arm64 artifact（`:497-500`）。

最小修复（建议打 tag 前）：`release.yml:330` 改为同时 `-t arm64-v8a -t x86_64`
（与 `android.yml:118` 逐字对齐），让 release 路径与已测 CI 路径完全一致，仍只挑/传 arm64；
或改用单 ABI 的 assemble 任务（需先验证 AGP 任务名）。前者改动最小。

## 7. 16KB 对齐三层在 release 路径是否齐全 — L1/L3 齐全，L2 部分缺失（中风险 R3-02）

| 层 | 内容 | android.yml 路径 | release 路径 |
|---|---|---|---|
| L1 RUSTFLAGS | `-Wl,-z,max-page-size=16384` | 全局 env `:39`，作用于 `:118` | job env `:239`，作用于 cargo-ndk `:330` ✅ |
| L2 ELF 校验 | `check-native-libs.sh`：所有 LOAD 段 ≥16384 + JNI 符号（脚本 `:58-74`） | `:126-129` 在打包前执行 ✅ | **未调用**；替代为 android-verify 的 ELF 检查（见下）⚠️ |
| L3 zipalign -P 16 | `zipalign -c -P 16` | `:156,192,202` | 内联 `:407`（`set -e`，fail-closed）✅ 及 android-verify `:150` |

- L1：release 与 android.yml 的 RUSTFLAGS 逐字一致（`release.yml:239` 对 `android.yml:39`），
  且 NDK r28 本身默认 16K（`check-native-libs.sh:3-4`），实际对齐概率高。
- L2 缺口有二：(a) release 的 android-verify 调用是条件式——脚本不存在时只警告跳过
  （`release.yml:434-444`），内联“权威校验”本身不含任何 ELF p_align 检查，
  删脚本即丢 L2；(b) android-verify 只要求 **max** PT_LOAD p_align ≥16384（`:299-304`），
  弱于 check-native-libs 的“**每个** LOAD 段 ≥16384”（脚本 `:58-63`）：
  某段 4096、另段 16384 的 `.so` 能过前者、过不了后者，却会在 16KB 设备上加载失败。
  且 release 路径无 JNI `Java_` 符号检查（见 R3-09）。
- L3 另有 AGP 侧支撑：`useLegacyPackaging = false`（`build.gradle.kts:97`）使 `.so` 未压缩对齐入包，
  签名后由 `:407` 复验。

最小修复：把 android-verify 改为必跑（缺文件直接 `exit 1`，去掉 `:442-444` 的跳过分支）；
并把其 ELF 判定收紧为所有 PT_LOAD ≥16384（与 `check-native-libs.sh:58-63` 同口径），
或在 release 内联校验（`:417-428` 的 python 段）补同样的全段检查。

## 8. SBOM 脚本离线许可解析的正确性边界 — 当前快照通过（低风险 R3-08）

- 离线纯度成立：仅用标准库读 Cargo.lock 与本地 registry 缓存
  （`src/*/name-version/Cargo.toml` 优先、其次 `.crate` 内存解 tar，`:9-20,106-132`），
  无网络访问（`urllib.parse.quote` 仅做 purl 编码，`:187-189`）。publish 先
  `cargo fetch --locked`（`release.yml:480`）——无 `--target` 时 Cargo 文档明示抓取全部目标依赖，
  故 lock 中的 windows/wasi 等跨目标包亦入缓存。审查者本地试跑（输出至仓库外）：
  17 个外部组件全部解析出 MIT/Apache-2.0 系表达式，NOASSERTION 为 0，
  与“当前 lock 17 个包全部来自 crates.io”的核对一致。
- workspace/路径成员（无 `source`）被排除（`:175-178`）✅；purl 对 `+` 等字符正确转义（`:187-189`）。

边界（均低风险，当前快照未命中）：
(a) git 源依赖：`source` 非空会被收入（`:176`），但许可查找只走 registry（`:106-132`），
    git 依赖必然 NOASSERTION 且静默（`:144`）；(b) 去重键仅 `(name, version)`（`:183-186`），
    同名同版不同源会被合并；(c) SPDX 表达式原样透传、不做合法性校验（`:22-26,135-141`），
    逗号切分（`:50-71`）会把旧式双许可改为多个 CycloneDX 条目（语义有损，已在文档声明），
    括号不平衡时深度下限逻辑（`:63-64`）会整段透传坏表达式；
(d) `license-file` 只写为非 SPDX 的 `name`（`:142-143`）；(e) manifest 解析异常被吞为
    `(None, None)`（`:91-94`）→ NOASSERTION，且 publish 步（`release.yml:508`）不计数不断言；
(f) 清单为 lock 并集（含 i686/gnu/wasi 等未随任何 shipped 产物发布的包，`:169-199`），
    属过度包含（合规上保守，但消费者扫描结果会偏大）。

最小修复：脚本打印 NOASSERTION 组件清单，publish 对 registry 源断言其为 0；
去重键改为 `(source, name, version)`。（git 源支持与 SPDX 校验可留作后续增强。）

## 附：release-notes 与 proguard 残余

- `release-notes.md` 与本版发布一致：三件套（`:11-13`）、五随附件（`:15-21`）恰为 §4 的八件，
  x86_64 不在资产内（`:38`），Windows 未签名声明（`:34`，windows job 确无 Authenticode 步）属实。
  残余（低，R3-06）：文件头 `:1` 的人工更新提醒之外，工作流对 notes 内容零校验，
  下一版本若忘改版本号，`gh release create --notes-file`（`release.yml:544`）会原样发布错版说明。
  最小修复：verify-version job 增加“notes 含当前 tag 版本串/资产名”断言。
- proguard（`build.gradle.kts:63-68` 开 minify）：mapping 保留 JNI 类名仅在
  android.yml 校验（`:176-178`），且其仪器测试跑的是 release-origin 的 x86_64 包（`:184-260`）；
  release job 自身不查 mapping、不查 `.so` 的 `Java_` 符号（低，R3-09）。
  最小修复：release 内联校验顺带 `grep` mapping.txt 中的 JNI 入口类名（产物路径在
  `app/build/outputs/mapping/release/mapping.txt`），一行即可。
- 证书身份（中，R3-03）：`android-verify.sh:23-25` 注释称“由 release workflow 持有期望指纹”，
  但 `release.yml:408-410` 只把 `apksigner --print-certs` 输出存档、从不比对钉扎值；
  若 secret 被误填为另一把密钥，全 workflow 仍会“成功发布”并附上自洽的（错误）证书文本，
  只能靠用户拿附件与文档公布值人工比对。最小修复：把正式证书 SHA-256 指纹
  （公开值，非密钥）设为 job env，在 `:408` 后规范化比对，不一致即失败。

## 审查边界声明

本报告仅覆盖任务列明的七个文件（及为核对合同而引用的同文件行号），未运行 Android 构建、
未验证真实设备/模拟器行为、未读取任何密钥值或仓库外签名目录；R3-01 的 AGP 空 split 行为、
R3-02 的实际 `.so` 段对齐结论均基于静态证据链与公开文档，首跑 CI 结果为最终判据。
