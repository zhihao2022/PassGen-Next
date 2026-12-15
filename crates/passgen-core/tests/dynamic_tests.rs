//! Integration/dynamic tests for `passgen-core` (public API only).
//!
//! Deterministic random sources below are test-only stubs; they never
//! enter production paths. ScriptedRng serves bytes from a queue in
//! strict atomic fills: a `fill` either fills the whole destination
//! (respecting `fail_after`, a budget on total consumed bytes) or
//! returns `RandomSourceFailed` consuming nothing. Note `A`'s
//! `generate_with_source` draws in 256-byte batches, so scripts for
//! successful generations must hold at least 256 bytes per attempt and
//! `consumed` counts whole batches.

use std::collections::{HashSet, VecDeque};

use passgen_core::{
    charset, entropy_bits, generate, generate_with_source, strength_for_entropy, validate, Config,
    PassgenError, RandomSource, Strength, SystemRandom, AMBIGUOUS, MAX_ATTEMPTS, MAX_LENGTH,
    MIN_LENGTH,
};

// ---------------------------------------------------------------------
// Deterministic test-only random sources
// ---------------------------------------------------------------------

struct ScriptedRng {
    bytes: VecDeque<u8>,
    calls: usize,
    consumed: usize,
    fail_after: Option<usize>,
}

impl ScriptedRng {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: bytes.into_iter().collect(),
            calls: 0,
            consumed: 0,
            fail_after: None,
        }
    }

    fn repeating(byte: u8, n: usize) -> Self {
        Self::new(vec![byte; n])
    }

    fn with_fail_after(mut self, limit: usize) -> Self {
        self.fail_after = Some(limit);
        self
    }
}

impl RandomSource for ScriptedRng {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError> {
        self.calls += 1;
        if dest.is_empty() {
            return Ok(());
        }
        if let Some(limit) = self.fail_after {
            if self.consumed >= limit || dest.len() > limit - self.consumed {
                return Err(PassgenError::RandomSourceFailed);
            }
        }
        if self.bytes.len() < dest.len() {
            return Err(PassgenError::RandomSourceFailed);
        }
        for slot in dest.iter_mut() {
            *slot = self.bytes.pop_front().expect("length checked above");
        }
        self.consumed += dest.len();
        Ok(())
    }
}

/// Deterministic xorshift64* byte source (test-only).
struct CyclingRng {
    state: u64,
    calls: usize,
    consumed: usize,
}

