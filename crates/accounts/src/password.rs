//! Argon2id PHC hashing and password/PIN policy.
//!
//! The cryptographic implementation comes from the audited pure-Rust
//! `argon2` 0.5.3 crate (`Argon2id`, version `0x13`, PHC string format).
//! No custom key derivation or password hash is implemented here.

use alloc::string::ToString;

use argon2::password_hash::SaltString;
use argon2::{Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version};

use crate::AccountError;

/// Minimum password length in Unicode scalar values.
pub const MIN_PASSWORD_CHARS: usize = 8;
/// Maximum password length in UTF-8 bytes accepted by the policy.
pub const MAX_PASSWORD_BYTES: usize = 256;
/// Maximum stored PHC string length in ASCII bytes.
pub const MAX_PHC_LEN: usize = 128;
/// Minimum Argon2 salt length in bytes.
pub const MIN_SALT_LEN: usize = 8;
/// Maximum Argon2 salt length in bytes supported by the PHC implementation.
pub const MAX_SALT_LEN: usize = 64;

/// Upper bounds accepted when verifying a stored PHC hash. These prevent a
/// malformed or untrusted PHC string from requesting unbounded memory or CPU.
const MAX_VERIFY_M_COST: u32 = 262_144;
const MAX_VERIFY_T_COST: u32 = 10;
const MAX_VERIFY_P_COST: u32 = 8;
const MIN_OUTPUT_LEN: usize = 16;
const MAX_OUTPUT_LEN: usize = 64;

/// Argon2id parameters used for new hashes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PasswordParams {
    /// Memory cost in KiB.
    pub m_kib: u32,
    /// Iteration count.
    pub t_cost: u32,
    /// Parallelism lanes.
    pub p_cost: u32,
    /// Output tag length in bytes.
    pub output_len: usize,
}

impl PasswordParams {
    /// Returns true when the parameters are within the local safety bounds.
    pub const fn is_supported(&self) -> bool {
        self.m_kib >= 8
            && self.m_kib <= MAX_VERIFY_M_COST
            && self.t_cost >= 1
            && self.t_cost <= MAX_VERIFY_T_COST
            && self.p_cost >= 1
            && self.p_cost <= MAX_VERIFY_P_COST
            && self.m_kib >= self.p_cost.saturating_mul(8)
            && self.output_len >= MIN_OUTPUT_LEN
            && self.output_len <= MAX_OUTPUT_LEN
    }
}

/// Production password hashing parameters: Argon2id, 19 MiB, two passes, one
/// lane, 32-byte tag. Passwords are re-hashed only on password change or an
/// explicit parameter upgrade; periodic forced rotation is not used.
pub const DEFAULT_PASSWORD_PARAMS: PasswordParams = PasswordParams {
    m_kib: 19_456,
    t_cost: 2,
    p_cost: 1,
    output_len: 32,
};

/// Deliberately low-cost parameters for host unit tests only. Never use these
/// for real account storage.
pub const TEST_ONLY_LOW_COST_PARAMS: PasswordParams = PasswordParams {
    m_kib: 64,
    t_cost: 1,
    p_cost: 1,
    output_len: 32,
};

/// Password and PIN policy failures. Errors never include the secret value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PasswordPolicyError {
    /// Fewer than eight characters.
    TooShort,
    /// More than 256 UTF-8 bytes.
    TooLong,
    /// The secret contains only whitespace.
    WhitespaceOnly,
    /// A NUL or control character is present.
    InvalidCharacter,
    /// The password contains the account username.
    ContainsUsername,
    /// A known common/weak password pattern is present.
    CommonWeak,
    /// The secret is a short repeated pattern.
    RepeatedPattern,
    /// The secret is a simple ascending or descending sequence.
    SequentialPattern,
    /// A PIN is not 4 to 8 digits.
    InvalidPinLength,
    /// A PIN contains a non-digit byte.
    NonDigitPin,
    /// A PIN is common, repeated or sequential.
    WeakPin,
}

impl PasswordPolicyError {
    /// Stable short description suitable for a local validation message.
    pub const fn description(self) -> &'static str {
        match self {
            Self::TooShort => "password must have at least 8 characters",
            Self::TooLong => "password is too long",
            Self::WhitespaceOnly => "password cannot be only whitespace",
            Self::InvalidCharacter => "password contains a control character",
            Self::ContainsUsername => "password contains the username",
            Self::CommonWeak => "password is a common weak choice",
            Self::RepeatedPattern => "password repeats a short pattern",
            Self::SequentialPattern => "password is a simple sequence",
            Self::InvalidPinLength => "PIN must have 4 to 8 digits",
            Self::NonDigitPin => "PIN must contain only digits",
            Self::WeakPin => "PIN is too easy to guess",
        }
    }
}

