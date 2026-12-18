//! Bounded local account store, sign-in policy, elevation and audit trail.
//!
//! All records are fixed-capacity and `no_std`. No plaintext password, PIN or
//! recovery key is retained. The store calls the Argon2id policy in
//! [`crate::password`] and owns the authorization rules between local users.

use crate::password::{
    DEFAULT_PASSWORD_PARAMS, PasswordParams, PasswordPolicyError, PhcString, hash_secret,
    validate_password, validate_pin, verify_secret,
};
use crate::recovery::RecoveryKey;
use crate::{AccountId, Role, SessionIdentity, Username};

/// Maximum number of local accounts kept in one store.
pub const MAX_ACCOUNTS: usize = 16;
/// Maximum number of elevation grants kept in one store.
pub const MAX_ELEVATIONS: usize = 16;
/// Maximum number of retained local audit events.
pub const MAX_AUDIT_EVENTS: usize = 64;
/// Maximum accepted elevation duration in seconds.
pub const MAX_ELEVATION_SECONDS: u64 = 3_600;
/// Scope allowing account administration through an explicit elevation.
pub const SCOPE_ACCOUNT_ADMIN: &str = "account.admin";
/// Scope allowing security-setting changes through an explicit elevation.
pub const SCOPE_SECURITY: &str = "security";
/// Scope allowing service-management changes through an explicit elevation.
pub const SCOPE_SERVICES: &str = "services";
/// Longest elevation scope name.
const MAX_SCOPE_LEN: usize = 32;

/// Authorization and account-state errors. Errors never carry a secret.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountError {
    /// Username syntax or length is invalid.
    InvalidUsername,
    /// Another account already has the same normalized username.
    DuplicateUsername,
    /// Referenced account does not exist.
    AccountNotFound,
    /// Fixed account or elevation capacity is full.
    StoreFull,
    /// Caller lacks the required role or relationship.
    PermissionDenied,
    /// The last owner cannot be removed, disabled or demoted.
    LastOwner,
    /// A policy value is outside its permitted range.
    InvalidPolicy,
    /// Duration is zero or above the allowed maximum.
    InvalidDuration,
    /// Scope is empty, overlong or contains unsupported characters.
    InvalidScope,
    /// A caller may not modify its own account in this operation.
    SelfModificationNotAllowed,
    /// Elevation identifier was not found.
    ElevationNotFound,
    /// Elevation has elapsed.
    ElevationExpired,
    /// Recovery key does not match the stored verifier.
    InvalidRecoveryKey,
    /// Stored PHC string is malformed or uses unsupported parameters.
    MalformedHash,
    /// Caller-supplied salt length is unsupported.
    InvalidSalt,
    /// Argon2id parameters are outside the supported bounds.
    InvalidParams,
    /// The hashing implementation failed.
    HashFailure,
    /// Password or PIN policy rejected a secret.
    PasswordPolicy(PasswordPolicyError),
}

impl From<PasswordPolicyError> for AccountError {
    fn from(value: PasswordPolicyError) -> Self {
        Self::PasswordPolicy(value)
    }
}

/// Sign-in, lockout and session-lock policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignInPolicy {
    /// Require an authenticated sign-in when a session starts.
    pub sign_in_required: bool,
    /// Explicitly allow passwordless entry for a single enabled account.
    pub passwordless_single_account: bool,
    /// Idle seconds before a session locks. Zero disables idle lock.
    pub idle_lock_seconds: u64,
    /// Failed attempts allowed before a temporary lockout.
    pub max_failed_attempts: u32,
    /// Temporary lockout duration in seconds.
    pub lockout_seconds: u64,
    /// Additional delay per failed attempt, in milliseconds.
    pub progressive_delay_ms: u64,
    /// Upper bound for a progressive delay, in milliseconds.
    pub max_delay_ms: u64,
}

impl Default for SignInPolicy {
    fn default() -> Self {
        Self {
            sign_in_required: true,
            passwordless_single_account: false,
            idle_lock_seconds: 900,
            max_failed_attempts: 5,
            lockout_seconds: 300,
            progressive_delay_ms: 250,
            max_delay_ms: 30_000,
        }
    }
}

impl SignInPolicy {
    /// Checks the policy bounds.
    pub const fn is_valid(&self) -> bool {
        self.max_failed_attempts > 0
            && self.lockout_seconds > 0
            && self.progressive_delay_ms <= self.max_delay_ms
    }
}