impl CyclingRng {
    fn new(seed: u64) -> Self {
        let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        if state == 0 {
            state = 0x2545_F491_4F6C_DD1D;
        }
        Self {
            state,
            calls: 0,
            consumed: 0,
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

impl RandomSource for CyclingRng {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError> {
        self.calls += 1;
        for byte in dest.iter_mut() {
            *byte = (self.next_u64() >> 56) as u8;
        }
        self.consumed += dest.len();
        Ok(())
    }
}

// ---------------------------------------------------------------------
// Helpers (thin wrappers over A's actual public API)
// ---------------------------------------------------------------------

fn cfg(
    length: usize,
    upper: bool,
    lower: bool,
    digits: bool,
    symbols: bool,
    exclude: bool,
    require: bool,
) -> Config {
    Config {
        length,
        include_upper: upper,
        include_lower: lower,
        include_digits: digits,
        include_symbols: symbols,
        exclude_ambiguous: exclude,
        require_each_type: require,
    }
}

fn all_types(length: usize, exclude: bool, require: bool) -> Config {
    cfg(length, true, true, true, true, exclude, require)
}

/// `charset` returns `Result<String, PassgenError>` in A's API;
/// this helper unwraps for non-empty configurations.
fn charset_string(config: &Config) -> String {
    charset(config).expect("charset should be non-empty for this config")
}

fn gen(config: &Config) -> Result<String, PassgenError> {
    let pw = generate(config)?;
    Ok((*pw).clone())
}

fn gen_with<R: RandomSource>(config: &Config, rng: &mut R) -> Result<String, PassgenError> {
    let pw = generate_with_source(config, rng)?;
    Ok((*pw).clone())
}

const EXPECTED_AMBIGUOUS: &str = "0O1lIo";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const DIGITS: &str = "0123456789";

fn expected_symbols() -> String {
    (0x21u8..=0x2F)
        .chain(0x3A..=0x40)
        .chain(0x5B..=0x60)
        .chain(0x7B..=0x7E)
        .map(char::from)
        .collect()
}

/// Independent reconstruction of the expected charset.
fn expected_charset(
    upper: bool,
    lower: bool,
    digits: bool,
    symbols: bool,
    exclude: bool,
) -> String {
    let mut out = String::new();
    let push = |s: &str, out: &mut String| {
        for c in s.chars() {
            if !(exclude && EXPECTED_AMBIGUOUS.contains(c)) && !out.contains(c) {
                out.push(c);
            }
        }
    };
    if upper {
        push(UPPER, &mut out);
    }
    if lower {
        push(LOWER, &mut out);
    }
    if digits {
        push(DIGITS, &mut out);
    }
    if symbols {
        let sym = expected_symbols();
        push(&sym, &mut out);
    }
    out
}

const BIT_U: u32 = 1;
const BIT_L: u32 = 2;
const BIT_D: u32 = 4;
const BIT_S: u32 = 8;

fn class_mask(text: &str) -> u32 {
    let mut mask = 0u32;
    for b in text.bytes() {
        mask |= if b.is_ascii_uppercase() {
            BIT_U
        } else if b.is_ascii_lowercase() {
            BIT_L
        } else if b.is_ascii_digit() {
            BIT_D
        } else {
            BIT_S
        };
    }
    mask
}

fn selected_mask(upper: bool, lower: bool, digits: bool, symbols: bool) -> u32 {
    (if upper { BIT_U } else { 0 })
        | (if lower { BIT_L } else { 0 })
        | (if digits { BIT_D } else { 0 })
        | (if symbols { BIT_S } else { 0 })
}

fn assert_in_charset(pw: &str, expected: &str) {
    assert_eq!(pw.len(), pw.chars().count(), "password must be ASCII");
    for c in pw.chars() {
        assert!(expected.contains(c), "char {c:?} of {pw:?} outside charset");
    }
}

/// Exhaustive enumeration entropy for tiny configurations:
/// `L*log2(N) + log2(P_brute)`, `P_brute` = satisfying fraction.
fn brute_force_entropy(class_sizes: &[usize], length: usize, require: bool) -> f64 {
    let n: usize = class_sizes.iter().sum();
    let total = n.pow(length as u32) as u64;
    let full: u32 = (1u32 << class_sizes.len()) - 1;
    let mut satisfying: u64 = 0;
    for counter in 0..total {
        let mut x = counter;
        let mut mask: u32 = 0;
        for _ in 0..length {
            let idx = (x % n as u64) as usize;
            x /= n as u64;
            let mut acc = 0usize;
            for (class, &size) in class_sizes.iter().enumerate() {
                acc += size;
                if idx < acc {
                    mask |= 1u32 << class;
                    break;
                }
            }
        }
        if !require || mask == full {
            satisfying += 1;
        }
    }
    let p = satisfying as f64 / total as f64;
    length as f64 * (n as f64).log2() + p.log2()
}

/// Independent inclusion-exclusion probability that every class appears:
/// `P = sum_S (-1)^|S| ((N - sum_{i in S} size_i)/N)^L` (normalized,
/// so no catastrophic cancellation for the cases used here).
fn inclusion_exclusion_entropy(class_sizes: &[usize], length: usize, require: bool) -> f64 {
    let n: usize = class_sizes.iter().sum();
    let base = length as f64 * (n as f64).log2();
    if !require {
        return base;
    }
    let mut p = 0.0f64;
    for subset in 0..(1usize << class_sizes.len()) {
        let excluded: usize = class_sizes
            .iter()
            .enumerate()
            .filter(|(i, _)| subset & (1usize << i) != 0)
            .map(|(_, &s)| s)
            .sum();
        let term = ((n - excluded) as f64 / n as f64).powi(length as i32);
        if subset.count_ones() % 2 == 0 {
            p += term;
        } else {
            p -= term;
        }
    }
    base + p.log2()
}

fn assert_entropy_close(config: &Config, expected: f64, tol: f64) {
    let got = entropy_bits(config).expect("entropy should succeed");
    assert!(
        (got - expected).abs() < tol,
        "entropy {got} vs expected {expected} (diff {})",
        (got - expected).abs()
    );
}

// ---------------------------------------------------------------------
// Stub self-checks
// ---------------------------------------------------------------------

#[test]
fn scripted_rng_stub_self_check() {
    let mut rng = ScriptedRng::new(vec![9, 8, 7, 6]);
    let mut buf = [0u8; 3];
    rng.fill(&mut buf).unwrap();
    assert_eq!(buf, [9, 8, 7]);
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 3);

    // Empty queue: error, nothing consumed.
    let mut empty = ScriptedRng::new(vec![]);
    assert_eq!(empty.fill(&mut buf), Err(PassgenError::RandomSourceFailed));
    assert_eq!(empty.calls, 1);
    assert_eq!(empty.consumed, 0);

    // fail_after budget of 2 cannot serve a 3-byte fill atomically.
    let mut limited = ScriptedRng::new(vec![1, 2, 3, 4]).with_fail_after(2);
    assert_eq!(
        limited.fill(&mut buf),
        Err(PassgenError::RandomSourceFailed)
    );
    assert_eq!(limited.consumed, 0);
}

#[test]
fn cycling_rng_determinism() {
    let config = cfg(16, false, false, true, false, false, false);
    let mut a = CyclingRng::new(42);
    let mut b = CyclingRng::new(42);
    let mut c = CyclingRng::new(43);
    let pa = gen_with(&config, &mut a).unwrap();
    let pb = gen_with(&config, &mut b).unwrap();
    let pc = gen_with(&config, &mut c).unwrap();
    assert_eq!(pa, pb, "same seed must reproduce the same stream");
    assert_ne!(pa, pc, "different seeds must diverge");
}

// ---------------------------------------------------------------------
// 1. Defaults, constants, boundaries
// ---------------------------------------------------------------------

#[test]
fn defaults_and_constants() {
    let c = Config::default();
    assert_eq!(c.length, 32);
    assert!(c.include_upper && c.include_lower && c.include_digits && c.include_symbols);
    assert!(!c.exclude_ambiguous);
    assert!(c.require_each_type);
    assert_eq!(MIN_LENGTH, 4);
    assert_eq!(MAX_LENGTH, 128);
    assert_eq!(AMBIGUOUS, EXPECTED_AMBIGUOUS);
    let set: HashSet<char> = AMBIGUOUS.chars().collect();
    assert_eq!(set.len(), 6);
    assert_eq!(
        set,
        ['0', 'O', '1', 'l', 'I', 'o']
            .into_iter()
            .collect::<HashSet<_>>()
    );
}

#[test]
fn boundary_lengths_validate_generate_consistent() {
    // Success at both bounds (all types, require on).
    for len in [MIN_LENGTH, MAX_LENGTH] {
        let config = all_types(len, false, true);
        assert_eq!(validate(&config), Ok(()));
        let mut rng = CyclingRng::new(1000 + len as u64);
        let pw = gen_with(&config, &mut rng).unwrap();
        assert_eq!(pw.len(), len);
        assert_in_charset(&pw, &expected_charset(true, true, true, true, false));
        assert_eq!(class_mask(&pw), BIT_U | BIT_L | BIT_D | BIT_S);
    }
    // Failures outside the bounds; validate/generate/entropy agree and
    // no randomness is drawn for invalid configs.
    for len in [0usize, 3, 129, 1000] {
        let config = all_types(len, false, true);
        let expected_err = PassgenError::LengthOutOfRange { length: len };
        assert_eq!(validate(&config), Err(expected_err));
        assert_eq!(gen(&config), Err(expected_err));
        assert_eq!(entropy_bits(&config), Err(expected_err));
        let mut rng = CyclingRng::new(7);
        assert_eq!(gen_with(&config, &mut rng), Err(expected_err));
        assert_eq!(rng.calls, 0, "validation must precede any draw");
        assert_eq!(validate(&config).is_ok(), gen(&config).is_ok());
    }
}

// ---------------------------------------------------------------------
// 2. All 16 type combinations x exclude x require
// ---------------------------------------------------------------------

fn check_combo(
    upper: bool,
    lower: bool,
    digits: bool,
    symbols: bool,
    exclude: bool,
    require: bool,
) {
    let config = cfg(16, upper, lower, digits, symbols, exclude, require);
    let selected = selected_mask(upper, lower, digits, symbols);
    let expected = expected_charset(upper, lower, digits, symbols, exclude);

    if selected == 0 {
        assert!(expected.is_empty());
        assert_eq!(charset(&config), Err(PassgenError::EmptyCharset));
        assert_eq!(validate(&config), Err(PassgenError::EmptyCharset));
        assert_eq!(entropy_bits(&config), Err(PassgenError::EmptyCharset));
        let mut rng = CyclingRng::new(1);
        assert_eq!(gen_with(&config, &mut rng), Err(PassgenError::EmptyCharset));
        assert_eq!(rng.calls, 0);
        return;
    }

    let cs = charset_string(&config);
    assert_eq!(cs, expected, "charset mismatch");
    let unique: HashSet<char> = cs.chars().collect();
    assert_eq!(unique.len(), cs.chars().count(), "charset has duplicates");
    assert_eq!(validate(&config), Ok(()));

    let seed = 0x1000
        + (selected as u64) * 131
        + if exclude { 17 } else { 0 }
        + if require { 29 } else { 0 };
    let mut rng = CyclingRng::new(seed);
    let pw = gen_with(&config, &mut rng).unwrap();
    assert_eq!(pw.len(), 16);
    assert_in_charset(&pw, &expected);
    if require {
        assert_eq!(
            class_mask(&pw),
            selected,
            "require_each_type violated: {pw:?}"
        );
    }
}

#[test]
fn combinations_without_require() {
    for mask in 0..16u32 {
        for exclude in [false, true] {
            check_combo(
                mask & 1 != 0,
                mask & 2 != 0,
                mask & 4 != 0,
                mask & 8 != 0,
                exclude,
                false,
            );
        }
    }
}

#[test]
fn combinations_with_require() {
    for mask in 0..16u32 {
        for exclude in [false, true] {
            check_combo(
                mask & 1 != 0,
                mask & 2 != 0,
                mask & 4 != 0,
                mask & 8 != 0,
                exclude,
                true,
            );
        }
    }
}

/// `UnsatisfiableConstraint` for `length < selected types` is not
/// reachable through the public API in A's implementation: MIN_LENGTH
/// is 4, there are at most 4 types, and `validate` checks the length
/// range before the require-satisfiability check. Pin the observable
/// behavior (length-first ordering) and the satisfiable boundary.
#[test]
fn unsatisfiable_unreachable_via_public_api_length_checked_first() {
    let short = all_types(3, false, true); // length 3 < 4 selected types
    let expected_err = PassgenError::LengthOutOfRange { length: 3 };
    assert_eq!(validate(&short), Err(expected_err));
    assert_eq!(entropy_bits(&short), Err(expected_err));
    let mut rng = CyclingRng::new(3);
    assert_eq!(gen_with(&short, &mut rng), Err(expected_err));
    assert_eq!(rng.calls, 0);

    // Boundary: length == number of types is satisfiable, also with
    // ambiguous exclusion (every type retains characters).
    for exclude in [false, true] {
        let exact = all_types(4, exclude, true);
        assert_eq!(validate(&exact), Ok(()));
        let mut rng = CyclingRng::new(4);
        let pw = gen_with(&exact, &mut rng).unwrap();
        assert_eq!(class_mask(&pw), BIT_U | BIT_L | BIT_D | BIT_S);
    }
}

// ---------------------------------------------------------------------
// 3 + 4. Ambiguous exclusion and charset sizes / de-duplication
// ---------------------------------------------------------------------

#[test]
fn ambiguous_excluded_200_cycling_and_50_system() {
    let config = all_types(24, true, true);
    let expected = expected_charset(true, true, true, true, true);
    let mut rng = CyclingRng::new(0xABCD);
    for _ in 0..200 {
        let pw = gen_with(&config, &mut rng).unwrap();
        assert_eq!(pw.len(), 24);
        assert_in_charset(&pw, &expected);
        for ch in EXPECTED_AMBIGUOUS.chars() {
            assert!(!pw.contains(ch), "ambiguous {ch:?} in {pw:?}");
        }
        assert_eq!(class_mask(&pw), BIT_U | BIT_L | BIT_D | BIT_S);
    }

    let mut sys = SystemRandom;
    for _ in 0..50 {
        let pw = gen_with(&config, &mut sys).unwrap();
        assert_eq!(pw.len(), 24);
        for ch in EXPECTED_AMBIGUOUS.chars() {
            assert!(!pw.contains(ch));
        }
    }

    // Digits-only with exclusion: only '2'..='9' may appear.
    let digits_excl = cfg(20, false, false, true, false, true, false);
    assert_eq!(charset_string(&digits_excl), "23456789");
    let mut rng = CyclingRng::new(99);
    for _ in 0..100 {
        let pw = gen_with(&digits_excl, &mut rng).unwrap();
        assert!(pw.chars().all(|c| ('2'..='9').contains(&c)), "{pw:?}");
    }
}

#[test]
fn charset_sizes_dedup_and_exact_content() {
    // Full set: 26+26+10+32 = 94, exact order upper/lower/digits/symbols.
    let all = all_types(8, false, false);
    let cs = charset_string(&all);
    assert_eq!(cs.len(), 94);
    assert_eq!(cs, expected_charset(true, true, true, true, false));
    assert_eq!(cs.chars().collect::<HashSet<_>>().len(), 94);
    assert!(cs.is_ascii());

    // Excluding ambiguous removes exactly 6 distinct chars
    // ('O','I' upper; 'l','o' lower; '0','1' digits; none in symbols):
    // 94 - 6 = 88.
    let all_excl = all_types(8, true, false);
    let cs_excl = charset_string(&all_excl);
    assert_eq!(cs_excl.len(), 88);
    assert_eq!(cs_excl, expected_charset(true, true, true, true, true));
    assert_eq!(cs_excl.chars().collect::<HashSet<_>>().len(), 88);
    for ch in EXPECTED_AMBIGUOUS.chars() {
        assert!(!cs_excl.contains(ch));
    }

    // Single-type sizes, plain and excluding ambiguous.
    let cases: [(Config, usize, usize); 4] = [
        (cfg(8, true, false, false, false, false, false), 26, 24),
        (cfg(8, false, true, false, false, false, false), 26, 24),
        (cfg(8, false, false, true, false, false, false), 10, 8),
        (cfg(8, false, false, false, true, false, false), 32, 32),
    ];
    for (mut config, plain_len, excl_len) in cases {
        assert_eq!(charset_string(&config).len(), plain_len);
        config.exclude_ambiguous = true;
        let cs2 = charset_string(&config);
        assert_eq!(cs2.len(), excl_len);
        assert_eq!(cs2.chars().collect::<HashSet<_>>().len(), excl_len);
    }

    // Symbols are exactly the 32 ASCII punctuation characters and are
    // unaffected by ambiguous exclusion.
    let symbols_only = cfg(8, false, false, false, true, false, false);
    assert_eq!(charset_string(&symbols_only), expected_symbols());
    let symbols_excl = cfg(8, false, false, false, true, true, false);
    assert_eq!(charset_string(&symbols_excl), expected_symbols());

    // Empty selection is an error, not an empty string.
    let none = cfg(8, false, false, false, false, false, false);
    assert_eq!(charset(&none), Err(PassgenError::EmptyCharset));
}

// ---------------------------------------------------------------------
// 5. require_each_type behavior
// ---------------------------------------------------------------------

#[test]
fn require_each_type_large_samples() {
    // Default-like config: every sample must contain all four classes.
    let config = all_types(32, false, true);
    let mut rng = CyclingRng::new(2024);
    for _ in 0..500 {
        let pw = gen_with(&config, &mut rng).unwrap();
        assert_eq!(pw.len(), 32);
        assert_eq!(class_mask(&pw), BIT_U | BIT_L | BIT_D | BIT_S, "{pw:?}");
    }

    // Length 4 with all types required: exactly one char per class.
    let config4 = all_types(4, false, true);
    let mut rng = CyclingRng::new(555);
    for _ in 0..200 {
        let pw = gen_with(&config4, &mut rng).unwrap();
        assert_eq!(pw.len(), 4);
        assert_eq!(class_mask(&pw), BIT_U | BIT_L | BIT_D | BIT_S, "{pw:?}");
        for (bit, _name) in [
            (BIT_U, "upper"),
            (BIT_L, "lower"),
            (BIT_D, "digit"),
            (BIT_S, "symbol"),
        ] {
            let count = pw
                .bytes()
                .filter(|&b| {
                    (if b.is_ascii_uppercase() {
                        BIT_U
                    } else if b.is_ascii_lowercase() {
                        BIT_L
                    } else if b.is_ascii_digit() {
                        BIT_D
                    } else {
                        BIT_S
                    }) == bit
                })
                .count();
            assert_eq!(count, 1, "exactly one per class in {pw:?}");
        }
    }
}

#[test]
fn require_disabled_samples_within_charset() {
    let config = all_types(32, false, false);
    let expected = expected_charset(true, true, true, true, false);
    let mut rng = CyclingRng::new(777);
    for _ in 0..200 {
        let pw = gen_with(&config, &mut rng).unwrap();
        assert_eq!(pw.len(), 32);
        assert_in_charset(&pw, &expected);
        // No class outside the selected set can appear (trivially the
        // full mask), but every char must be a valid class char.
        assert!(class_mask(&pw) & !(BIT_U | BIT_L | BIT_D | BIT_S) == 0);
    }
}

// ---------------------------------------------------------------------
// 6. Rejection-sampling fixed points
// ---------------------------------------------------------------------

#[test]
fn rejection_sampling_digits_exact_mapping() {
    // Digits only: N=10, T = 256 - (256 % 10) = 250.
    // 250, 251, 255 must be rejected; accepted bytes map via % 10:
    // 7->'7', 17->'7', 27->'7', 37->'7', 99->'9', 0->'0', 19->'9', 249->'9'.
    let config = cfg(8, false, false, true, false, false, false);
    let mut script = vec![250u8, 251, 255, 7, 17, 27, 37, 99, 0, 19, 249];
    script.extend(std::iter::repeat_n(1u8, 300)); // pad for 256-byte batch fill
    let mut rng = ScriptedRng::new(script);
    let pw = gen_with(&config, &mut rng).unwrap();
    assert_eq!(pw, "77779099");
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 256); // one batch fill, rest of batch discarded

    // Threshold edge: 249 accepted, exactly 250 rejected.
    let config4 = cfg(4, false, false, true, false, false, false);
    let mut script = vec![250u8, 249, 0, 9, 10];
    script.extend(std::iter::repeat_n(1u8, 300));
    let mut rng = ScriptedRng::new(script);
    assert_eq!(gen_with(&config4, &mut rng).unwrap(), "9090");
}

#[test]
fn rejection_sampling_94_exact_mapping() {
    // All types: N=94, T = 256 - 256%94 = 256 - 68 = 188.
    // 188, 200, 255 rejected (>= 188); then
    // 187->idx 93, 94->idx 0, 93->idx 93, 0->idx 0, 1->idx 1, 186->idx 92.
    // require=false so a single attempt is accepted as-is.
    let config = all_types(6, false, false);
    let cs = charset_string(&config);
    assert_eq!(cs.len(), 94);
    let indices = [93usize, 0, 93, 0, 1, 92];
    let expected: String = indices
        .iter()
        .map(|&i| cs.chars().nth(i).unwrap())
        .collect();
    assert_eq!(indices[0], 187 % 94);

    let mut script = vec![188u8, 200, 255, 187, 94, 93, 0, 1, 186];
    script.extend(std::iter::repeat_n(5u8, 300));
    let mut rng = ScriptedRng::new(script);
    let pw = gen_with(&config, &mut rng).unwrap();
    assert_eq!(pw, expected);
    assert_eq!(pw.chars().next().unwrap(), cs.chars().last().unwrap()); // idx 93
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 256);
}

