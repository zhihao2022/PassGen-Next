#!/usr/bin/env bash
# Android Emulator 仪器测试脚本（由 android.yml 在模拟器步骤内调用）。
# 独立成文件的原因：reactivecircus/android-emulator-runner 逐行执行内嵌
# script，shell 变量无法跨行保持（run 49457049982 实测 TEST_APK 跨行丢失）；
# 单行调用本脚本后全部状态在同一 bash 进程内。
set -ex
mkdir -p test-artifacts
adb install -r "$RUNNER_TEMP/app-x86_64-release-debugsigned.apk"
echo "--- smoke launch RELEASE MainActivity ---"
adb shell am start -W -n com.zhihao2022.passgennext/.MainActivity
adb shell am force-stop com.zhihao2022.passgennext
# 功能仪器测试跑 debug 变体（release 的 R8 会裁剪测试引用的 Kotlin 标准库方法，
# 见 android.yml Debug-sign 步骤说明）；原生 .so 为同一 release 构建产物。
DEBUG_APK="$RUNNER_TEMP/app-x86_64-debug-debugsigned.apk"
test -f "$DEBUG_APK"
adb install -r "$DEBUG_APK"
# debug 变体冒烟启动：触发首次 dex 加载/验证，避免仪器进程内慢速首载表象为挂起
echo "--- smoke launch DEBUG MainActivity ---"
adb shell am start -W -n com.zhihao2022.passgennext/.MainActivity
adb shell am force-stop com.zhihao2022.passgennext
# androidTest APK 已在前一步用同一 debug 密钥重签（见 android.yml Debug-sign 步骤）
TEST_APK="$RUNNER_TEMP/app-androidtest-debugsigned.apk"
echo "androidTest apk: $TEST_APK"
test -f "$TEST_APK"
adb install -r "$TEST_APK"
adb logcat -c
# timeout 兜底：仪器进程挂起时在 10 分钟后终止 adb 客户端并走失败判定，
# 避免整场 CI 作业挂满平台上限（run 49458844879 实测无此兜底时挂 90 分钟）。
timeout 600 adb shell am instrument -w -r com.zhihao2022.passgennext.test/com.zhihao2022.passgennext.PassGenInstrumentation 2>&1 | tee test-artifacts/instrument.log
INST_STATUS="${PIPESTATUS[0]}"
sleep 2
adb logcat -d > test-artifacts/logcat.txt || true
echo "instrument exit=$INST_STATUS"
# 自定义 Instrumentation 以 finish(-1=全过 / -2=有失败) 收尾，
# am instrument 输出 INSTRUMENTATION_CODE: -1/-2 且 stream 含 passed=X/Y 与逐项 ": FAIL"。
if ! grep -q 'INSTRUMENTATION_CODE: -1' test-artifacts/instrument.log; then
  echo "::error::instrumentation not finished with INSTRUMENTATION_CODE: -1 (see instrument.log artifact)"
  grep -E 'INSTRUMENTATION_CODE|passed=|: FAIL' test-artifacts/instrument.log || true
  exit 1
fi
if grep -Eq ': FAIL$|: FAIL[[:space:]]' test-artifacts/instrument.log; then
  echo "::error::instrumentation has per-item FAIL (see instrument.log artifact)"
  exit 1
fi
if grep -q 'FAILURES' test-artifacts/instrument.log; then
  echo "::error::instrumentation reported FAILURES (see instrument.log artifact)"
  exit 1
fi
if grep -Eq 'FATAL EXCEPTION|ANR in com\.zhihao2022\.passgennext|UnsatisfiedLinkError' test-artifacts/logcat.txt; then
  echo "::error::logcat contains FATAL/ANR/UnsatisfiedLinkError (see logcat.txt artifact)"
  grep -E 'FATAL EXCEPTION|ANR in com\.zhihao2022\.passgennext|UnsatisfiedLinkError' test-artifacts/logcat.txt || true
  exit 1
fi
if [ "$INST_STATUS" -ne 0 ]; then
  echo "::error::am instrument exited non-zero: $INST_STATUS"
  exit 1
fi
echo "emulator instrumentation completed without FAILURES/FATAL"