/// Fixed-capacity PHC string stored in an account record.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PhcString {
    bytes: [u8; MAX_PHC_LEN],
    len: u8,
}

impl core::fmt::Debug for PhcString {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("PhcString(<redacted>)")
    }
}

impl PhcString {
    /// Copies a bounded ASCII PHC string.
    pub fn parse(input: &str) -> Result<Self, AccountError> {
        let raw = input.as_bytes();
        if raw.is_empty() || raw.len() > MAX_PHC_LEN || !raw.is_ascii() || raw.contains(&0) {
            return Err(AccountError::MalformedHash);
        }
        let mut bytes = [0u8; MAX_PHC_LEN];
        bytes[..raw.len()].copy_from_slice(raw);
        Ok(Self {
            bytes,
            len: raw.len() as u8,
        })
    }

    /// Returns the PHC string text.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// Returns the encoded length.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when empty. Stored hashes are never empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

fn validate_salt(salt: &[u8]) -> Result<(), AccountError> {
    if salt.len() < MIN_SALT_LEN || salt.len() > MAX_SALT_LEN {
        return Err(AccountError::InvalidSalt);
    }
    Ok(())
}

/// Hashes a password, PIN or recovery key with Argon2id and returns its PHC
/// string. The caller supplies a fresh salt of 8 to 64 bytes; real services
/// must draw that salt from an operating-system random source.
pub fn hash_secret(
    secret: &str,
    salt: &[u8],
    params: &PasswordParams,
) -> Result<PhcString, AccountError> {
    validate_salt(salt)?;
    if !params.is_supported() {
        return Err(AccountError::InvalidParams);
    }
    let argon_params = Params::new(
        params.m_kib,
        params.t_cost,
        params.p_cost,
        Some(params.output_len),
    )
    .map_err(|_| AccountError::InvalidParams)?;
    let salt_string = SaltString::encode_b64(salt).map_err(|_| AccountError::InvalidSalt)?;
    let hasher = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let hash = hasher
        .hash_password(secret.as_bytes(), &salt_string)
        .map_err(|_| AccountError::HashFailure)?;
    let text = hash.to_string();
    PhcString::parse(&text)
}

fn parse_valid_argon2id(phc: &PhcString) -> Result<PasswordHash<'_>, AccountError> {
    let text = phc.as_str();
    if !text.starts_with("$argon2id$v=19$") {
        return Err(AccountError::MalformedHash);
    }
    let parsed = PasswordHash::new(text).map_err(|_| AccountError::MalformedHash)?;
    if parsed.algorithm.as_str() != "argon2id"
        || parsed.version != Some(0x13)
        || parsed.salt.is_none()
        || parsed.hash.is_none()
    {
        return Err(AccountError::MalformedHash);
    }
    let params = Params::try_from(&parsed).map_err(|_| AccountError::MalformedHash)?;
    if params.m_cost() > MAX_VERIFY_M_COST
        || params.t_cost() > MAX_VERIFY_T_COST
        || params.p_cost() > MAX_VERIFY_P_COST
        || params.m_cost() < params.p_cost().saturating_mul(8)
    {
        return Err(AccountError::MalformedHash);
    }
    let output_len = params
        .output_len()
        .unwrap_or(Params::DEFAULT_OUTPUT_LEN);
    if !(MIN_OUTPUT_LEN..=MAX_OUTPUT_LEN).contains(&output_len) {
        return Err(AccountError::MalformedHash);
    }
    Ok(parsed)
}

/// Verifies a secret against a stored Argon2id PHC string.
///
/// Returns `Ok(false)` only for a well-formed Argon2id hash whose tag does not
/// match. Malformed or non-Argon2id hashes fail closed with an error.
pub fn verify_secret(secret: &str, phc: &PhcString) -> Result<bool, AccountError> {
    let parsed = parse_valid_argon2id(phc)?;
    match Argon2::default().verify_password(secret.as_bytes(), &parsed) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::Password) => Ok(false),
        Err(_) => Err(AccountError::MalformedHash),
    }
}