#[test]
fn rejection_threshold_256_symbols_never_rejects() {
    // Symbols only: N=32 divides 256, so T=256 and no byte is rejected.
    // 255%32=31 (last), 224%32=0, 128%32=0, 0%32=0.
    let config = cfg(4, false, false, false, true, false, false);
    let cs = charset_string(&config);
    assert_eq!(cs.len(), 32);
    let expected: String = [31usize, 0, 0, 0]
        .iter()
        .map(|&i| cs.chars().nth(i).unwrap())
        .collect();
    let mut script = vec![255u8, 224, 128, 0];
    script.extend(std::iter::repeat_n(9u8, 300));
    let mut rng = ScriptedRng::new(script);
    let pw = gen_with(&config, &mut rng).unwrap();
    assert_eq!(pw, expected);
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 256);
}

// ---------------------------------------------------------------------
// 8 + 9. Retry limit and random-source failure
// ---------------------------------------------------------------------

#[test]
fn retry_then_succeeds_with_scripted_source() {
    // First 256-byte batch is all byte 0 -> 'A' (upper only) fails
    // require; second batch starts 0,26,52,62 -> "Aa0!".
    let config = all_types(4, false, true);
    let mut script = vec![0u8; 256];
    script.extend([0u8, 26, 52, 62]);
    script.extend(std::iter::repeat_n(1u8, 300));
    let mut rng = ScriptedRng::new(script);
    let pw = gen_with(&config, &mut rng).unwrap();
    assert_eq!(pw, "Aa0!");
    assert_eq!(rng.calls, 2);
    assert_eq!(rng.consumed, 512);
}