/// Why a sign-in did not create a session. Credential failures stay generic;
/// the only detailed result is a temporary lockout with its remaining time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignInError {
    /// Unknown account, wrong secret, disabled account or malformed verifier.
    /// `delay_ms` is the progressive delay the caller should apply.
    InvalidCredentials {
        /// Delay in milliseconds before showing the generic failure.
        delay_ms: u64,
    },
    /// Temporary lockout is active.
    LockedOut {
        /// Whole seconds remaining before another attempt is accepted.
        retry_after_seconds: u64,
    },
    /// Policy does not permit passwordless entry.
    PasswordlessNotAllowed,
    /// Passwordless entry requires exactly one enabled non-guest account.
    PasswordlessUnavailable,
}

/// Local audit actions. Events carry identifiers and time only, never secrets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountAuditAction {
    /// Initial owner account created.
    OwnerCreated,
    /// Account created by an authorized actor.
    AccountCreated,
    /// Account removed.
    AccountRemoved,
    /// Account role changed.
    RoleChanged,
    /// Account enabled or disabled state changed.
    EnabledChanged,
    /// Password changed or reset.
    PasswordChanged,
    /// Password reset performed with the local recovery key.
    RecoveryReset,
    /// Local recovery key verifier set.
    RecoveryKeySet,
    /// PIN verifier set or cleared.
    PinChanged,
    /// Sign-in succeeded.
    SignInSucceeded,
    /// Sign-in failed.
    SignInFailed,
    /// Account reached temporary lockout.
    AccountLocked,
    /// Administrator cleared lockout.
    AccountUnlocked,
    /// Explicit elevation granted.
    ElevationGranted,
    /// Explicit elevation revoked.
    ElevationRevoked,
    /// Guest temporary-home wipe plan issued.
    GuestWipeIssued,
}

/// One bounded audit record without secret material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountAuditEvent {
    /// Monotonic event sequence starting at one.
    pub sequence: u32,
    /// Action that occurred.
    pub action: AccountAuditAction,
    /// Acting account, when the action was made by an account.
    pub actor: Option<AccountId>,
    /// Account acted on, when applicable.
    pub subject: Option<AccountId>,
    /// Caller-supplied timestamp in monotonic units.
    pub at: u64,
}

/// Validated elevation scope name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ElevationScope {
    bytes: [u8; MAX_SCOPE_LEN],
    len: u8,
}

impl ElevationScope {
    /// Parses a bounded scope name. Letters, digits, `.`, `_` and `-` are
    /// accepted.
    pub fn parse(input: &str) -> Result<Self, AccountError> {
        let raw = input.as_bytes();
        if raw.is_empty() || raw.len() > MAX_SCOPE_LEN {
            return Err(AccountError::InvalidScope);
        }
        if !raw
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(AccountError::InvalidScope);
        }
        let mut bytes = [0u8; MAX_SCOPE_LEN];
        bytes[..raw.len()].copy_from_slice(raw);
        Ok(Self {
            bytes,
            len: raw.len() as u8,
        })
    }

    /// Returns the scope name.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// Compares this scope with a string.
    pub fn matches(&self, candidate: &str) -> bool {
        self.as_str() == candidate
    }
}

/// One explicit, expiring elevation grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Elevation {
    /// Stable grant identifier, starting at one.
    pub id: u64,
    /// Account receiving the elevation.
    pub account: AccountId,
    /// Authorized action scope.
    pub scope: ElevationScope,
    /// Owner that granted the elevation.
    pub granted_by: AccountId,
    /// Grant time in caller units.
    pub granted_at: u64,
    /// Expiry time in caller units. The grant is invalid at this instant.
    pub expires_at: u64,
    /// Revocation flag.
    pub revoked: bool,
}

/// Public account snapshot without hashes or secret material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountInfo {
    /// Stable account identifier.
    pub id: AccountId,
    /// Normalized username.
    pub username: Username,
    /// Current role.
    pub role: Role,
    /// Enabled flag.
    pub enabled: bool,
    /// Whether an optional PIN verifier is present.
    pub has_pin: bool,
    /// Whether a local recovery-key verifier is present.
    pub has_recovery_key: bool,
    /// Consecutive failed attempts.
    pub failed_attempts: u32,
    /// Lockout end time, or zero.
    pub locked_until: u64,
    /// Creation time.
    pub created_at: u64,
    /// Last successful sign-in time.
    pub last_login: Option<u64>,
}

/// Plan for clearing a guest's temporary data on logout or removal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WipePlan {
    /// Guest account identifier.
    pub account: AccountId,
    /// Guest username.
    pub username: Username,
    /// Remove the guest home directory contents.
    pub wipe_home: bool,
    /// Remove the guest's RAM-backed temporary data.
    pub wipe_temp: bool,
    /// Keep explicitly shared files outside the guest home.
    pub preserve_shared: bool,
}

