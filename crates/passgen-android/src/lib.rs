//! Android JNI bridge for PassGen-Next.
//!
//! The shared library is `libpassgen_android.so`
//! (`System.loadLibrary("passgen_android")` on the Kotlin side) and
//! exposes exactly two JNI entry points for the Kotlin class
//! `com.zhihao2022.passgennext.PassGenNative`:
//!
//! - `Java_com_zhihao2022_passgennext_PassGenNative_generate`
//! - `Java_com_zhihao2022_passgennext_PassGenNative_entropyBits`
//!
//! These are the JNI *short* symbol names
//! (`Java_` + fully-qualified class name with `.`/`_` escaped as `_`
//! + `_` + method name). The long (signature-suffixed) form is not
//!   needed because neither method is overloaded.
//!
//! On the Kotlin side
//! both are `@JvmStatic external fun`s in an `object`: `@JvmStatic`
//! generates a static forwarder on the host class `PassGenNative`,
//! so the symbols above bind to that host class, whose fully
//! qualified name is exactly the one encoded in the symbols.
//!
//! Agreed failure signalling (no Java exception is thrown from here):
//! `generate` returns null and `entropyBits` returns `NaN`. The
//! Kotlin side translates those into its own error handling.
//! `ThrowNew` is therefore deliberately *not* used: throwing a
//! pending Java exception *and* returning the null/`NaN` signal
//! would double-signal the same failure. The two JNI functions
//! actually called, `NewByteArray` and `SetByteArrayRegion`, have
//! existed since JNI 1.1, so no newer JNI version is assumed.
//!
//! Nothing in this crate logs anything, and no error path returns a
//! password or any random bytes: failures only ever produce null
//! (`generate`) or `NaN` (`entropyBits`).

// JNI type names (`jint`, `jbyteArray`, ...) keep their C spelling.
#![allow(non_camel_case_types)]

use std::ffi::c_void;
use std::ptr;

use passgen_core::Config;

// ---------------------------------------------------------------------------
// Minimal hand-written JNI FFI types (no `jni` crate).
//
// Kotlin `Int` maps to `jint`, `Boolean` to `jboolean` (u8: 0 is
// false, any non-zero value is true) and `Double` to `jdouble`.
// ---------------------------------------------------------------------------

pub type jint = i32;
pub type jsize = i32;
pub type jboolean = u8;
pub type jbyte = i8;
pub type jdouble = f64;

/// Opaque JNI object reference. The JVM owns the referent; Rust code
/// only ever passes these pointers back to the JVM within the same
/// native call and never dereferences them.
#[repr(C)]
pub struct _jobject {
    _private: [u8; 0],
}

pub type jobject = *mut _jobject;
pub type jclass = *mut _jobject;
pub type jbyteArray = *mut _jobject;

/// `JNIEnv`: in C this is a struct whose first (only) field is a
/// pointer to the JVM's function table for the current thread.
#[repr(C)]
pub struct JNIEnv {
    functions: *const JNINativeInterface,
}

/// The subset of the `JNINativeInterface` vtable this crate calls,
/// laid out at their standard JNI indices (`ExceptionClear` at index
/// 16, `NewByteArray` at index 176, `SetByteArrayRegion` at index 208).
/// All other slots are padding pointer-sized placeholders that are
/// never called.
#[repr(C)]
#[allow(dead_code)]
struct JNINativeInterface {
    // Indices 0..=15 (includes `ThrowNew` at 13, unused here).
    _padding_before_exception_clear: [*const c_void; 16],
    exception_clear: Option<unsafe extern "C" fn(*mut JNIEnv)>,
    // Indices 17..=175.
    _padding_before_new_byte_array: [*const c_void; 159],
    new_byte_array: Option<unsafe extern "C" fn(*mut JNIEnv, jsize) -> jbyteArray>,
    // Indices 177..=207.
    _padding_before_set_byte_array_region: [*const c_void; 31],
    set_byte_array_region:
        Option<unsafe extern "C" fn(*mut JNIEnv, jbyteArray, jsize, jsize, *const jbyte)>,
}

