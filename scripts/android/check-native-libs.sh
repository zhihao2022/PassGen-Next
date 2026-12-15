#!/usr/bin/env bash
# 检查 cargo-ndk 构建出的 .so：
#   1) 每个 ELF LOAD 段对齐 >= 16384（16KB 页兼容；RUSTFLAGS 应设
#      -Wl,-z,max-page-size=16384，NDK r28 默认亦为 16K）
#   2) 动态符号表中至少存在一个 Java_ 前缀的 JNI 符号（llvm-nm/readelf 皆可）
# 用法: check-native-libs.sh [jniLibs目录]   默认 android-app/app/src/main/jniLibs
# 工具选择: $ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin 下的
#           llvm-readelf / llvm-nm 优先，缺失时回退系统 readelf / nm。
set -euo pipefail

JNI_DIR="${1:-android-app/app/src/main/jniLibs}"
NDK_HOME="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
LLVM_BIN=""
if [ -n "$NDK_HOME" ] && [ -d "$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin" ]; then
  LLVM_BIN="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
fi

pick() {
  # pick <llvm工具名> <系统工具名>
  if [ -n "$LLVM_BIN" ] && [ -x "$LLVM_BIN/$1" ]; then echo "$LLVM_BIN/$1";
  elif command -v "$2" >/dev/null 2>&1; then command -v "$2";
  else echo ""; fi
}
READELF="$(pick llvm-readelf readelf)"
NM="$(pick llvm-nm nm)"
if [ -z "$READELF" ] || [ -z "$NM" ]; then
  echo "ERROR: 未找到 readelf/nm（需要 NDK llvm 工具链或 binutils）" >&2
  exit 1
fi
echo "readelf=$READELF"
echo "nm=$NM"

shopt -s nullglob
SO_FILES=("$JNI_DIR"/*/*.so)
if [ "${#SO_FILES[@]}" -eq 0 ]; then
  echo "ERROR: 在 $JNI_DIR 下未找到 .so（cargo-ndk 步骤是否成功？）" >&2
  exit 1
fi

# 必须同时存在 arm64-v8a 与 x86_64 两份
for abi in arm64-v8a x86_64; do
  if [ -z "$(ls "$JNI_DIR/$abi"/*.so 2>/dev/null)" ]; then
    echo "ERROR: 缺少 ABI=$abi 的 .so" >&2
    exit 1
  fi
done

fail=0
for so in "${SO_FILES[@]}"; do
  echo "== $so"
  # LOAD 段对齐：readelf -lW 输出每行最后一列即 Align（如 0x4000）
  aligns="$("$READELF" -lW "$so" | awk '$1=="LOAD"{print $NF}')"
  if [ -z "$aligns" ]; then
    echo "ERROR: $so 未解析到 LOAD 段" >&2
    fail=1
    continue
  fi
  for a in $aligns; do
    dec=$(printf '%d' "$a")
    if [ "$dec" -lt 16384 ]; then
      echo "ERROR: $so 存在 LOAD 段对齐 $a (<16384)" >&2
      fail=1
    else
      echo "  LOAD align=$a OK"
    fi
  done
  # JNI 符号存在性（混淆后完整性另见 workflow 中 mapping.txt 核对；
  # 此处查 Rust 原始符号，proguard 不改 .so 本身）
  if ! "$NM" -D --defined-only "$so" 2>/dev/null | grep -q ' Java_'; then
    echo "ERROR: $so 动态符号中无 Java_ 前缀 JNI 符号" >&2
    fail=1
  else
    echo "  JNI Java_ symbol OK"
  fi
done

exit "$fail"
