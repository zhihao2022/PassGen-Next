//! Core password generation: charset construction, rejection sampling,
//! constraint validation and entropy estimation.
//!
//! This crate contains no platform APIs and forbids `unsafe` code.

#![forbid(unsafe_code)]

use std::fmt;
use zeroize::{Zeroize, Zeroizing};

pub const MIN_LENGTH: usize = 4;
pub const MAX_LENGTH: usize = 128;
pub const MAX_ATTEMPTS: usize = 10_000;
/// Per-candidate cap on 256-byte random batches drawn while filling one
/// candidate. Rejection sampling accepts at least 73% of bytes for every
/// reachable charset size, so an honest source needs ~1 batch; the cap
/// only guards against a broken/malicious `RandomSource` that keeps
/// returning rejected bytes forever (which would otherwise loop).
pub const MAX_BATCHES_PER_CANDIDATE: usize = 100;
pub const AMBIGUOUS: &str = "0O1lIo";

const BIT_UPPER: u32 = 1 << 0;
const BIT_LOWER: u32 = 1 << 1;
const BIT_DIGIT: u32 = 1 << 2;
const BIT_SYMBOL: u32 = 1 << 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub length: usize,
    pub include_upper: bool,
    pub include_lower: bool,
    pub include_digits: bool,
    pub include_symbols: bool,
    pub exclude_ambiguous: bool,
    pub require_each_type: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            length: 32,
            include_upper: true,
            include_lower: true,
            include_digits: true,
            include_symbols: true,
            exclude_ambiguous: false,
            require_each_type: true,
        }
    }
}

/// Errors returned by this crate.
///
/// None of the variants (and therefore neither `Debug` nor `Display`)
/// carry any generated password or random bytes. `RandomSourceFailed`
/// intentionally has no payload field: the underlying `getrandom::Error`
/// detail is discarded at the conversion point in [`SystemRandom`],
/// keeping the error type `Copy` and free of any sensitive data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassgenError {
    LengthOutOfRange { length: usize },
    EmptyCharset,
    UnsatisfiableConstraint,
    RetryLimitExceeded,
    RandomSourceFailed,
}

impl fmt::Display for PassgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthOutOfRange { length } => write!(
                f,
                "password length {length} is out of range ({MIN_LENGTH}..={MAX_LENGTH})"
            ),
            Self::EmptyCharset => write!(f, "character set is empty"),
            Self::UnsatisfiableConstraint => {
                write!(f, "password constraints cannot be satisfied")
            }
            Self::RetryLimitExceeded => {
                write!(f, "retry limit exceeded while generating password")
            }
            Self::RandomSourceFailed => write!(f, "system random source failed"),
        }
    }
}

impl std::error::Error for PassgenError {}

/// Source of random bytes. Implementations must fill `dest` entirely
/// on success and return an error (having produced nothing usable)
/// on failure; there is no fallback to weaker randomness.
pub trait RandomSource {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError>;
}

/// Random source backed by the operating system CSPRNG via `getrandom`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemRandom;

impl RandomSource for SystemRandom {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError> {
        // Error detail is intentionally discarded (see PassgenError docs).
        getrandom::fill(dest).map_err(|_| PassgenError::RandomSourceFailed)
    }
}

fn is_symbol_byte(b: u8) -> bool {
    matches!(b, 0x21..=0x2F | 0x3A..=0x40 | 0x5B..=0x60 | 0x7B..=0x7E)
}

fn type_bit(b: u8) -> u32 {
    if b.is_ascii_uppercase() {
        BIT_UPPER
    } else if b.is_ascii_lowercase() {
        BIT_LOWER
    } else if b.is_ascii_digit() {
        BIT_DIGIT
    } else if is_symbol_byte(b) {
        BIT_SYMBOL
    } else {
        0
    }
}

fn selected_mask(config: &Config) -> u32 {
    let mut mask = 0u32;
    if config.include_upper {
        mask |= BIT_UPPER;
    }
    if config.include_lower {
        mask |= BIT_LOWER;
    }
    if config.include_digits {
        mask |= BIT_DIGIT;
    }
    if config.include_symbols {
        mask |= BIT_SYMBOL;
    }
    mask
}

