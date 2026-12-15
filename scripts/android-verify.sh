#!/usr/bin/env bash
# android-verify.sh -- static verification of a built PassGen-Next APK (CI, ubuntu).
#
# Usage:
#   scripts/android-verify.sh --apk <path-to.apk> --expect-abi <arm64-v8a|x86_64>
# Compatibility: release.yml invokes this script with a single positional
# argument (`bash scripts/android-verify.sh <apk>`, arm64 release APK).
# A bare positional <apk> [abi] is therefore also accepted; without an
# explicit ABI it defaults to arm64-v8a and says so in the output.
#
# Checks (each reported PASS/FAIL; any failure makes the exit code non-zero):
#   1. APK file exists and is a readable zip.
#   2. lib/<expect-abi>/libpassgen_android.so present, and no other .so
#      anywhere under lib/ (per-ABI splits, never universal; exactly one
#      JNI library ships in this app).
#      For an x86_64 emulator/test build, pass --expect-abi x86_64; the same
#      single-ABI rule then applies in the other direction.
#   3. zipalign -c -P 16 -v 4 (16 KiB page alignment). The external zipalign
#      tool is required; if it is missing this is an explicit failure.
#   4. Zero permissions: `aapt2 dump permissions` must not list any
#      android.permission.* entry. ACCESS_NETWORK_STATE counts too: the
#      requirement is zero declared permissions, so any hit fails.
#   5. apksigner verify --print-certs: certificate SHA-256 is printed for
#      the record only. No expected fingerprint is hard-coded here; the
#      release workflow records/owns the expected release fingerprint.
#   6. ELF check on the extracted .so: the maximum p_align over PT_LOAD
#      program headers must be >= 16384 (16 KiB page support). Uses
#      llvm-readelf/readelf when available; otherwise falls back to a small
#      python3 ELF parser embedded below. If neither is available, fail.
#
# This script intentionally embeds no credential values of any kind.
# It never modifies the APK. Exit codes: 0 = all checks pass,
# 1 = at least one check failed, 2 = usage error.

set -u
set -o pipefail

APK=""
EXPECT_ABI=""
POSITIONAL=0

usage() {
    echo "usage: $0 --apk <path> --expect-abi <arm64-v8a|x86_64>" >&2
}

while [ $# -gt 0 ]; do
    case "$1" in
        --apk)
            [ $# -ge 2 ] || { usage; exit 2; }
            APK="$2"; shift 2 ;;
        --apk=*)
            APK="${1#--apk=}"; shift ;;
        --expect-abi)
            [ $# -ge 2 ] || { usage; exit 2; }
            EXPECT_ABI="$2"; shift 2 ;;
        --expect-abi=*)
            EXPECT_ABI="${1#--expect-abi=}"; shift ;;
        -h|--help)
            usage; exit 2 ;;
        *)
            POSITIONAL=1
            if [ -z "$APK" ]; then
                APK="$1"
            elif [ -z "$EXPECT_ABI" ]; then
                EXPECT_ABI="$1"
            else
                echo "FAIL: too many positional arguments: $1" >&2
                usage; exit 2
            fi
            shift ;;
    esac
done

if [ -z "$EXPECT_ABI" ] && [ "$POSITIONAL" -eq 1 ]; then
    EXPECT_ABI="arm64-v8a"
    echo "INFO: positional invocation without ABI; defaulting --expect-abi to arm64-v8a (release flow). Pass --expect-abi explicitly for other builds."
fi

case "$EXPECT_ABI" in
    arm64-v8a|x86_64) ;;
    *)
        echo "FAIL: --expect-abi must be arm64-v8a or x86_64 (got: '${EXPECT_ABI}')" >&2
        usage; exit 2 ;;
esac
if [ -z "$APK" ]; then
    echo "FAIL: --apk is required" >&2
    usage; exit 2
fi

FAIL_COUNT=0
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; FAIL_COUNT=$((FAIL_COUNT + 1)); }
note() { echo "INFO: $*"; }

echo "== android-verify =="
echo "INFO: apk=$APK expect-abi=$EXPECT_ABI"

# --- Check 1: file exists -------------------------------------------------
if [ -f "$APK" ] && [ -r "$APK" ]; then
    pass "apk exists and is readable"
else
    fail "apk not found or not readable: $APK"
    echo "RESULT: FAIL ($FAIL_COUNT failing check(s))" >&2
    exit 1
fi

# unzip is needed for checks 2 and 6 (entry listing / extraction).
if ! command -v unzip >/dev/null 2>&1; then
    fail "unzip not found in PATH (required for entry listing and extraction)"
    echo "RESULT: FAIL ($FAIL_COUNT failing check(s))" >&2
    exit 1
fi

# Entry list: prefer compact names (-Z1); fall back to parsing -l output.
ENTRIES=""
if ! ENTRIES="$(unzip -Z1 "$APK" 2>/dev/null)"; then
    # Entry lines start with the numeric uncompressed length; header and
    # footer lines do not, and the entry name is the last field.
    ENTRIES="$(unzip -l "$APK" 2>/dev/null | awk '$1 ~ /^[0-9]+$/ && NF>=4 {print $NF}')"