#[test]
fn retry_limit_exceeded_constant_stream() {
    // Byte 0 always maps to index 0 ('A', upper), so require can never
    // be satisfied for the all-types config. A's generator draws one
    // 256-byte batch per attempt and stops after MAX_ATTEMPTS attempts.
    let config = all_types(16, false, true);
    let needed = MAX_ATTEMPTS * 256;
    let mut rng = ScriptedRng::repeating(0, needed + 512);
    let result = gen_with(&config, &mut rng);
    assert_eq!(result, Err(PassgenError::RetryLimitExceeded));
    assert_eq!(rng.calls, MAX_ATTEMPTS);
    assert_eq!(rng.consumed, needed);
    // Finite by construction: the call above returning at all (within
    // the test harness timeout) proves there is no unbounded loop.
}

#[test]
fn random_source_failure_modes() {
    let config = all_types(16, false, false);

    // fail_after = 0: the very first fill fails.
    let mut rng = ScriptedRng::repeating(1, 1024).with_fail_after(0);
    assert_eq!(
        gen_with(&config, &mut rng),
        Err(PassgenError::RandomSourceFailed)
    );
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 0);

    // Empty queue: first fill cannot be served; no fallback success.
    let mut rng = ScriptedRng::new(vec![]);
    assert_eq!(
        gen_with(&config, &mut rng),
        Err(PassgenError::RandomSourceFailed)
    );
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 0);

    // Budget smaller than one 256-byte batch: atomic failure.
    let mut rng = ScriptedRng::repeating(1, 2048).with_fail_after(3);
    assert_eq!(
        gen_with(&config, &mut rng),
        Err(PassgenError::RandomSourceFailed)
    );
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 0);
}