/// Returns true when a stored hash uses different parameters than `desired`.
pub fn needs_rehash(phc: &PhcString, desired: &PasswordParams) -> Result<bool, AccountError> {
    if !desired.is_supported() {
        return Err(AccountError::InvalidParams);
    }
    let parsed = parse_valid_argon2id(phc)?;
    let params = Params::try_from(&parsed).map_err(|_| AccountError::MalformedHash)?;
    let output_len = params
        .output_len()
        .unwrap_or(Params::DEFAULT_OUTPUT_LEN);
    Ok(params.m_cost() != desired.m_kib
        || params.t_cost() != desired.t_cost
        || params.p_cost() != desired.p_cost
        || output_len != desired.output_len)
}

fn contains_ascii_case_insensitive(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(left, right)| left.to_ascii_lowercase() == right.to_ascii_lowercase())
    })
}

fn repeated_pattern(lower: &[u8]) -> bool {
    let len = lower.len();
    if len < 4 {
        return false;
    }
    for period in 1..=(len / 2) {
        if len % period == 0 && lower.iter().enumerate().all(|(i, b)| *b == lower[i % period]) {
            return true;
        }
    }
    false
}

fn sequential_pattern(lower: &[u8]) -> bool {
    if lower.len() < 4 {
        return false;
    }
    let ascending = lower
        .windows(2)
        .all(|pair| pair[1] == pair[0].wrapping_add(1) && pair[0].is_ascii_alphanumeric());
    let descending = lower
        .windows(2)
        .all(|pair| pair[1].wrapping_add(1) == pair[0] && pair[0].is_ascii_alphanumeric());
    ascending || descending
}

const COMMON_WEAK_PASSWORDS: &[&[u8]] = &[
    b"password",
    b"passw0rd",
    b"12345678",
    b"123456789",
    b"1234567890",
    b"qwertyui",
    b"qwerty",
    b"letmein",
    b"welcome",
    b"admin",
    b"iloveyou",
    b"abc123",
    b"monkey",
    b"dragon",
    b"football",
    b"baseball",
    b"sunshine",
    b"princess",
    b"master",
    b"login",
    b"trustno1",
    b"changeme",
    b"default",
];

/// Checks local password policy. Passphrases with spaces are allowed.
///
/// The check is intentionally local and deterministic: length of at least
/// eight characters, not only whitespace, no control/NUL bytes, no username,
/// no common weak choice, no short repeated pattern and no simple sequence.
/// Usernames shorter than three bytes are ignored for the containment check so
/// short names do not reject nearly every password.
pub fn validate_password(password: &str, username: &str) -> Result<(), PasswordPolicyError> {
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(PasswordPolicyError::TooLong);
    }
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(PasswordPolicyError::TooShort);
    }
    if password.as_bytes().contains(&0) {
        return Err(PasswordPolicyError::InvalidCharacter);
    }
    if password.chars().any(|ch| ch.is_control()) {
        return Err(PasswordPolicyError::InvalidCharacter);
    }
    if password.chars().all(char::is_whitespace) {
        return Err(PasswordPolicyError::WhitespaceOnly);
    }
    let raw = password.as_bytes();
    let lower: alloc::vec::Vec<u8> = raw.iter().map(|b| b.to_ascii_lowercase()).collect();
    let user = username.as_bytes();
    if user.len() >= 3 && contains_ascii_case_insensitive(raw, user) {
        return Err(PasswordPolicyError::ContainsUsername);
    }
    if COMMON_WEAK_PASSWORDS
        .iter()
        .any(|weak| contains_ascii_case_insensitive(raw, weak))
    {
        return Err(PasswordPolicyError::CommonWeak);
    }
    if repeated_pattern(&lower) {
        return Err(PasswordPolicyError::RepeatedPattern);
    }
    if sequential_pattern(&lower) {
        return Err(PasswordPolicyError::SequentialPattern);
    }
    Ok(())
}

const COMMON_WEAK_PINS: &[&[u8]] = &[
    b"2580", b"0852", b"1122", b"1212", b"6969", b"1010", b"2020", b"2121",
];

/// Checks optional PIN policy: 4 to 8 ASCII digits, not repeated, sequential
/// or a common weak PIN.
pub fn validate_pin(pin: &str) -> Result<(), PasswordPolicyError> {
    let raw = pin.as_bytes();
    if !(4..=8).contains(&raw.len()) {
        return Err(PasswordPolicyError::InvalidPinLength);
    }
    if !raw.iter().all(u8::is_ascii_digit) {
        return Err(PasswordPolicyError::NonDigitPin);
    }
    if repeated_pattern(raw)
        || sequential_pattern(raw)
        || COMMON_WEAK_PINS.iter().any(|weak| raw == *weak)
    {
        return Err(PasswordPolicyError::WeakPin);
    }
    Ok(())
}