// Compile-time checks that the layout above really puts the used
// slots at JNI indices 16, 176 and 208 on this platform.
const _: () = assert!(
    std::mem::offset_of!(JNINativeInterface, exception_clear) == 16 * std::mem::size_of::<usize>()
);
const _: () = assert!(
    std::mem::offset_of!(JNINativeInterface, new_byte_array) == 176 * std::mem::size_of::<usize>()
);
const _: () = assert!(
    std::mem::offset_of!(JNINativeInterface, set_byte_array_region)
        == 208 * std::mem::size_of::<usize>()
);

// ---------------------------------------------------------------------------
// Pure parameter validation / Config mapping (host-testable, no JNI).
// ---------------------------------------------------------------------------

/// Map raw JNI parameters to a [`Config`], or `None` if the length is
/// unusable. Parameters are treated as untrusted:
///
/// - a negative `length` is rejected *before* any conversion to
///   `usize`;
/// - `length > 256` is rejected at this JNI layer as a defensive
///   bound, and the authoritative core range
///   `MIN_LENGTH..=MAX_LENGTH` (4..=128, via
///   [`passgen_core::MIN_LENGTH`] / [`passgen_core::MAX_LENGTH`]) is
///   enforced as well, so e.g. 129 and 3 are also `None`;
/// - booleans are interpreted as `!= 0` (the JVM normally passes
///   only 0/1, but that is not assumed).
///
/// A `Some` result only means "length in range and flags mapped";
/// deeper constraints (empty charset, unsatisfiable `requireEach`)
/// are still validated by `passgen_core::validate` inside
/// `generate`/`entropy_bits`.
fn build_config(
    length: jint,
    include_upper: jboolean,
    include_lower: jboolean,
    include_digits: jboolean,
    include_symbols: jboolean,
    exclude_ambiguous: jboolean,
    require_each: jboolean,
) -> Option<Config> {
    if !(0..=256).contains(&length) {
        return None;
    }
    let length = usize::try_from(length).ok()?;
    if !(passgen_core::MIN_LENGTH..=passgen_core::MAX_LENGTH).contains(&length) {
        return None;
    }
    Some(Config {
        length,
        include_upper: include_upper != 0,
        include_lower: include_lower != 0,
        include_digits: include_digits != 0,
        include_symbols: include_symbols != 0,
        exclude_ambiguous: exclude_ambiguous != 0,
        require_each_type: require_each != 0,
    })
}

/// Overwrite every byte with zero. Used for the transient `Vec<u8>`
/// copy of a generated password once it has been copied into the
/// Java `byte[]`. (This crate may not depend on the `zeroize` crate
/// directly — its only dependency is `passgen-core` — so the clear
/// is done explicitly here; the `black_box` keeps the overwrite from
/// being treated as a dead store.) The original password string is
/// a `Zeroizing<String>` and wipes itself on drop.
fn zeroize_bytes(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes.as_ptr());
}

// ---------------------------------------------------------------------------
// JNI call helpers — the only `unsafe` call sites in this crate.
// ---------------------------------------------------------------------------