#[test]
fn random_source_failure_midstream_and_exact_budget_success() {
    // Budget covers exactly the first (failing-require) attempt; the
    // second fill then fails -> RandomSourceFailed, not a retry error.
    let config = all_types(16, false, true);
    let mut rng = ScriptedRng::repeating(0, 1024).with_fail_after(256);
    assert_eq!(
        gen_with(&config, &mut rng),
        Err(PassgenError::RandomSourceFailed)
    );
    assert_eq!(rng.calls, 2);
    assert_eq!(rng.consumed, 256);

    // Budget of exactly one batch is sufficient when the first
    // candidate is accepted (digits, require off).
    let digits = cfg(8, false, false, true, false, false, false);
    let mut script = vec![7u8, 17, 27, 37, 99, 0, 19, 249];
    script.extend(std::iter::repeat_n(1u8, 300));
    let mut rng = ScriptedRng::new(script).with_fail_after(256);
    assert_eq!(gen_with(&digits, &mut rng).unwrap(), "77779099");
    assert_eq!(rng.calls, 1);
    assert_eq!(rng.consumed, 256);
}

// ---------------------------------------------------------------------
// 7. Distribution sanity (auxiliary statistics, wide bounds)
// ---------------------------------------------------------------------

#[test]
fn distribution_digits_uniform_within_6_sigma() {
    // 2000 passwords x 10 digits = 20_000 pooled digits from a
    // deterministic CyclingRng. Expected 2000/digit, sigma ~42.4;
    // +/-6 sigma bound is intentionally very wide.
    let config = cfg(10, false, false, true, false, false, false);
    let mut rng = CyclingRng::new(42);
    let mut counts = [0u64; 10];
    let passwords = 2000u64;
    for _ in 0..passwords {
        let pw = gen_with(&config, &mut rng).unwrap();
        assert_eq!(pw.len(), 10);
        for b in pw.bytes() {
            assert!(b.is_ascii_digit());
            counts[(b - b'0') as usize] += 1;
        }
    }
    let total = counts.iter().sum::<u64>() as f64;
    assert_eq!(total, 20_000.0);
    let expected = total / 10.0;
    let sigma = (total * 0.1 * 0.9).sqrt();
    for (digit, &count) in counts.iter().enumerate() {
        let count = count as f64;
        assert!(
            (count - expected).abs() <= 6.0 * sigma,
            "digit {digit} count {count} outside +/-6sigma of {expected}"
        );
        assert!(count >= 1500.0, "digit {digit} implausibly rare: {count}");
    }
}