/// Result of removing an account.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemovalOutcome {
    /// Removed account identifier.
    pub account: AccountId,
    /// Wipe plan. Non-guest accounts have all wipe flags false.
    pub wipe: WipePlan,
}

#[derive(Clone, Copy)]
pub(crate) struct AccountRecord {
    pub(crate) id: AccountId,
    pub(crate) username: Username,
    pub(crate) role: Role,
    pub(crate) enabled: bool,
    pub(crate) password_hash: PhcString,
    pub(crate) pin_hash: Option<PhcString>,
    pub(crate) recovery_hash: Option<PhcString>,
    pub(crate) failed_attempts: u32,
    pub(crate) locked_until: u64,
    pub(crate) created_at: u64,
    pub(crate) last_login: Option<u64>,
}

impl AccountRecord {
    fn info(&self) -> AccountInfo {
        AccountInfo {
            id: self.id,
            username: self.username,
            role: self.role,
            enabled: self.enabled,
            has_pin: self.pin_hash.is_some(),
            has_recovery_key: self.recovery_hash.is_some(),
            failed_attempts: self.failed_attempts,
            locked_until: self.locked_until,
            created_at: self.created_at,
            last_login: self.last_login,
        }
    }
}

/// Bounded local account store.
pub struct AccountStore {
    pub(crate) accounts: [Option<AccountRecord>; MAX_ACCOUNTS],
    pub(crate) next_id: u32,
    pub(crate) elevations: [Option<Elevation>; MAX_ELEVATIONS],
    pub(crate) next_elevation_id: u64,
    pub(crate) audit: [AccountAuditEvent; MAX_AUDIT_EVENTS],
    pub(crate) audit_len: usize,
    pub(crate) next_audit_sequence: u32,
    pub(crate) params: PasswordParams,
    pub(crate) policy: SignInPolicy,
}

impl Default for AccountStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AccountStore {
    /// Creates an empty store with secure default Argon2id parameters and the
    /// default sign-in policy.
    pub fn new() -> Self {
        Self::with_internal(DEFAULT_PASSWORD_PARAMS, SignInPolicy::default())
    }

    /// Creates an empty store with explicit Argon2id parameters. Parameters
    /// must be inside the documented safety bounds.
    pub fn with_params(params: PasswordParams) -> Result<Self, AccountError> {
        if !params.is_supported() {
            return Err(AccountError::InvalidParams);
        }
        Ok(Self::with_internal(params, SignInPolicy::default()))
    }

    /// Creates an empty store with explicit hashing parameters and policy.
    pub fn with_params_and_policy(
        params: PasswordParams,
        policy: SignInPolicy,
    ) -> Result<Self, AccountError> {
        if !params.is_supported() || !policy.is_valid() {
            return Err(AccountError::InvalidPolicy);
        }
        Ok(Self::with_internal(params, policy))
    }

    fn with_internal(params: PasswordParams, policy: SignInPolicy) -> Self {
        Self {
            accounts: [None; MAX_ACCOUNTS],
            next_id: 1,
            elevations: [None; MAX_ELEVATIONS],
            next_elevation_id: 1,
            audit: [AccountAuditEvent {
                sequence: 0,
                action: AccountAuditAction::OwnerCreated,
                actor: None,
                subject: None,
                at: 0,
            }; MAX_AUDIT_EVENTS],
            audit_len: 0,
            next_audit_sequence: 1,
            params,
            policy,
        }
    }

    /// Returns the current sign-in policy.
    pub fn policy(&self) -> SignInPolicy {
        self.policy
    }

    /// Returns the hash parameters used for new secrets.
    pub fn params(&self) -> PasswordParams {
        self.params
    }

    /// Returns the number of stored accounts, including disabled accounts.
    pub fn account_count(&self) -> usize {
        self.accounts.iter().filter(|entry| entry.is_some()).count()
    }

    /// Returns one account snapshot by storage index.
    pub fn account_at(&self, index: usize) -> Option<AccountInfo> {
        self.accounts
            .get(index)
            .and_then(|entry| entry.as_ref())
            .map(AccountRecord::info)
    }

    /// Looks up an account snapshot by identifier.
    pub fn account_info(&self, account: AccountId) -> Option<AccountInfo> {
        self.find_index(account)
            .and_then(|index| self.accounts[index].as_ref())
            .map(AccountRecord::info)
    }

    /// Looks up an account snapshot by username. Parsing errors return `None`.
    pub fn account_by_username(&self, username: &str) -> Option<AccountInfo> {
        Username::parse(username)
            .ok()
            .and_then(|name| self.find_username(name))
            .and_then(|index| self.accounts[index].as_ref())
            .map(AccountRecord::info)
    }