fn push_char(out: &mut String, c: char, exclude_ambiguous: bool) {
    if exclude_ambiguous && AMBIGUOUS.contains(c) {
        return;
    }
    if !out.contains(c) {
        out.push(c);
    }
}

/// Build the character set for `config`, in the order: uppercase A-Z,
/// lowercase a-z, digits 0-9, then the 32 ASCII punctuation symbols
/// (0x21-0x2F, 0x3A-0x40, 0x5B-0x60, 0x7B-0x7E). Duplicates are removed
/// preserving order. When `exclude_ambiguous` is set, every character
/// of [`AMBIGUOUS`] is removed. Returns [`PassgenError::EmptyCharset`]
/// if nothing remains.
pub fn charset(config: &Config) -> Result<String, PassgenError> {
    let mut out = String::with_capacity(94);
    if config.include_upper {
        for b in b'A'..=b'Z' {
            push_char(&mut out, b as char, config.exclude_ambiguous);
        }
    }
    if config.include_lower {
        for b in b'a'..=b'z' {
            push_char(&mut out, b as char, config.exclude_ambiguous);
        }
    }
    if config.include_digits {
        for b in b'0'..=b'9' {
            push_char(&mut out, b as char, config.exclude_ambiguous);
        }
    }
    if config.include_symbols {
        for range in [0x21u8..=0x2F, 0x3A..=0x40, 0x5B..=0x60, 0x7B..=0x7E] {
            for b in range {
                push_char(&mut out, b as char, config.exclude_ambiguous);
            }
        }
    }
    if out.is_empty() {
        Err(PassgenError::EmptyCharset)
    } else {
        Ok(out)
    }
}

fn validate_require_each_type(config: &Config, charset_str: &str) -> Result<(), PassgenError> {
    let selected = selected_mask(config);
    if (selected.count_ones() as usize) > config.length {
        return Err(PassgenError::UnsatisfiableConstraint);
    }
    let mut present = 0u32;
    for &b in charset_str.as_bytes() {
        present |= type_bit(b);
    }
    if present & selected != selected {
        return Err(PassgenError::UnsatisfiableConstraint);
    }
    Ok(())
}

/// Validate `config`: length within `MIN_LENGTH..=MAX_LENGTH`, non-empty
/// character set, and — when `require_each_type` is set — no more selected
/// types than `length` and at least one character of every selected type
/// remaining after ambiguous-character exclusion.
pub fn validate(config: &Config) -> Result<(), PassgenError> {
    if !(MIN_LENGTH..=MAX_LENGTH).contains(&config.length) {
        return Err(PassgenError::LengthOutOfRange {
            length: config.length,
        });
    }
    let cs = charset(config)?;
    if config.require_each_type {
        validate_require_each_type(config, &cs)?;
    }
    Ok(())
}

/// Generate a password using [`SystemRandom`].
pub fn generate(config: &Config) -> Result<Zeroizing<String>, PassgenError> {
    generate_with_source(config, &mut SystemRandom)
}