// ---------------------------------------------------------------------
// 10. Entropy cross-validation
// ---------------------------------------------------------------------

#[test]
fn entropy_unconstrained_matches_l_log2_n() {
    let cases: [(Config, usize); 4] = [
        (cfg(12, false, false, true, false, false, false), 10),
        (all_types(32, false, false), 94),
        (cfg(10, false, false, false, true, false, false), 32),
        (cfg(9, false, false, true, false, true, false), 8),
    ];
    for (config, n) in cases {
        let expected = config.length as f64 * (n as f64).log2();
        assert_entropy_close(&config, expected, 1e-9);
    }
}

#[test]
fn entropy_single_type_require_is_vacuous() {
    // One selected type: P = 1, so require entropy equals unconstrained.
    let req = cfg(10, false, false, true, false, false, true);
    let no_req = cfg(10, false, false, true, false, false, false);
    let h_req = entropy_bits(&req).unwrap();
    let h_no = entropy_bits(&no_req).unwrap();
    assert!((h_req - h_no).abs() < 1e-9);
    assert!((h_req - 10.0 * (10f64).log2()).abs() < 1e-9);

    // Symbols-only with exclusion (N still 32): 7 * log2(32) = 35.
    let sym = cfg(7, false, false, false, true, true, true);
    assert_entropy_close(&sym, 35.0, 1e-9);
}