    /// Returns true when the account is currently in a temporary lockout.
    pub fn is_locked(&self, account: AccountId, now: u64) -> bool {
        self.find_index(account)
            .and_then(|index| self.accounts[index].as_ref())
            .map(|record| record.locked_until > now)
            .unwrap_or(false)
    }

    /// Returns retained audit events oldest first.
    pub fn audit_events(&self) -> &[AccountAuditEvent] {
        &self.audit[..self.audit_len]
    }

    /// Creates the first owner account. This succeeds only when the store is
    /// completely empty. `password_salt` must be fresh random bytes from the
    /// caller's entropy source.
    pub fn bootstrap_owner(
        &mut self,
        username: &str,
        password: &str,
        password_salt: &[u8],
        now: u64,
    ) -> Result<AccountId, AccountError> {
        if self.account_count() != 0 {
            return Err(AccountError::PermissionDenied);
        }
        let name = Username::parse(username)?;
        validate_password(password, name.as_str())?;
        let hash = hash_secret(password, password_salt, &self.params)?;
        let id = self.allocate_id()?;
        self.insert_record(AccountRecord {
            id,
            username: name,
            role: Role::Owner,
            enabled: true,
            password_hash: hash,
            pin_hash: None,
            recovery_hash: None,
            failed_attempts: 0,
            locked_until: 0,
            created_at: now,
            last_login: None,
        })?;
        self.push_audit(AccountAuditAction::OwnerCreated, None, Some(id), now);
        Ok(id)
    }

