//! Native NOVA local accounts and authentication core.
//!
//! This crate is `no_std` with `alloc` only where Argon2id requires it. It
//! contains no syscall, storage, UI or hardware access. It owns the portable
//! account, password/PIN policy, Argon2id PHC hashing, sign-in lockout,
//! session-lock, explicit elevation and local recovery-key policy.
//!
//! Plaintext passwords, PINs and recovery keys are never stored in account
//! records. Passwords and PINs are stored only as Argon2id PHC strings.
//! Recovery keys are shown once by the caller and stored only as an Argon2id
//! hash; using a recovery key consumes it.

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

pub mod authority;
pub mod password;
pub mod persistence;
pub mod recovery;
pub mod session;
mod store;

#[cfg(test)]
mod tests;

pub use password::{
    DEFAULT_PASSWORD_PARAMS, MAX_PASSWORD_BYTES, MAX_PHC_LEN, MIN_PASSWORD_CHARS, PasswordParams,
    PasswordPolicyError, PhcString, TEST_ONLY_LOW_COST_PARAMS, hash_secret, needs_rehash,
    validate_password, validate_pin, verify_secret,
};
pub use persistence::{
    AccountStorage, MAX_ACCOUNT_SNAPSHOT_BYTES, PersistenceError, StorageFailure,
    deserialize_account_store, load_account_store, save_account_store, serialize_account_store,
};
pub use recovery::{MAX_RECOVERY_KEY_LEN, RecoveryKey, RecoveryKeyError};
pub use session::SessionController;
pub use store::{
    AccountAuditAction, AccountAuditEvent, AccountError, AccountInfo, AccountStore, Elevation,
    ElevationScope, MAX_ACCOUNTS, MAX_AUDIT_EVENTS, MAX_ELEVATIONS, RemovalOutcome,
    SCOPE_ACCOUNT_ADMIN, SCOPE_SECURITY, SCOPE_SERVICES, SignInError, SignInPolicy, WipePlan,
};

/// Maximum length of a local username in bytes.
pub const MAX_USERNAME_LEN: usize = 32;

/// A non-zero local account identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct AccountId(u32);

impl AccountId {
    /// Creates a non-zero account identifier.
    pub const fn new(raw: u32) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }

    /// Returns the raw identifier.
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Local account role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    /// Device owner. The only role that can grant ownership or elevate.
    Owner,
    /// Administrator. Manages standard and guest accounts.
    Admin,
    /// Standard local user.
    Standard,
    /// Temporary guest with no persistent personal data.
    Guest,
}

impl Role {
    /// Returns true for owner and administrator roles.
    pub const fn is_admin(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Returns true for the owner role.
    pub const fn is_owner(self) -> bool {
        matches!(self, Self::Owner)
    }

    /// Returns true for the guest role.
    pub const fn is_guest(self) -> bool {
        matches!(self, Self::Guest)
    }

    /// Guests never have persistent personal data.
    pub const fn requires_guest_wipe(self) -> bool {
        matches!(self, Self::Guest)
    }
}

/// A validated, normalized local username.
///
/// Names are ASCII, 1 to 32 bytes, start and end with a letter or digit, may
/// contain single `.`, `_` or `-` separators, and contain at least one letter.
/// They are stored in lowercase so lookup is deterministic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Username {
    bytes: [u8; MAX_USERNAME_LEN],
    len: u8,
}

impl Username {
    /// Parses and normalizes a username.
    pub fn parse(input: &str) -> Result<Self, AccountError> {
        let raw = input.as_bytes();
        if raw.is_empty() || raw.len() > MAX_USERNAME_LEN {
            return Err(AccountError::InvalidUsername);
        }
        let mut bytes = [0u8; MAX_USERNAME_LEN];
        let mut has_letter = false;
        let mut previous_separator = false;
        for (index, byte) in raw.iter().copied().enumerate() {
            if !byte.is_ascii() {
                return Err(AccountError::InvalidUsername);
            }
            let lower = byte.to_ascii_lowercase();
            let alnum = lower.is_ascii_alphanumeric();
            let separator = matches!(lower, b'.' | b'_' | b'-');
            if !alnum && !separator {
                return Err(AccountError::InvalidUsername);
            }
            if (index == 0 || index + 1 == raw.len()) && !alnum {
                return Err(AccountError::InvalidUsername);
            }
            if separator && previous_separator {
                return Err(AccountError::InvalidUsername);
            }
            has_letter |= lower.is_ascii_alphabetic();
            bytes[index] = lower;
            previous_separator = separator;
        }
        if !has_letter {
            return Err(AccountError::InvalidUsername);
        }
        Ok(Self {
            bytes,
            len: raw.len() as u8,
        })
    }