#[test]
fn entropy_brute_force_enumeration_small_cases() {
    // Cross-check our two independent calculators against each other,
    // then against the public API (tolerance 1e-9 as specified).
    // Digits-only excluded: one class of 8, N=8, L=4 (8^4 = 4096).
    let brute = brute_force_entropy(&[8], 4, true);
    let incl = inclusion_exclusion_entropy(&[8], 4, true);
    assert!((brute - incl).abs() < 1e-12, "brute {brute} incl {incl}");
    assert_entropy_close(&cfg(4, false, false, true, false, true, true), brute, 1e-9);

    // Upper (24 after exclusion) + digits (8): N=32, L=4 (32^4 = 1M).
    let brute = brute_force_entropy(&[24, 8], 4, true);
    let incl = inclusion_exclusion_entropy(&[24, 8], 4, true);
    assert!((brute - incl).abs() < 1e-12, "brute {brute} incl {incl}");
    assert_entropy_close(&cfg(4, true, false, true, false, true, true), brute, 1e-9);

    // Digits only, no require: N=10, L=5 (10^5 strings, P = 1).
    let brute = brute_force_entropy(&[10], 5, false);
    assert_entropy_close(
        &cfg(5, false, false, true, false, false, false),
        brute,
        1e-9,
    );
}

#[test]
fn entropy_inclusion_exclusion_crosscheck() {
    // (config, class sizes in A charset order upper/lower/digits/symbols)
    let cases: [(Config, &[usize]); 5] = [
        (all_types(4, false, true), &[26, 26, 10, 32]),
        (all_types(32, false, true), &[26, 26, 10, 32]),
        (all_types(8, true, true), &[24, 24, 8, 32]),
        (cfg(5, false, false, true, true, false, true), &[10, 32]),
        (cfg(6, true, true, false, false, true, true), &[24, 24]),
    ];
    for (config, sizes) in cases {
        let expected = inclusion_exclusion_entropy(sizes, config.length, true);
        assert_entropy_close(&config, expected, 1e-9);
    }
}