/// Generate a password using the supplied random source.
///
/// Uses rejection sampling: with `N = charset.len()` (all ASCII) and
/// `T = 256 - (256 % N)` (an `u16`, so `T = 256` when `N` divides 256),
/// bytes `>= T` are rejected and the character index is `b % N`, which
/// is uniformly distributed. Random bytes are drawn in batches into a
/// fixed [`Zeroizing`] 256-byte buffer; the candidate index bytes live
/// in a [`Zeroizing`] `Vec` and are cleared on every retry.
///
/// When `require_each_type` is set, the whole candidate is generated
/// first and checked with a type bitmask; incomplete candidates are
/// discarded and regenerated (never patched by insertion/replacement),
/// up to [`MAX_ATTEMPTS`] attempts in total.
pub fn generate_with_source<R: RandomSource>(
    config: &Config,
    rng: &mut R,
) -> Result<Zeroizing<String>, PassgenError> {
    validate(config)?;
    let cs = charset(config)?;
    let charset_bytes = cs.as_bytes();
    let n = charset_bytes.len();
    debug_assert!((1..=94).contains(&n));
    // u16 so that T == 256 does not overflow when N divides 256.
    let threshold: u16 = 256u16 - (256u16 % n as u16);

    let mut accepted: Option<Zeroizing<Vec<u8>>> = None;
    for _attempt in 0..MAX_ATTEMPTS {
        let mut candidate = Zeroizing::new(Vec::<u8>::with_capacity(config.length));
        let mut batches = 0usize;
        while candidate.len() < config.length {
            batches += 1;
            if batches > MAX_BATCHES_PER_CANDIDATE {
                return Err(PassgenError::RetryLimitExceeded);
            }
            let mut buffer = Zeroizing::new([0u8; 256]);
            rng.fill(&mut *buffer)?;
            for &b in buffer.iter() {
                let len = candidate.len();
                if len >= config.length {
                    break;
                }
                if u16::from(b) >= threshold {
                    continue;
                }
                candidate.push((b as usize % n) as u8);
            }
        }
        if !config.require_each_type {
            accepted = Some(candidate);
            break;
        }
        let required = selected_mask(config);
        let mut mask = 0u32;
        for &idx in candidate.iter() {
            mask |= type_bit(charset_bytes[idx as usize]);
        }
        if mask & required == required {
            accepted = Some(candidate);
            break;
        }
        // Clear the rejected candidate before the next attempt
        // (it is additionally zeroized on drop via Zeroizing).
        for byte in candidate.iter_mut() {
            *byte = 0;
        }
        candidate.clear();
    }

    let mut candidate = accepted.ok_or(PassgenError::RetryLimitExceeded)?;
    // Map index bytes to character bytes in place. N <= 94, so every
    // index fits in a u8.
    for byte in candidate.iter_mut() {
        *byte = charset_bytes[*byte as usize];
    }
    // Take the Vec out of the Zeroizing wrapper to avoid a copy in
    // String::from_utf8; the (now empty) wrapper drops harmlessly.
    let raw: Vec<u8> = std::mem::take(&mut *candidate);
    match String::from_utf8(raw) {
        Ok(s) => Ok(Zeroizing::new(s)),
        Err(err) => {
            // Unreachable in practice: charset is pure ASCII. Zeroize
            // the bytes and report without leaking any content.
            let mut bytes = err.into_bytes();
            bytes.zeroize();
            Err(PassgenError::RandomSourceFailed)
        }
    }
}

/// Probability that a uniformly random string of `config.length`
/// characters over `charset_str` contains at least one character of
/// every selected type, computed by DP over type masks:
/// `newdp[mask | bit] += dp[mask] * (count_type / N)`.
fn required_probability(config: &Config, charset_str: &str) -> Result<f64, PassgenError> {
    let bytes = charset_str.as_bytes();
    let n = bytes.len();
    if n == 0 {
        return Err(PassgenError::EmptyCharset);
    }
    let n_f = n as f64;
    let required = selected_mask(config);
    let mut types: Vec<(u32, usize)> = Vec::with_capacity(4);
    for bit in [BIT_UPPER, BIT_LOWER, BIT_DIGIT, BIT_SYMBOL] {
        if required & bit == 0 {
            continue;
        }
        let count = bytes.iter().filter(|&&b| type_bit(b) == bit).count();
        if count == 0 {
            return Err(PassgenError::UnsatisfiableConstraint);
        }
        types.push((bit, count));
    }
    let mut dp = [0f64; 16];
    dp[0] = 1.0;
    for _step in 0..config.length {
        let mut newdp = [0f64; 16];
        for (mask, &p) in dp.iter().enumerate() {
            if p == 0.0 {
                continue;
            }
            for &(bit, count) in &types {
                newdp[mask | bit as usize] += p * (count as f64 / n_f);
            }
        }
        dp = newdp;
    }
    Ok(dp[required as usize])
}

/// Entropy (in bits) of passwords generated under `config`.
///
/// Without `require_each_type` this is `L * log2(N)`. With the
/// constraint it is `L * log2(N) + log2(P)`, where `P` is the exact
/// probability (see `required_probability`) that a uniform string
/// satisfies the constraint, clamped to at most 1.
pub fn entropy_bits(config: &Config) -> Result<f64, PassgenError> {
    validate(config)?;
    let cs = charset(config)?;
    let n = cs.len() as f64;
    let l = config.length as f64;
    let unconstrained = l * n.log2();
    if !config.require_each_type {
        return Ok(unconstrained);
    }
    let p = required_probability(config, &cs)?;
    if p <= 0.0 || !p.is_finite() {
        return Err(PassgenError::UnsatisfiableConstraint);
    }
    let p = p.min(1.0);
    Ok(unconstrained + p.log2())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Strength {
    VeryWeak,
    Weak,
    Fair,
    Strong,
    VeryStrong,
}

impl Strength {
    pub fn label(&self) -> &'static str {
        match self {
            Self::VeryWeak => "很弱",
            Self::Weak => "弱",
            Self::Fair => "中等",
            Self::Strong => "强",
            Self::VeryStrong => "很强",
        }
    }
}