/// Call the JNI `NewByteArray` function through the vtable.
///
/// # Safety
/// `env` must be null (handled) or a valid `JNIEnv*` handed to this
/// native method by the JVM for the calling thread, and must only be
/// used on that thread for the duration of this call. The `JNIEnv*`
/// and the returned local reference are owned/managed by the JVM;
/// the reference is used only within this native call.
unsafe fn jni_new_byte_array(env: *mut JNIEnv, len: jsize) -> jbyteArray {
    if env.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: per the caller contract above, `env` points to a valid
    // `JNIEnv` whose first field is the thread's JNI function table.
    let vtable = unsafe { (*env).functions };
    if vtable.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: `vtable` is the JVM-provided function table (see
    // above); the slot is only invoked when the JVM populated it.
    match unsafe { (*vtable).new_byte_array } {
        // SAFETY: same premises as above; `env` is used only on the
        // calling thread during this call.
        Some(func) => unsafe { func(env, len) },
        None => ptr::null_mut(),
    }
}

/// Call the JNI `ExceptionClear` function through the vtable to drop
/// any pending Java exception (e.g. the `OutOfMemoryError` left behind
/// by a failed `NewByteArray`), so returning null/`NaN` from this
/// crate really means "no exception is thrown", per the documented
/// failure-signalling contract.
unsafe fn jni_exception_clear(env: *mut JNIEnv) {
    if env.is_null() {
        return;
    }
    // SAFETY: `env` non-null and valid per the caller contract of jni_new_byte_array.
    let vtable = unsafe { (*env).functions };
    if vtable.is_null() {
        return;
    }
    // SAFETY: same premises as jni_new_byte_array.
    if let Some(func) = unsafe { (*vtable).exception_clear } {
        // SAFETY: same premises as jni_new_byte_array.
        unsafe { func(env) };
    }
}

/// Call the JNI `SetByteArrayRegion` function through the vtable.
///
/// # Safety
/// Same `env` premises as [`jni_new_byte_array`]. Additionally,
/// `array` must be a valid `jbyteArray` local reference for this
/// call, and `buf` must point to at least `len` readable bytes (or
/// `len` must be 0).
unsafe fn jni_set_byte_array_region(
    env: *mut JNIEnv,
    array: jbyteArray,
    start: jsize,
    len: jsize,
    buf: *const jbyte,
) -> bool {
    if env.is_null() || array.is_null() {
        return false;
    }
    // SAFETY: `env` non-null and valid per the caller contract.
    let vtable = unsafe { (*env).functions };
    if vtable.is_null() {
        return false;
    }
    // SAFETY: `vtable` is the JVM-provided function table; the slot
    // is only invoked when the JVM populated it.
    match unsafe { (*vtable).set_byte_array_region } {
        // SAFETY: same premises as the doc comment; `buf`/`len` come
        // from a live Rust slice checked by the caller.
        Some(func) => unsafe {
            func(env, array, start, len, buf);
        },
        None => return false,
    }
    true
}

// ---------------------------------------------------------------------------
// Inner implementations (called under `catch_unwind` by the exports).
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)] // 参数与 JNI/Kotlin 签名逐一对应，不可重排
fn generate_inner(
    env: *mut JNIEnv,
    length: jint,
    include_upper: jboolean,
    include_lower: jboolean,
    include_digits: jboolean,
    include_symbols: jboolean,
    exclude_ambiguous: jboolean,
    require_each: jboolean,
) -> jbyteArray {
    if env.is_null() {
        return ptr::null_mut();
    }
    let Some(config) = build_config(
        length,
        include_upper,
        include_lower,
        include_digits,
        include_symbols,
        exclude_ambiguous,
        require_each,
    ) else {
        return ptr::null_mut();
    };
    // core::generate validates again (length range, charset,
    // constraints) and returns the password as a Zeroizing<String>.
    let password = match passgen_core::generate(&config) {
        Ok(password) => password,
        Err(_) => return ptr::null_mut(),
    };
    // Copy the (pure ASCII) password bytes out, hand the copy to the
    // JVM, then wipe the copy before dropping it. The Zeroizing
    // String itself wipes its storage when dropped below.
    let mut bytes: Vec<u8> = password.as_bytes().to_vec();
    let len = match jsize::try_from(bytes.len()) {
        Ok(len) => len,
        Err(_) => {
            zeroize_bytes(&mut bytes);
            drop(bytes);
            drop(password);
            return ptr::null_mut();
        }
    };
    // SAFETY: `env` was checked non-null above and is the JVM-thread
    // -bound pointer for this call; the returned array is a local
    // reference managed by the JVM for the duration of this call.
    let array = unsafe { jni_new_byte_array(env, len) };
    if array.is_null() {
        zeroize_bytes(&mut bytes);
        drop(bytes);
        drop(password);
        // NewByteArray 失败会留下 pending 的 OutOfMemoryError；返回 null
        // 前必须清除它，否则 null 的失败信号会被 Java 异常覆盖（R1-M1）。
        // SAFETY: env 已校验非空有效（见上方调用前提）。
        unsafe { jni_exception_clear(env) };
        return ptr::null_mut();
    }
    // SAFETY: `array` came from `NewByteArray` just above for this
    // same call; `bytes` is a live length-`len` ASCII byte slice
    // whose bytes (< 128) are valid `jbyte` values.
    let ok =
        unsafe { jni_set_byte_array_region(env, array, 0, len, bytes.as_ptr().cast::<jbyte>()) };
    zeroize_bytes(&mut bytes);
    drop(bytes);
    drop(password); // Zeroizing<String>: wipes the String storage.
    if ok {
        array
    } else {
        // SetByteArrayRegion 若抛异常会留下 pending 状态；同样先清除再回 null。
        // SAFETY: env 已校验非空有效（见上方调用前提）。
        unsafe { jni_exception_clear(env) };
        ptr::null_mut()
    }
}