    /// Creates an account under an existing enabled administrator. Only an
    /// owner can create owners or administrators; an administrator can create
    /// standard and guest accounts.
    pub fn create_account(
        &mut self,
        actor: AccountId,
        username: &str,
        password: &str,
        role: Role,
        password_salt: &[u8],
        now: u64,
    ) -> Result<AccountId, AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let permitted = match actor_record.role {
            Role::Owner => true,
            Role::Admin => matches!(role, Role::Standard | Role::Guest),
            Role::Standard | Role::Guest => false,
        };
        if !permitted {
            return Err(AccountError::PermissionDenied);
        }
        let name = Username::parse(username)?;
        if self.find_username(name).is_some() {
            return Err(AccountError::DuplicateUsername);
        }
        validate_password(password, name.as_str())?;
        let hash = hash_secret(password, password_salt, &self.params)?;
        let id = self.allocate_id()?;
        self.insert_record(AccountRecord {
            id,
            username: name,
            role,
            enabled: true,
            password_hash: hash,
            pin_hash: None,
            recovery_hash: None,
            failed_attempts: 0,
            locked_until: 0,
            created_at: now,
            last_login: None,
        })?;
        self.push_audit(
            AccountAuditAction::AccountCreated,
            Some(actor),
            Some(id),
            now,
        );
        Ok(id)
    }

    /// Removes an account. The last owner cannot be removed. Removing a guest
    /// returns a wipe plan for its temporary home and temp data.
    pub fn remove_account(
        &mut self,
        actor: AccountId,
        target: AccountId,
        now: u64,
    ) -> Result<RemovalOutcome, AccountError> {
        if actor == target {
            return Err(AccountError::SelfModificationNotAllowed);
        }
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        self.require_can_manage(actor_record.role, target_record.role)?;
        if target_record.role == Role::Owner && self.owner_count() <= 1 {
            return Err(AccountError::LastOwner);
        }
        let wipe = self.wipe_plan_for(target_record);
        self.accounts[target_index] = None;
        for elevation in self.elevations.iter_mut().flatten() {
            if elevation.account == target || elevation.granted_by == target {
                elevation.revoked = true;
            }
        }
        self.push_audit(
            AccountAuditAction::AccountRemoved,
            Some(actor),
            Some(target),
            now,
        );
        if target_record.role == Role::Guest {
            self.push_audit(
                AccountAuditAction::GuestWipeIssued,
                Some(actor),
                Some(target),
                now,
            );
        }
        Ok(RemovalOutcome {
            account: target,
            wipe,
        })
    }

    /// Changes an account role. The last owner cannot be demoted. Only the
    /// owner can grant admin or owner roles or alter an admin account.
    pub fn change_role(
        &mut self,
        actor: AccountId,
        target: AccountId,
        new_role: Role,
        now: u64,
    ) -> Result<(), AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        self.require_can_manage(actor_record.role, target_record.role)?;
        if new_role.is_admin() && actor_record.role != Role::Owner {
            return Err(AccountError::PermissionDenied);
        }
        if target_record.role == Role::Owner && new_role != Role::Owner && self.owner_count() <= 1 {
            return Err(AccountError::LastOwner);
        }
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.role = new_role;
        }
        self.push_audit(
            AccountAuditAction::RoleChanged,
            Some(actor),
            Some(target),
            now,
        );
        Ok(())
    }

    /// Enables or disables an account. The last owner cannot be disabled.
    pub fn set_enabled(
        &mut self,
        actor: AccountId,
        target: AccountId,
        enabled: bool,
        now: u64,
    ) -> Result<(), AccountError> {
        if actor == target && !enabled {
            return Err(AccountError::SelfModificationNotAllowed);
        }
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        self.require_can_manage(actor_record.role, target_record.role)?;
        if !enabled && target_record.role == Role::Owner && self.owner_count() <= 1 {
            return Err(AccountError::LastOwner);
        }
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.enabled = enabled;
        }
        self.push_audit(
            AccountAuditAction::EnabledChanged,
            Some(actor),
            Some(target),
            now,
        );
        Ok(())
    }

    /// Changes the password of self or another account. The account owner can
    /// change any password; an administrator can change a standard or guest
    /// password; a standard or guest user can change only its own password.
    pub fn change_password(
        &mut self,
        actor: AccountId,
        target: AccountId,
        new_password: &str,
        new_salt: &[u8],
        now: u64,
    ) -> Result<(), AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        let permitted = actor == target
            || actor_record.role == Role::Owner
            || (actor_record.role == Role::Admin
                && matches!(target_record.role, Role::Standard | Role::Guest));
        if !permitted {
            return Err(AccountError::PermissionDenied);
        }
        validate_password(new_password, target_record.username.as_str())?;
        let hash = hash_secret(new_password, new_salt, &self.params)?;
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.password_hash = hash;
            record.failed_attempts = 0;
            record.locked_until = 0;
        }
        self.push_audit(
            AccountAuditAction::PasswordChanged,
            Some(actor),
            Some(target),
            now,
        );
        Ok(())
    }

    /// Sets or clears the optional PIN verifier for self or an account managed
    /// by the actor. `None` clears the PIN.
    pub fn set_pin(
        &mut self,
        actor: AccountId,
        target: AccountId,
        pin: Option<&str>,
        salt: &[u8],
        now: u64,
    ) -> Result<(), AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        let permitted = actor == target
            || actor_record.role == Role::Owner
            || (actor_record.role == Role::Admin
                && matches!(target_record.role, Role::Standard | Role::Guest));
        if !permitted {
            return Err(AccountError::PermissionDenied);
        }
        let hash = match pin {
            Some(value) => {
                validate_pin(value)?;
                Some(hash_secret(value, salt, &self.params)?)
            }
            None => None,
        };
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.pin_hash = hash;
            record.failed_attempts = 0;
            record.locked_until = 0;
        }
        self.push_audit(
            AccountAuditAction::PinChanged,
            Some(actor),
            Some(target),
            now,
        );
        Ok(())
    }

    /// Sets the local recovery-key verifier for self or as the owner for
    /// another account. Only the Argon2id hash is retained.
    pub fn set_recovery_key(
        &mut self,
        actor: AccountId,
        target: AccountId,
        key: &RecoveryKey,
        salt: &[u8],
        now: u64,
    ) -> Result<(), AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        if actor != target && actor_record.role != Role::Owner {
            return Err(AccountError::PermissionDenied);
        }
        let hash = hash_secret(key.as_str(), salt, &self.params)?;
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.recovery_hash = Some(hash);
        }
        self.push_audit(
            AccountAuditAction::RecoveryKeySet,
            Some(actor),
            Some(target),
            now,
        );
        Ok(())
    }

    /// Resets a password with the local recovery key. The stored recovery
    /// verifier is consumed after a successful reset. No cloud path exists.
    pub fn reset_password_with_recovery_key(
        &mut self,
        target: AccountId,
        key: &RecoveryKey,
        new_password: &str,
        new_salt: &[u8],
        now: u64,
    ) -> Result<(), AccountError> {
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        let verifier = target_record
            .recovery_hash
            .as_ref()
            .ok_or(AccountError::InvalidRecoveryKey)?;
        let matches = verify_secret(key.as_str(), verifier)?;
        if !matches {
            return Err(AccountError::InvalidRecoveryKey);
        }
        validate_password(new_password, target_record.username.as_str())?;
        let hash = hash_secret(new_password, new_salt, &self.params)?;
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.password_hash = hash;
            record.recovery_hash = None;
            record.failed_attempts = 0;
            record.locked_until = 0;
        }
        self.push_audit(AccountAuditAction::RecoveryReset, None, Some(target), now);
        Ok(())
    }

    /// Signs in with username and password. Failures stay generic unless a
    /// temporary lockout is active. The caller applies the returned delay.
    pub fn sign_in(
        &mut self,
        username: &str,
        password: &str,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        let Some(index) = Username::parse(username)
            .ok()
            .and_then(|name| self.find_username(name))
        else {
            self.push_audit(AccountAuditAction::SignInFailed, None, None, now);
            return Err(SignInError::InvalidCredentials {
                delay_ms: self.policy.progressive_delay_ms,
            });
        };
        let record = match self.accounts[index] {
            Some(record) => record,
            None => {
                return Err(SignInError::InvalidCredentials {
                    delay_ms: self.policy.progressive_delay_ms,
                });
            }
        };
        if let Some(error) = self.lockout_state(index, now) {
            self.push_audit(AccountAuditAction::SignInFailed, None, Some(record.id), now);
            return Err(error);
        }
        if !record.enabled {
            self.push_audit(AccountAuditAction::SignInFailed, None, Some(record.id), now);
            return Err(SignInError::InvalidCredentials {
                delay_ms: self
                    .policy
                    .progressive_delay_ms
                    .min(self.policy.max_delay_ms),
            });
        }
        let verified = match verify_secret(password, &record.password_hash) {
            Ok(true) => true,
            Ok(false) | Err(_) => false,
        };
        if !verified {
            return Err(self.fail_attempt(index, now));
        }
        self.finish_sign_in(index, now)
    }

    /// Signs in with a PIN when the account has one. The same lockout policy
    /// applies. Missing PINs fail generically.
    pub fn sign_in_pin(
        &mut self,
        account: AccountId,
        pin: &str,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        let Some(index) = self.find_index(account) else {
            return Err(SignInError::InvalidCredentials {
                delay_ms: self.policy.progressive_delay_ms,
            });
        };
        let record = match self.accounts[index] {
            Some(record) => record,
            None => {
                return Err(SignInError::InvalidCredentials {
                    delay_ms: self.policy.progressive_delay_ms,
                });
            }
        };
        if let Some(error) = self.lockout_state(index, now) {
            return Err(error);
        }
        if !record.enabled {
            return Err(SignInError::InvalidCredentials {
                delay_ms: self
                    .policy
                    .progressive_delay_ms
                    .min(self.policy.max_delay_ms),
            });
        }
        let Some(verifier) = record.pin_hash.as_ref() else {
            return Err(SignInError::InvalidCredentials {
                delay_ms: self
                    .policy
                    .progressive_delay_ms
                    .min(self.policy.max_delay_ms),
            });
        };
        let verified = matches!(verify_secret(pin, verifier), Ok(true));
        if !verified {
            return Err(self.fail_attempt(index, now));
        }
        self.finish_sign_in(index, now)
    }

    /// Passwordless entry for exactly one enabled non-guest account. It is
    /// denied unless the caller explicitly enables the policy opt-in.
    pub fn sign_in_passwordless(
        &mut self,
        policy: &SignInPolicy,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        if !policy.passwordless_single_account {
            return Err(SignInError::PasswordlessNotAllowed);
        }
        let mut selected: Option<(usize, AccountRecord)> = None;
        let mut enabled_count = 0usize;
        for (index, entry) in self.accounts.iter().enumerate() {
            if let Some(record) = entry
                && record.enabled
                && !record.role.is_guest()
            {
                enabled_count += 1;
                selected = Some((index, *record));
            }
        }
        if enabled_count != 1 {
            return Err(SignInError::PasswordlessUnavailable);
        }
        let (index, _) = selected.ok_or(SignInError::PasswordlessUnavailable)?;
        self.finish_sign_in(index, now)
    }

    /// Clears an account's temporary lockout and failed-attempt counter.
    pub fn unlock_account(
        &mut self,
        actor: AccountId,
        target: AccountId,
        now: u64,
    ) -> Result<(), AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let target_index = self
            .find_index(target)
            .ok_or(AccountError::AccountNotFound)?;
        let target_record = self.accounts[target_index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        self.require_can_manage(actor_record.role, target_record.role)?;
        if let Some(record) = self.accounts[target_index].as_mut() {
            record.failed_attempts = 0;
            record.locked_until = 0;
        }
        self.push_audit(
            AccountAuditAction::AccountUnlocked,
            Some(actor),
            Some(target),
            now,
        );
        Ok(())
    }

    /// Returns a wipe plan for a guest logout. Non-guest accounts are denied.
    pub fn guest_logout_wipe(
        &mut self,
        session: SessionIdentity,
        now: u64,
    ) -> Result<WipePlan, AccountError> {
        if !session.is_guest() {
            return Err(AccountError::PermissionDenied);
        }
        let index = self
            .find_index(session.account)
            .ok_or(AccountError::AccountNotFound)?;
        let record = self.accounts[index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        let wipe = self.wipe_plan_for(record);
        self.push_audit(
            AccountAuditAction::GuestWipeIssued,
            Some(session.account),
            Some(session.account),
            now,
        );
        Ok(wipe)
    }

    /// Grants an explicit, expiring elevation to an existing account. Only the
    /// owner can grant elevation.
    pub fn grant_elevation(
        &mut self,
        actor: AccountId,
        target: AccountId,
        scope: &str,
        duration_seconds: u64,
        now: u64,
    ) -> Result<u64, AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        if actor_record.role != Role::Owner {
            return Err(AccountError::PermissionDenied);
        }
        if self.find_index(target).is_none() {
            return Err(AccountError::AccountNotFound);
        }
        if duration_seconds == 0 || duration_seconds > MAX_ELEVATION_SECONDS {
            return Err(AccountError::InvalidDuration);
        }
        let scope = ElevationScope::parse(scope)?;
        let slot = self
            .elevations
            .iter()
            .position(|entry| {
                entry.is_none()
                    || entry.is_some_and(|value| value.revoked || value.expires_at <= now)
            })
            .ok_or(AccountError::StoreFull)?;
        let id = self.next_elevation_id;
        if id == 0 {
            return Err(AccountError::StoreFull);
        }
        self.next_elevation_id = id.checked_add(1).ok_or(AccountError::StoreFull)?;
        let expires_at = now
            .checked_add(duration_seconds)
            .ok_or(AccountError::InvalidDuration)?;
        self.elevations[slot] = Some(Elevation {
            id,
            account: target,
            scope,
            granted_by: actor,
            granted_at: now,
            expires_at,
            revoked: false,
        });
        self.push_audit(
            AccountAuditAction::ElevationGranted,
            Some(actor),
            Some(target),
            now,
        );
        Ok(id)
    }

    /// Returns an elevation grant by identifier.
    pub fn elevation(&self, id: u64) -> Option<Elevation> {
        self.elevations
            .iter()
            .flatten()
            .copied()
            .find(|elevation| elevation.id == id)
    }

    /// Checks that an elevation grant is live for an account and scope.
    pub fn check_elevation(
        &self,
        id: u64,
        account: AccountId,
        scope: &str,
        now: u64,
    ) -> Result<(), AccountError> {
        let elevation = self.elevation(id).ok_or(AccountError::ElevationNotFound)?;
        if elevation.account != account || !elevation.scope.matches(scope) {
            return Err(AccountError::PermissionDenied);
        }
        if elevation.revoked || now >= elevation.expires_at {
            return Err(AccountError::ElevationExpired);
        }
        Ok(())
    }

    /// Returns true when the account has any live elevation for `scope`.
    pub fn has_elevation(&self, account: AccountId, scope: &str, now: u64) -> bool {
        self.elevations.iter().flatten().any(|elevation| {
            elevation.account == account
                && elevation.scope.matches(scope)
                && !elevation.revoked
                && now < elevation.expires_at
        })
    }

    /// Revokes an elevation grant. The granting owner or the target account
    /// may revoke it.
    pub fn revoke_elevation(
        &mut self,
        actor: AccountId,
        elevation_id: u64,
        now: u64,
    ) -> Result<(), AccountError> {
        let actor_record = self.require_enabled_actor(actor)?;
        let slot = self
            .elevations
            .iter()
            .position(|entry| entry.is_some_and(|value| value.id == elevation_id))
            .ok_or(AccountError::ElevationNotFound)?;
        let elevation = self.elevations[slot].ok_or(AccountError::ElevationNotFound)?;
        if actor_record.role != Role::Owner && actor != elevation.account {
            return Err(AccountError::PermissionDenied);
        }
        if let Some(value) = self.elevations[slot].as_mut() {
            value.revoked = true;
        }
        self.push_audit(
            AccountAuditAction::ElevationRevoked,
            Some(actor),
            Some(elevation.account),
            now,
        );
        Ok(())
    }

    fn find_index(&self, id: AccountId) -> Option<usize> {
        self.accounts
            .iter()
            .position(|entry| entry.is_some_and(|record| record.id == id))
    }

    fn find_username(&self, username: Username) -> Option<usize> {
        self.accounts
            .iter()
            .position(|entry| entry.is_some_and(|record| record.username == username))
    }

    fn require_enabled_actor(&self, actor: AccountId) -> Result<AccountRecord, AccountError> {
        let index = self
            .find_index(actor)
            .ok_or(AccountError::AccountNotFound)?;
        let record = self.accounts[index]
            .as_ref()
            .copied()
            .ok_or(AccountError::AccountNotFound)?;
        if !record.enabled {
            return Err(AccountError::PermissionDenied);
        }
        Ok(record)
    }

    fn require_can_manage(&self, actor_role: Role, target_role: Role) -> Result<(), AccountError> {
        let permitted = match actor_role {
            Role::Owner => true,
            Role::Admin => matches!(target_role, Role::Standard | Role::Guest),
            Role::Standard | Role::Guest => false,
        };
        if permitted {
            Ok(())
        } else {
            Err(AccountError::PermissionDenied)
        }
    }

    fn owner_count(&self) -> usize {
        self.accounts
            .iter()
            .flatten()
            .filter(|record| record.role == Role::Owner)
            .count()
    }

    fn allocate_id(&mut self) -> Result<AccountId, AccountError> {
        let raw = self.next_id;
        if raw == 0 {
            return Err(AccountError::StoreFull);
        }
        let id = AccountId::new(raw).ok_or(AccountError::StoreFull)?;
        self.next_id = raw.checked_add(1).ok_or(AccountError::StoreFull)?;
        Ok(id)
    }

    fn insert_record(&mut self, record: AccountRecord) -> Result<(), AccountError> {
        let slot = self
            .accounts
            .iter()
            .position(|entry| entry.is_none())
            .ok_or(AccountError::StoreFull)?;
        self.accounts[slot] = Some(record);
        Ok(())
    }

    fn wipe_plan_for(&self, record: AccountRecord) -> WipePlan {
        let guest = record.role.is_guest();
        WipePlan {
            account: record.id,
            username: record.username,
            wipe_home: guest,
            wipe_temp: guest,
            preserve_shared: true,
        }
    }

    fn lockout_state(&self, index: usize, now: u64) -> Option<SignInError> {
        let record = self.accounts[index]?;
        if record.locked_until > now {
            Some(SignInError::LockedOut {
                retry_after_seconds: record.locked_until - now,
            })
        } else {
            None
        }
    }

    fn fail_attempt(&mut self, index: usize, now: u64) -> SignInError {
        let Some(record) = self.accounts[index].as_mut() else {
            return SignInError::InvalidCredentials { delay_ms: 0 };
        };
        if record.locked_until != 0 && record.locked_until <= now {
            record.locked_until = 0;
            record.failed_attempts = 0;
        }
        record.failed_attempts = record.failed_attempts.saturating_add(1);
        let account_id = record.id;
        let attempts = record.failed_attempts;
        let threshold = self.policy.max_failed_attempts;
        if attempts >= threshold {
            let locked_until = now.saturating_add(self.policy.lockout_seconds);
            if let Some(record) = self.accounts[index].as_mut() {
                record.locked_until = locked_until;
            }
            self.push_audit(
                AccountAuditAction::AccountLocked,
                None,
                Some(account_id),
                now,
            );
            return SignInError::LockedOut {
                retry_after_seconds: self.policy.lockout_seconds,
            };
        }
        let delay_ms = self
            .policy
            .progressive_delay_ms
            .saturating_mul(u64::from(attempts.saturating_sub(1)))
            .min(self.policy.max_delay_ms);
        self.push_audit(
            AccountAuditAction::SignInFailed,
            None,
            Some(account_id),
            now,
        );
        SignInError::InvalidCredentials { delay_ms }
    }

    fn finish_sign_in(&mut self, index: usize, now: u64) -> Result<SessionIdentity, SignInError> {
        let Some(record) = self.accounts[index].as_mut() else {
            return Err(SignInError::InvalidCredentials { delay_ms: 0 });
        };
        record.failed_attempts = 0;
        record.locked_until = 0;
        record.last_login = Some(now);
        let id = record.id;
        let role = record.role;
        self.push_audit(AccountAuditAction::SignInSucceeded, Some(id), Some(id), now);
        Ok(SessionIdentity::new(id, role, now))
    }

    fn push_audit(
        &mut self,
        action: AccountAuditAction,
        actor: Option<AccountId>,
        subject: Option<AccountId>,
        at: u64,
    ) {
        let event = AccountAuditEvent {
            sequence: self.next_audit_sequence,
            action,
            actor,
            subject,
            at,
        };
        self.next_audit_sequence = self.next_audit_sequence.wrapping_add(1).max(1);
        if self.audit_len == MAX_AUDIT_EVENTS {
            for index in 1..MAX_AUDIT_EVENTS {
                self.audit[index - 1] = self.audit[index];
            }
            self.audit[MAX_AUDIT_EVENTS - 1] = event;
        } else {
            self.audit[self.audit_len] = event;
            self.audit_len += 1;
        }
    }
}