#[test]
fn entropy_monotonicity_and_require_penalty() {
    let e = |c: &Config| entropy_bits(c).unwrap();

    // Longer password -> more entropy (digits only, no require).
    let l8 = e(&cfg(8, false, false, true, false, false, false));
    let l16 = e(&cfg(16, false, false, true, false, false, false));
    let l32 = e(&cfg(32, false, false, true, false, false, false));
    assert!(l8 < l16 && l16 < l32);

    // Adding types -> more entropy (fixed length 16, no require).
    let d = e(&cfg(16, false, false, true, false, false, false));
    let ud = e(&cfg(16, true, false, true, false, false, false));
    let all = e(&all_types(16, false, false));
    assert!(d < ud && ud < all);

    // Adding types -> more entropy (fixed length 16, require on).
    let d_r = e(&cfg(16, false, false, true, false, false, true));
    let ud_r = e(&cfg(16, true, false, true, false, false, true));
    let all_r = e(&all_types(16, false, true));
    assert!(d_r < ud_r && ud_r < all_r);

    // Require with >1 class strictly reduces entropy vs unconstrained.
    assert!(all_r < all);

    // Excluding ambiguous shrinks N (94 -> 88) and lowers entropy.
    let excl = e(&all_types(16, true, false));
    assert!(excl < all);
}

#[test]
fn entropy_error_cases() {
    let none = cfg(8, false, false, false, false, false, false);
    assert_eq!(entropy_bits(&none), Err(PassgenError::EmptyCharset));
    assert_eq!(
        entropy_bits(&all_types(0, false, true)),
        Err(PassgenError::LengthOutOfRange { length: 0 })
    );
    assert_eq!(
        entropy_bits(&all_types(3, false, true)),
        Err(PassgenError::LengthOutOfRange { length: 3 })
    );
    assert_eq!(
        entropy_bits(&all_types(129, false, true)),
        Err(PassgenError::LengthOutOfRange { length: 129 })
    );
}

// ---------------------------------------------------------------------
// 11. Strength boundaries
// ---------------------------------------------------------------------

#[test]
fn strength_boundaries_and_labels() {
    // Bands: <28 VeryWeak, <36 Weak, <60 Fair, <128 Strong, else VeryStrong.
    assert_eq!(strength_for_entropy(27.9), Strength::VeryWeak);
    assert_eq!(strength_for_entropy(0.0), Strength::VeryWeak);
    assert_eq!(strength_for_entropy(-5.0), Strength::VeryWeak);
    assert_eq!(strength_for_entropy(28.0), Strength::Weak);
    assert_eq!(strength_for_entropy(35.999_999), Strength::Weak);
    assert_eq!(strength_for_entropy(36.0), Strength::Fair);
    assert_eq!(strength_for_entropy(59.9), Strength::Fair);
    assert_eq!(strength_for_entropy(60.0), Strength::Strong);
    assert_eq!(strength_for_entropy(127.9), Strength::Strong);
    assert_eq!(strength_for_entropy(128.0), Strength::VeryStrong);
    assert_eq!(strength_for_entropy(10_000.0), Strength::VeryStrong);

    assert!(Strength::VeryWeak < Strength::Weak);
    assert!(Strength::Weak < Strength::Fair);
    assert!(Strength::Fair < Strength::Strong);
    assert!(Strength::Strong < Strength::VeryStrong);

    assert_eq!(Strength::VeryWeak.label(), "很弱");
    assert_eq!(Strength::Weak.label(), "弱");
    assert_eq!(Strength::Fair.label(), "中等");
    assert_eq!(Strength::Strong.label(), "强");
    assert_eq!(Strength::VeryStrong.label(), "很强");
}

// ---------------------------------------------------------------------
// 12. Repeated generation with SystemRandom / generate()
// ---------------------------------------------------------------------

#[test]
fn system_random_repeated_generate_20_times() {
    let config = Config::default(); // length 32, all types, require
    let expected = expected_charset(true, true, true, true, false);

    for _ in 0..20 {
        let pw = generate(&config).unwrap();
        assert_eq!(pw.len(), 32);
        assert_eq!(&**pw, pw.as_str());
        assert_in_charset(pw.as_str(), &expected);
        assert_eq!(class_mask(pw.as_str()), BIT_U | BIT_L | BIT_D | BIT_S);
    }

    // Same via generate_with_source with an explicit SystemRandom,
    // exercising the Zeroizing<String> return directly.
    let mut rng = SystemRandom;
    for _ in 0..20 {
        let pw = generate_with_source(&config, &mut rng).unwrap();
        assert_eq!(pw.len(), 32);
        assert_in_charset(&pw, &expected);
        assert_eq!(class_mask(&pw), BIT_U | BIT_L | BIT_D | BIT_S);
    }

    // generate() with a scripted-invalid config still errors cleanly.
    let bad = all_types(3, false, true);
    assert_eq!(gen(&bad), Err(PassgenError::LengthOutOfRange { length: 3 }));
}