fn entropy_inner(
    length: jint,
    include_upper: jboolean,
    include_lower: jboolean,
    include_digits: jboolean,
    include_symbols: jboolean,
    exclude_ambiguous: jboolean,
    require_each: jboolean,
) -> jdouble {
    let Some(config) = build_config(
        length,
        include_upper,
        include_lower,
        include_digits,
        include_symbols,
        exclude_ambiguous,
        require_each,
    ) else {
        return f64::NAN;
    };
    match passgen_core::entropy_bits(&config) {
        Ok(bits) if bits.is_finite() => bits,
        _ => f64::NAN,
    }
}

// ---------------------------------------------------------------------------
// JNI exports.
//
// Both bodies are wrapped in `catch_unwind` so no panic can cross
// the FFI boundary in an unwind build: a panic degrades to the
// agreed null/`NaN` failure signal. Shipping Android builds use the
// workspace `android-release` profile (panic = "unwind", see the root
// Cargo.toml), under which this wrapper is effective; the `release`
// profile's panic=abort is reserved for the Windows executables.
// ---------------------------------------------------------------------------

/// JNI symbol: `Java_com_zhihao2022_passgennext_PassGenNative_generate`
///
/// Kotlin signature:
/// `@JvmStatic external fun generate(length: Int, includeUpper: Boolean,
/// includeLower: Boolean, includeDigits: Boolean, includeSymbols: Boolean,
/// excludeAmbiguous: Boolean, requireEach: Boolean): ByteArray?`
///
/// Returns the generated password as a `jbyteArray` of its UTF-8
/// (pure ASCII) bytes, or null on any failure.
#[no_mangle]
#[allow(non_snake_case)]
pub extern "C" fn Java_com_zhihao2022_passgennext_PassGenNative_generate(
    env: *mut JNIEnv,
    // For the `@JvmStatic` forwarder this is the `PassGenNative`
    // class (`jclass`); an instance-method binding would pass the
    // singleton object instead. ABI-identical (a single pointer)
    // and unused here either way.
    _class: jclass,
    length: jint,
    include_upper: jboolean,
    include_lower: jboolean,
    include_digits: jboolean,
    include_symbols: jboolean,
    exclude_ambiguous: jboolean,
    require_each: jboolean,
) -> jbyteArray {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        generate_inner(
            env,
            length,
            include_upper,
            include_lower,
            include_digits,
            include_symbols,
            exclude_ambiguous,
            require_each,
        )
    })) {
        Ok(array) => array,
        Err(_) => ptr::null_mut(),
    }
}