fi
if [ -z "$ENTRIES" ]; then
    fail "apk is not a readable zip archive"
    echo "RESULT: FAIL ($FAIL_COUNT failing check(s))" >&2
    exit 1
fi
pass "apk is a readable zip archive"

# --- Check 2: single-ABI native library -----------------------------------
EXPECTED_SO="lib/$EXPECT_ABI/libpassgen_android.so"
if printf '%s\n' "$ENTRIES" | grep -Fxq "$EXPECTED_SO"; then
    pass "expected native library present: $EXPECTED_SO"
else
    fail "expected native library missing: $EXPECTED_SO"
fi

# Any other .so at all is unexpected: other ABI directories would break
# the per-ABI split contract, and this app ships exactly one JNI library.
OTHER_SOS="$(printf '%s\n' "$ENTRIES" \
    | grep -E '^lib/[^/]+/[^/]+\.so$' \
    | grep -vx "$EXPECTED_SO" || true)"
if [ -n "$OTHER_SOS" ]; then
    fail "unexpected native libraries present (only $EXPECTED_SO is allowed):"
    printf '%s\n' "$OTHER_SOS" | sed 's/^/INFO:   extra: /'
else
    pass "no native libraries other than $EXPECTED_SO"
fi

# --- Check 3: zipalign 16 KiB ---------------------------------------------
if command -v zipalign >/dev/null 2>&1; then
    ZIPALIGN_OUT="$(zipalign -c -P 16 -v 4 "$APK" 2>&1)"
    ZIPALIGN_RC=$?
    if [ "$ZIPALIGN_RC" -eq 0 ]; then
        pass "zipalign -c -P 16 -v 4 succeeded"
    else
        fail "zipalign -c -P 16 -v 4 failed (rc=$ZIPALIGN_RC)"
        printf '%s\n' "$ZIPALIGN_OUT" | tail -n 20 | sed 's/^/INFO:   /'
    fi
else
    fail "zipalign not found in PATH (install Android build-tools; checked -c -P 16 -v 4)"
fi

# --- Check 4: zero permissions --------------------------------------------
if command -v aapt2 >/dev/null 2>&1; then
    PERMS_OUT="$(aapt2 dump permissions "$APK" 2>&1)"
    PERMS_RC=$?
    if [ "$PERMS_RC" -ne 0 ]; then
        fail "aapt2 dump permissions failed (rc=$PERMS_RC)"
        printf '%s\n' "$PERMS_OUT" | tail -n 20 | sed 's/^/INFO:   /'
    elif printf '%s\n' "$PERMS_OUT" | grep -q 'android\.permission\.'; then
        fail "declared permissions found (zero-permission requirement violated):"
        printf '%s\n' "$PERMS_OUT" | grep 'android\.permission\.' | sed 's/^/INFO:   /'
    else
        pass "zero permissions declared (no android.permission.* entries)"
        printf '%s\n' "$PERMS_OUT" | sed 's/^/INFO:   aapt2: /'
    fi
else
    fail "aapt2 not found in PATH (install Android build-tools)"
fi

# --- Check 5: signature certificate (print only, no pinned fingerprint) ----
if command -v apksigner >/dev/null 2>&1; then
    CERT_OUT="$(apksigner verify --print-certs "$APK" 2>&1)"
    CERT_RC=$?
    CERT_SHA="$(printf '%s\n' "$CERT_OUT" | grep -i 'certificate SHA-256' | head -n 1 || true)"
    if [ "$CERT_RC" -eq 0 ] && [ -n "$CERT_SHA" ]; then
        pass "apksigner verify ok; $CERT_SHA"
    else
        fail "apksigner verify --print-certs failed (rc=$CERT_RC)"
        printf '%s\n' "$CERT_OUT" | tail -n 20 | sed 's/^/INFO:   /'
    fi
else
    fail "apksigner not found in PATH (install Android build-tools)"
fi