    /// Returns the normalized username.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// Returns the byte length.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the username is empty. It never is after parsing.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// An authenticated local session identity.
///
/// The identity is a snapshot of the authenticated account and role. It never
/// carries a raw handle, password or elevation authority; elevation is checked
/// separately against `AccountStore` and expires.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionIdentity {
    /// Account identifier.
    pub account: AccountId,
    /// Role at sign-in.
    pub role: Role,
    /// Sign-in time in caller-supplied monotonic units.
    pub signed_in_at: u64,
    /// Last activity time in caller-supplied monotonic units.
    last_activity: u64,
    /// True when the screen/session is locked.
    locked: bool,
}

impl SessionIdentity {
    /// Creates an unlocked session identity.
    pub const fn new(account: AccountId, role: Role, now: u64) -> Self {
        Self {
            account,
            role,
            signed_in_at: now,
            last_activity: now,
            locked: false,
        }
    }

    /// Returns true for an administrator or owner snapshot.
    pub const fn is_admin(self) -> bool {
        self.role.is_admin()
    }

    /// Returns true for a guest snapshot.
    pub const fn is_guest(self) -> bool {
        self.role.is_guest()
    }

    /// Guests and standard users never get implicit access to another user's
    /// private home. Sharing must be granted explicitly by the storage policy.
    pub const fn can_access_other_user_home(self) -> bool {
        false
    }

    /// Returns true when the session is locked.
    pub const fn is_locked(self) -> bool {
        self.locked
    }

    /// Updates the last-activity time while unlocked.
    pub fn touch(&mut self, now: u64) {
        if !self.locked && now >= self.last_activity {
            self.last_activity = now;
        }
    }

    /// Manually locks the session.
    pub fn lock(&mut self) {
        self.locked = true;
    }

    /// Locks the session when the configured idle interval has elapsed.
    /// Returns the resulting locked state. Zero disables automatic idle lock.
    pub fn lock_if_idle(&mut self, now: u64, policy: &SignInPolicy) -> bool {
        if !self.locked && policy.idle_lock_seconds > 0 {
            let idle = now.saturating_sub(self.last_activity);
            if idle >= policy.idle_lock_seconds {
                self.locked = true;
            }
        }
        self.locked
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn username_rules_normalize_and_reject_unsafe_names() {
        let name = Username::parse("Alice.01").expect("valid");
        assert_eq!(name.as_str(), "alice.01");
        for bad in [
            "",
            "a",
            "1",
            "-alice",
            "alice-",
            "al..ice",
            "al ice",
            "al/ice",
            "al\\ice",
            "al@ice",
            "älice",
            "abcdefghijklmnopqrstuvwxyz1234567",
        ] {
            if bad == "a" {
                continue;
            }
            assert!(Username::parse(bad).is_err(), "accepted {bad:?}");
        }
        assert!(Username::parse("a").is_ok());
        assert!(Username::parse("12345").is_err());
        assert!(Username::parse("alice").is_ok());
    }

    #[test]
    fn session_idle_lock_and_guest_limits() {
        let policy = SignInPolicy::default();
        let mut session = SessionIdentity::new(AccountId::new(1).unwrap(), Role::Standard, 100);
        assert!(!session.lock_if_idle(150, &policy));
        assert!(!session.can_access_other_user_home());
        assert!(session.lock_if_idle(100 + policy.idle_lock_seconds, &policy));
        assert!(session.is_locked());
        session.touch(999);
        assert!(session.is_locked());
        let guest = SessionIdentity::new(AccountId::new(2).unwrap(), Role::Guest, 0);
        assert!(guest.is_guest());
        assert!(!guest.is_admin());
        assert!(!guest.can_access_other_user_home());
    }
}