/// Classify an entropy value: `< 28` VeryWeak, `< 36` Weak,
/// `< 60` Fair, `< 128` Strong, otherwise VeryStrong.
/// NaN is fail-closed to VeryWeak (it must never read as strong).
pub fn strength_for_entropy(bits: f64) -> Strength {
    if bits.is_nan() || bits < 28.0 {
        Strength::VeryWeak
    } else if bits < 36.0 {
        Strength::Weak
    } else if bits < 60.0 {
        Strength::Fair
    } else if bits < 128.0 {
        Strength::Strong
    } else {
        Strength::VeryStrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- deterministic test random sources (test-only) ----

    /// Serves bytes from a fixed queue, cycling when exhausted,
    /// and counts `fill` calls.
    struct QueueRng {
        data: Vec<u8>,
        pos: usize,
        calls: usize,
    }

    impl QueueRng {
        fn new(data: Vec<u8>) -> Self {
            Self {
                data,
                pos: 0,
                calls: 0,
            }
        }
    }

    impl RandomSource for QueueRng {
        fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError> {
            self.calls += 1;
            for b in dest.iter_mut() {
                *b = if self.data.is_empty() {
                    0
                } else {
                    self.data[self.pos % self.data.len()]
                };
                self.pos += 1;
            }
            Ok(())
        }
    }

    /// Always fills with the same byte; counts `fill` calls.
    struct ConstRng {
        byte: u8,
        calls: usize,
    }

    impl RandomSource for ConstRng {
        fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError> {
            self.calls += 1;
            dest.fill(self.byte);
            Ok(())
        }
    }

    /// Always fails; counts `fill` calls.
    struct FailingRng {
        calls: usize,
    }

    impl RandomSource for FailingRng {
        fn fill(&mut self, _dest: &mut [u8]) -> Result<(), PassgenError> {
            self.calls += 1;
            Err(PassgenError::RandomSourceFailed)
        }
    }

    /// First fill yields only byte 0 (single class); later fills cycle
    /// through a pattern covering all four classes.
    struct FlakyRng {
        calls: usize,
    }

    impl RandomSource for FlakyRng {
        fn fill(&mut self, dest: &mut [u8]) -> Result<(), PassgenError> {
            self.calls += 1;
            if self.calls == 1 {
                dest.fill(0);
            } else {
                let pattern = [0u8, 26, 52, 62];
                for (i, b) in dest.iter_mut().enumerate() {
                    *b = pattern[i % pattern.len()];
                }
            }
            Ok(())
        }
    }

    // ---- helpers ----

    fn cfg_with(length: usize, upper: bool, lower: bool, digits: bool, symbols: bool) -> Config {
        Config {
            length,
            include_upper: upper,
            include_lower: lower,
            include_digits: digits,
            include_symbols: symbols,
            exclude_ambiguous: false,
            require_each_type: true,
        }
    }

    fn mask_of(s: &str) -> u32 {
        s.bytes().map(type_bit).fold(0u32, |acc, b| acc | b)
    }

    // ---- Config / constants ----

    #[test]
    fn default_config_values() {
        let c = Config::default();
        assert_eq!(c.length, 32);
        assert!(c.include_upper);
        assert!(c.include_lower);
        assert!(c.include_digits);
        assert!(c.include_symbols);
        assert!(!c.exclude_ambiguous);
        assert!(c.require_each_type);
        // Copy/Clone/PartialEq sanity.
        let d = c;
        assert_eq!(c, d);
        assert_eq!(MIN_LENGTH, 4);
        assert_eq!(MAX_LENGTH, 128);
        assert_eq!(MAX_ATTEMPTS, 10_000);
        assert_eq!(AMBIGUOUS, "0O1lIo");
    }

    // ---- charset ----

    #[test]
    fn charset_all_types_order_unique_no_duplicates() {
        let cs = charset(&Config::default()).unwrap();
        assert_eq!(cs.len(), 94);
        // Order: A-Z, a-z, 0-9, symbols.
        assert!(cs.starts_with("ABCDEFGHIJKLMNOPQRSTUVWXYZ"));
        assert!(cs[26..].starts_with("abcdefghijklmnopqrstuvwxyz"));
        assert!(cs[52..].starts_with("0123456789"));
        assert!(cs[62..].starts_with('!'));
        assert!(cs.ends_with('~'));
        // De-duplication: all 94 characters distinct.
        let mut sorted: Vec<u8> = cs.bytes().collect();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 94);
        // All ASCII.
        assert!(cs.is_ascii());
    }

    #[test]
    fn charset_symbols_exactly_32_ascii_punctuation() {
        let config = cfg_with(8, false, false, false, true);
        let cs = charset(&config).unwrap();
        assert_eq!(cs.len(), 32);
        assert_eq!(cs, "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~");
        assert_eq!(cs.bytes().filter(|&b| is_symbol_byte(b)).count(), 32);
    }

    #[test]
    fn charset_exclude_ambiguous_removes_all_six() {
        let config = Config {
            exclude_ambiguous: true,
            ..Default::default()
        };
        let cs = charset(&config).unwrap();
        assert_eq!(cs.len(), 94 - 6);
        for ch in AMBIGUOUS.chars() {
            assert!(!cs.contains(ch), "{ch} must be excluded");
        }
        // Explicitly: 0, O, 1, l, I, o are all gone.
        for ch in ['0', 'O', '1', 'l', 'I', 'o'] {
            assert!(!cs.contains(ch));
        }
        // Neighbours remain.
        for ch in ['2', 'P', '2', 'k', 'J', 'n', '9', 'Z', 'z'] {
            assert!(cs.contains(ch), "{ch} must remain");
        }
    }

    #[test]
    fn charset_selective_subsets() {
        assert_eq!(
            charset(&cfg_with(8, true, false, false, false)).unwrap(),
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
        );
        assert_eq!(
            charset(&cfg_with(8, false, true, false, false)).unwrap(),
            "abcdefghijklmnopqrstuvwxyz"
        );
        assert_eq!(
            charset(&cfg_with(8, false, false, true, false)).unwrap(),
            "0123456789"
        );
    }

    #[test]
    fn charset_empty_is_error() {
        let config = cfg_with(8, false, false, false, false);
        assert_eq!(charset(&config), Err(PassgenError::EmptyCharset));
        assert_eq!(validate(&config), Err(PassgenError::EmptyCharset));
    }

    // ---- validate ----

    #[test]
    fn validate_length_boundaries() {
        for len in [3usize, 129, 0, 1000] {
            let config = cfg_with(len, true, true, true, true);
            assert_eq!(
                validate(&config),
                Err(PassgenError::LengthOutOfRange { length: len })
            );
        }
        for len in [4usize, 32, 128] {
            let config = cfg_with(len, true, true, true, true);
            assert_eq!(validate(&config), Ok(()));
        }
    }

    #[test]
    fn validate_require_length_less_than_type_count() {
        // Public path: length 4 (minimum) with all 4 types is OK, and
        // length 4 with 3 required types is OK too.
        assert_eq!(validate(&cfg_with(4, true, true, true, true)), Ok(()));
        // selected-types > length cannot be reached through `validate`
        // when length >= MIN_LENGTH (= 4) and there are at most 4 types,
        // so exercise the extracted require-check directly: 4 selected
        // types with length 3 (and similar) must be unsatisfiable.
        let cs = charset(&cfg_with(3, true, true, true, true)).unwrap();
        let config = cfg_with(3, true, true, true, true);
        assert_eq!(
            validate_require_each_type(&config, &cs),
            Err(PassgenError::UnsatisfiableConstraint)
        );
        let config2 = cfg_with(2, true, true, true, false);
        let cs2 = charset(&config2).unwrap();
        assert_eq!(
            validate_require_each_type(&config2, &cs2),
            Err(PassgenError::UnsatisfiableConstraint)
        );
    }

    #[test]
    fn validate_require_type_missing_after_exclusion() {
        // Defensive branch: if a selected type has no surviving
        // character in the charset, the require-check fails.
        let config = cfg_with(8, true, false, true, false);
        // Hand-built charset without any digit.
        assert_eq!(
            validate_require_each_type(&config, "ABCXYZ"),
            Err(PassgenError::UnsatisfiableConstraint)
        );
        assert_eq!(validate_require_each_type(&config, "ABC012"), Ok(()));
    }

    // ---- generation ----

    #[test]
    fn generate_rejection_sampling_rejects_bytes_at_or_above_threshold() {
        // Digits only: N = 10, T = 256 - (256 % 10) = 250.
        // 255 and 250 must be rejected; 249 (249 % 10 = 9) accepted.
        let mut config = cfg_with(4, false, false, true, false);
        config.require_each_type = false;
        let mut rng = QueueRng::new(vec![255, 250, 249, 0, 9, 10]);
        let pw = generate_with_source(&config, &mut rng).unwrap();
        assert_eq!(&*pw, "9090");
        assert_eq!(pw.len(), 4);
    }

    #[test]
    fn generate_exact_mapping_all_types() {
        // All types: N = 94, T = 188. Bytes < 94 map to themselves:
        // 0 -> 'A', 26 -> 'a', 52 -> '0', 62 -> '!'.
        let config = cfg_with(4, true, true, true, true);
        let mut rng = QueueRng::new(vec![0, 26, 52, 62]);
        let pw = generate_with_source(&config, &mut rng).unwrap();
        assert_eq!(&*pw, "Aa0!");
        assert_eq!(mask_of(&pw), BIT_UPPER | BIT_LOWER | BIT_DIGIT | BIT_SYMBOL);
    }

    #[test]
    fn generate_retry_then_succeed_counts_attempts() {
        let config = cfg_with(4, true, true, true, true);
        let mut rng = FlakyRng { calls: 0 };
        let pw = generate_with_source(&config, &mut rng).unwrap();
        assert_eq!(&*pw, "Aa0!");
        // One failed attempt (all 'A') + one successful attempt,
        // one 256-byte fill per attempt.
        assert_eq!(rng.calls, 2);
    }

    #[test]
    fn generate_retry_limit_exceeded_when_never_satisfying() {
        let config = cfg_with(4, true, true, true, true);
        let mut rng = ConstRng { byte: 0, calls: 0 };
        let result = generate_with_source(&config, &mut rng);
        assert_eq!(result, Err(PassgenError::RetryLimitExceeded));
        assert_eq!(rng.calls, MAX_ATTEMPTS);
    }

    #[test]
    fn generate_all_rejected_bytes_hit_batch_cap() {
        // 0xFF >= T=188 for the default 94-char set: every byte rejected.
        // The per-candidate batch cap must terminate instead of looping.
        let config = cfg_with(4, true, true, true, true);
        let mut rng = ConstRng {
            byte: 0xFF,
            calls: 0,
        };
        let result = generate_with_source(&config, &mut rng);
        assert_eq!(result, Err(PassgenError::RetryLimitExceeded));
        assert_eq!(rng.calls, MAX_BATCHES_PER_CANDIDATE);
    }

    #[test]
    fn generate_without_require_accepts_single_class() {
        let mut config = cfg_with(4, true, true, true, true);
        config.require_each_type = false;
        let mut rng = ConstRng { byte: 0, calls: 0 };
        let pw = generate_with_source(&config, &mut rng).unwrap();
        assert_eq!(&*pw, "AAAA");
        assert_eq!(rng.calls, 1);
    }

    #[test]
    fn generate_random_source_failure_propagates() {
        let config = cfg_with(8, true, true, true, true);
        let mut rng = FailingRng { calls: 0 };
        assert_eq!(
            generate_with_source(&config, &mut rng),
            Err(PassgenError::RandomSourceFailed)
        );
        assert_eq!(rng.calls, 1);
    }

    #[test]
    fn generate_validates_before_drawing_randomness() {
        let config = cfg_with(3, true, true, true, true);
        let mut rng = ConstRng { byte: 0, calls: 0 };
        assert_eq!(
            generate_with_source(&config, &mut rng),
            Err(PassgenError::LengthOutOfRange { length: 3 })
        );
        assert_eq!(rng.calls, 0);

        let config = cfg_with(8, false, false, false, false);
        let mut rng = ConstRng { byte: 0, calls: 0 };
        assert_eq!(
            generate_with_source(&config, &mut rng),
            Err(PassgenError::EmptyCharset)
        );
        assert_eq!(rng.calls, 0);
    }

    #[test]
    fn generate_system_random_default_properties() {
        let config = Config::default();
        let pw = generate(&config).unwrap();
        assert_eq!(pw.len(), 32);
        let cs = charset(&config).unwrap();
        assert!(pw.chars().all(|c| cs.contains(c)));
        assert_eq!(mask_of(&pw), BIT_UPPER | BIT_LOWER | BIT_DIGIT | BIT_SYMBOL);
    }

    #[test]
    fn generate_length_bounds_with_queue_rng() {
        // Length 4 and 128 both generatable (digits only, cycling queue).
        for len in [4usize, 128] {
            let mut config = cfg_with(len, false, false, true, false);
            config.require_each_type = false;
            let mut rng = QueueRng::new(vec![1, 2, 3]);
            let pw = generate_with_source(&config, &mut rng).unwrap();
            assert_eq!(pw.len(), len);
            assert!(pw.bytes().all(|b| b.is_ascii_digit()));
        }
        // Lengths 3 and 129 rejected.
        for len in [3usize, 129] {
            let config = cfg_with(len, false, false, true, false);
            let mut rng = QueueRng::new(vec![1]);
            assert_eq!(
                generate_with_source(&config, &mut rng),
                Err(PassgenError::LengthOutOfRange { length: len })
            );
        }
    }

    #[test]
    fn generate_exclude_ambiguous_output_contains_none() {
        let config = Config {
            exclude_ambiguous: true,
            ..Default::default()
        };
        let config_len = config.length;
        let pw = generate(&config).unwrap();
        assert_eq!(pw.len(), config_len);
        for ch in AMBIGUOUS.chars() {
            assert!(!pw.contains(ch));
        }
    }

    // ---- entropy ----

    #[test]
    fn entropy_unconstrained_matches_hand_calculation() {
        // Digits only, length 10: H = 10 * log2(10).
        let mut config = cfg_with(10, false, false, true, false);
        config.require_each_type = false;
        let expected = 10.0 * (10f64).log2();
        let h = entropy_bits(&config).unwrap();
        assert!((h - expected).abs() < 1e-12, "h={h} expected={expected}");

        // Symbols only, length 8: H = 8 * log2(32) = 8 * 5 = 40.
        let mut config = cfg_with(8, false, false, false, true);
        config.require_each_type = false;
        let h = entropy_bits(&config).unwrap();
        assert!((h - 40.0).abs() < 1e-12);
    }

    #[test]
    fn entropy_constrained_matches_exhaustive_enumeration() {
        // Upper + digits, length 4: N = 36, total 36^4 = 1_679_616
        // strings (fast enough), checked through the public API.
        // A length-3 variant against the DP helper is covered by
        // `entropy_constrained_helper_length3_exhaustive` below.
        let config = cfg_with(4, true, false, true, false);
        let cs = charset(&config).unwrap();
        let bytes = cs.as_bytes();
        let n = bytes.len();
        let l = config.length;
        let total = n.pow(l as u32);
        let mut satisfying = 0usize;
        for counter in 0..total {
            let mut x = counter;
            let mut mask = 0u32;
            for _ in 0..l {
                let idx = x % n;
                x /= n;
                mask |= type_bit(bytes[idx]);
            }
            if mask & (BIT_UPPER | BIT_DIGIT) == (BIT_UPPER | BIT_DIGIT) {
                satisfying += 1;
            }
        }
        let p_exhaustive = satisfying as f64 / total as f64;
        let p_dp = required_probability(&config, &cs).unwrap();
        assert!(
            (p_dp - p_exhaustive).abs() < 1e-12,
            "dp={p_dp} exhaustive={p_exhaustive}"
        );
        // And via the public entropy value: P = 2^(H - L*log2(N)).
        let h = entropy_bits(&config).unwrap();
        let p_from_h = (h - l as f64 * (n as f64).log2()).exp2();
        assert!(
            (p_from_h - p_exhaustive).abs() < 1e-12,
            "from_h={p_from_h} exhaustive={p_exhaustive}"
        );
    }

    #[test]
    fn entropy_constrained_helper_length3_exhaustive() {
        // Length-3 exhaustive check against the DP helper directly
        // (public entropy_bits enforces MIN_LENGTH = 4).
        let config = Config {
            length: 3,
            ..cfg_with(3, true, false, true, false)
        };
        let cs = charset(&config).unwrap();
        let bytes = cs.as_bytes();
        let n = bytes.len();
        let total = n.pow(3);
        let mut satisfying = 0usize;
        for counter in 0..total {
            let mut x = counter;
            let mut mask = 0u32;
            for _ in 0..3 {
                mask |= type_bit(bytes[x % n]);
                x /= n;
            }
            if mask == BIT_UPPER | BIT_DIGIT {
                satisfying += 1;
            }
        }
        let p_exhaustive = satisfying as f64 / total as f64;
        let p_dp = required_probability(&config, &cs).unwrap();
        assert!((p_dp - p_exhaustive).abs() < 1e-12);
    }

    #[test]
    fn entropy_constrained_below_unconstrained_and_positive() {
        let config = cfg_with(4, true, true, true, true);
        let h = entropy_bits(&config).unwrap();
        let unconstrained = 4.0 * (94f64).log2();
        assert!(h > 0.0);
        assert!(h < unconstrained);
        // Single selected type with require: constraint is vacuous,
        // P = 1, so H equals the unconstrained value.
        let single = cfg_with(10, false, false, true, false);
        let h_single = entropy_bits(&single).unwrap();
        assert!((h_single - 10.0 * (10f64).log2()).abs() < 1e-12);
    }

    #[test]
    fn entropy_errors() {
        assert_eq!(
            entropy_bits(&cfg_with(3, true, true, true, true)),
            Err(PassgenError::LengthOutOfRange { length: 3 })
        );
        assert_eq!(
            entropy_bits(&cfg_with(129, true, true, true, true)),
            Err(PassgenError::LengthOutOfRange { length: 129 })
        );
        assert_eq!(
            entropy_bits(&cfg_with(8, false, false, false, false)),
            Err(PassgenError::EmptyCharset)
        );
    }

    // ---- strength ----

    #[test]
    fn strength_boundaries_and_labels() {
        assert_eq!(strength_for_entropy(-1.0), Strength::VeryWeak);
        assert_eq!(strength_for_entropy(0.0), Strength::VeryWeak);
        assert_eq!(strength_for_entropy(27.999_999), Strength::VeryWeak);
        assert_eq!(strength_for_entropy(28.0), Strength::Weak);
        assert_eq!(strength_for_entropy(35.999_999), Strength::Weak);
        assert_eq!(strength_for_entropy(36.0), Strength::Fair);
        assert_eq!(strength_for_entropy(59.999_999), Strength::Fair);
        assert_eq!(strength_for_entropy(60.0), Strength::Strong);
        assert_eq!(strength_for_entropy(127.999_999), Strength::Strong);
        assert_eq!(strength_for_entropy(128.0), Strength::VeryStrong);
        assert_eq!(strength_for_entropy(10_000.0), Strength::VeryStrong);
        // NaN must fail closed, never read as strong.
        assert_eq!(strength_for_entropy(f64::NAN), Strength::VeryWeak);

        assert_eq!(Strength::VeryWeak.label(), "很弱");
        assert_eq!(Strength::Weak.label(), "弱");
        assert_eq!(Strength::Fair.label(), "中等");
        assert_eq!(Strength::Strong.label(), "强");
        assert_eq!(Strength::VeryStrong.label(), "很强");
    }

    // ---- error surface ----

    #[test]
    fn error_display_and_debug_carry_no_secret_data() {
        // Display/Debug of every variant are fixed strings (plus, for
        // LengthOutOfRange, the numeric length only).
        for e in [
            PassgenError::EmptyCharset,
            PassgenError::UnsatisfiableConstraint,
            PassgenError::RetryLimitExceeded,
            PassgenError::RandomSourceFailed,
        ] {
            assert!(!e.to_string().is_empty());
            assert!(!format!("{e:?}").is_empty());
        }
        let e = PassgenError::LengthOutOfRange { length: 3 };
        assert!(e.to_string().contains('3'));
        assert!(format!("{e:?}").contains('3'));
        // Error trait object compatibility.
        let boxed: Box<dyn std::error::Error> = Box::new(PassgenError::EmptyCharset);
        assert!(!boxed.to_string().is_empty());
    }
}