# --- Check 6: ELF PT_LOAD max p_align >= 16384 -----------------------------
TMPDIR_WORK="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_WORK"' EXIT
SO_PATH="$TMPDIR_WORK/libpassgen_android.so"
if unzip -p "$APK" "$EXPECTED_SO" > "$SO_PATH" 2>/dev/null && [ -s "$SO_PATH" ]; then
    pass "extracted $EXPECTED_SO for ELF inspection"

    READELF_BIN=""
    if command -v llvm-readelf >/dev/null 2>&1; then
        READELF_BIN="llvm-readelf"
    elif command -v readelf >/dev/null 2>&1; then
        READELF_BIN="readelf"
    fi

    MIN_ALIGN=""
    if [ -n "$READELF_BIN" ]; then
        # Program-header lines look like:
        #   LOAD 0x000000 0x0000000000000000 ... R E 0x10000
        # With -W the last field is Align (decimal or 0x-hex). Convert by
        # hand so plain awk (mawk) without strtonum() also works.
        MIN_ALIGN="$("$READELF_BIN" -l -W "$SO_PATH" 2>/dev/null | awk '
            function hexval(s,   v, i, c, d) {
                v = 0
                if (substr(s, 1, 2) == "0x" || substr(s, 1, 2) == "0X") s = substr(s, 3)
                for (i = 1; i <= length(s); i++) {
                    c = substr(s, i, 1)
                    if (c >= "0" && c <= "9") d = c + 0
                    else if (c >= "a" && c <= "f") d = 10 + (index("abcdef", c) - 1)
                    else if (c >= "A" && c <= "F") d = 10 + (index("ABCDEF", c) - 1)
                    else d = 0
                    v = v * 16 + d
                }
                return v
            }
            $1 == "LOAD" {
                a = $NF
                v = (a ~ /^0[xX]/) ? hexval(a) : a + 0
                if (seen == 0 || v < min) min = v
                seen++
            }
            END { if (seen > 0) print min + 0 }')"
        if [ -n "$MIN_ALIGN" ]; then
            note "ELF p_align via $READELF_BIN: min LOAD p_align (all PT_LOAD) = $MIN_ALIGN"
        else
            fail "could not parse any PT_LOAD segment with $READELF_BIN -l -W"
        fi
    elif command -v python3 >/dev/null 2>&1; then
        note "no llvm-readelf/readelf found; falling back to embedded python3 ELF parser"
        MIN_ALIGN="$(python3 - "$SO_PATH" <<'PYEOF'
import struct
import sys

path = sys.argv[1]
with open(path, "rb") as fh:
    data = fh.read()
if len(data) < 52 or data[:4] != b"\x7fELF":
    sys.exit("not an ELF file")
ei_class = data[4]
ei_data = data[5]
if ei_class not in (1, 2) or ei_data not in (1, 2):
    sys.exit("unsupported ELF class/encoding")
endian = "<" if ei_data == 1 else ">"
if ei_class == 2:  # ELF64
    e_phoff = struct.unpack_from(endian + "Q", data, 32)[0]
    e_phentsize = struct.unpack_from(endian + "H", data, 54)[0]
    e_phnum = struct.unpack_from(endian + "H", data, 56)[0]
    align_off_in_phdr = 48  # p_align is the last 8-byte field
else:  # ELF32
    e_phoff = struct.unpack_from(endian + "I", data, 28)[0]
    e_phentsize = struct.unpack_from(endian + "H", data, 42)[0]
    e_phnum = struct.unpack_from(endian + "H", data, 44)[0]
    align_off_in_phdr = 28  # p_align is the last 4-byte field
if e_phnum == 0xFFFF:
    sys.exit("extended program-header count (PN_XNUM) not supported by fallback parser")
min_align = None
seen = 0
for i in range(e_phnum):
    off = e_phoff + i * e_phentsize + align_off_in_phdr
    if ei_class == 2:
        p_align = struct.unpack_from(endian + "Q", data, off)[0]
        p_type = struct.unpack_from(endian + "I", data, e_phoff + i * e_phentsize)[0]
    else:
        p_align = struct.unpack_from(endian + "I", data, off)[0]
        p_type = struct.unpack_from(endian + "I", data, e_phoff + i * e_phentsize)[0]
    if p_type == 1:  # PT_LOAD
        seen += 1
        if min_align is None or p_align < min_align:
            min_align = p_align
if seen == 0:
    sys.exit("no PT_LOAD program headers found")
print(min_align)
PYEOF
)"
        PY_RC=$?
        if [ "$PY_RC" -ne 0 ] || [ -z "$MIN_ALIGN" ]; then
            fail "embedded python3 ELF parser failed (rc=$PY_RC)"
            MIN_ALIGN=""
        else
            note "ELF p_align via python3 fallback: min LOAD p_align (all PT_LOAD) = $MIN_ALIGN"
        fi
    else
        fail "neither llvm-readelf/readelf nor python3 available; cannot verify ELF alignment"
    fi

    if [ -n "$MIN_ALIGN" ]; then
        if [ "$MIN_ALIGN" -ge 16384 ] 2>/dev/null; then
            pass "ELF LOAD min p_align >= 16384 (all PT_LOAD, 16 KiB page support)"
        else
            fail "ELF LOAD min p_align = $MIN_ALIGN (< 16384; 16 KiB page support missing)"
        fi
    fi
else
    fail "could not extract $EXPECTED_SO from the APK (see ABI check above)"
fi

# --- Summary ---------------------------------------------------------------
if [ "$FAIL_COUNT" -eq 0 ]; then
    echo "RESULT: PASS (all checks succeeded)"
    exit 0
fi
echo "RESULT: FAIL ($FAIL_COUNT failing check(s))" >&2
exit 1