/// JNI symbol: `Java_com_zhihao2022_passgennext_PassGenNative_entropyBits`
///
/// Kotlin signature:
/// `@JvmStatic external fun entropyBits(length: Int, includeUpper: Boolean,
/// includeLower: Boolean, includeDigits: Boolean, includeSymbols: Boolean,
/// excludeAmbiguous: Boolean, requireEach: Boolean): Double`
///
/// Returns the entropy in bits, or `NaN` on any failure (the Kotlin
/// side treats `NaN` as a parameter error and does not generate).
#[no_mangle]
#[allow(non_snake_case)]
pub extern "C" fn Java_com_zhihao2022_passgennext_PassGenNative_entropyBits(
    _env: *mut JNIEnv,
    _class: jclass,
    length: jint,
    include_upper: jboolean,
    include_lower: jboolean,
    include_digits: jboolean,
    include_symbols: jboolean,
    exclude_ambiguous: jboolean,
    require_each: jboolean,
) -> jdouble {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        entropy_inner(
            length,
            include_upper,
            include_lower,
            include_digits,
            include_symbols,
            exclude_ambiguous,
            require_each,
        )
    }))
    .unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with_length(length: jint) -> Option<Config> {
        // All charset types on, ambiguous kept, require-each on.
        build_config(length, 1, 1, 1, 1, 0, 1)
    }

    #[test]
    fn length_boundaries() {
        // Rejected: negative, below the core minimum, above the core
        // maximum, and above the 256 JNI-layer defensive bound.
        for len in [-1, 0, 3, 129, 256, 257, i32::MIN, i32::MAX] {
            assert_eq!(cfg_with_length(len), None, "length {len} must be None");
        }
        // Accepted: the inclusive core bounds and the default length.
        for len in [4, 32, 128] {
            let config = cfg_with_length(len).expect("length must be Some");
            assert_eq!(config.length, len as usize);
        }
    }

    #[test]
    fn maps_to_passgen_core_default() {
        // 32 / all types included / excludeAmbiguous=false /
        // requireEach=true must reproduce Config::default() exactly.
        assert_eq!(cfg_with_length(32), Some(Config::default()));
        assert_eq!(
            build_config(32, 1, 1, 1, 1, 0, 1),
            Some(passgen_core::Config::default())
        );
    }

    #[test]
    fn boolean_mapping_all_64_combinations() {
        // Every combination of the six boolean flags (as canonical
        // 0/1 jbooleans) must land in the matching Config field.
        for mask in 0u32..64 {
            let flag = |bit: u32| -> jboolean { ((mask >> bit) & 1) as jboolean };
            let config = build_config(16, flag(0), flag(1), flag(2), flag(3), flag(4), flag(5))
                .expect("length 16 is in range");
            assert_eq!(config.include_upper, flag(0) != 0, "mask {mask}");
            assert_eq!(config.include_lower, flag(1) != 0, "mask {mask}");
            assert_eq!(config.include_digits, flag(2) != 0, "mask {mask}");
            assert_eq!(config.include_symbols, flag(3) != 0, "mask {mask}");
            assert_eq!(config.exclude_ambiguous, flag(4) != 0, "mask {mask}");
            assert_eq!(config.require_each_type, flag(5) != 0, "mask {mask}");
            assert_eq!(config.length, 16);
        }
    }

    #[test]
    fn boolean_mapping_noncanonical_nonzero_is_true() {
        // The JVM passes only 0/1, but any non-zero byte must read
        // as true rather than being trusted/rejected.
        let config = build_config(16, 2, 255, 0, 42, 0, 7).expect("in range");
        assert!(config.include_upper);
        assert!(config.include_lower);
        assert!(!config.include_digits);
        assert!(config.include_symbols);
        assert!(!config.exclude_ambiguous);
        assert!(config.require_each_type);
    }

    #[test]
    fn exported_entropy_bits_null_and_valid() {
        // `env` is unused by entropyBits; a null env must be safe.
        let bad = Java_com_zhihao2022_passgennext_PassGenNative_entropyBits(
            ptr::null_mut(),
            ptr::null_mut(),
            -1,
            1,
            1,
            1,
            1,
            0,
            1,
        );
        assert!(bad.is_nan(), "negative length must yield NaN, got {bad}");

        let bad_high = Java_com_zhihao2022_passgennext_PassGenNative_entropyBits(
            ptr::null_mut(),
            ptr::null_mut(),
            129,
            1,
            1,
            1,
            1,
            0,
            1,
        );
        assert!(bad_high.is_nan(), "length 129 must yield NaN");

        let ok = Java_com_zhihao2022_passgennext_PassGenNative_entropyBits(
            ptr::null_mut(),
            ptr::null_mut(),
            32,
            1,
            1,
            1,
            1,
            0,
            1,
        );
        assert!(ok.is_finite() && ok > 0.0, "default config entropy: {ok}");
        // Cross-check against the core computation for the same config.
        let expected = passgen_core::entropy_bits(&Config::default()).unwrap();
        assert!((ok - expected).abs() < 1e-12);
    }

    #[test]
    fn exported_generate_with_null_env_returns_null() {
        // Without a JNIEnv nothing may be dereferenced or generated.
        let array = Java_com_zhihao2022_passgennext_PassGenNative_generate(
            ptr::null_mut(),
            ptr::null_mut(),
            32,
            1,
            1,
            1,
            1,
            0,
            1,
        );
        assert!(array.is_null());
    }
}
