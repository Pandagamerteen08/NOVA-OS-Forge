//! Store-backed authentication session controller for a future ring-3
//! accounts/session service. All credential checks go through `AccountStore`;
//! this module only tracks the signed-in identity, idle lock, unlock and guest
//! logout wipe request.

use crate::store::{AccountError, AccountStore, SignInError, WipePlan};
use crate::{AccountId, SessionIdentity};

/// Holds at most one authenticated local session.
#[derive(Clone, Copy, Debug, Default)]
pub struct SessionController {
    current: Option<SessionIdentity>,
}

impl SessionController {
    /// Creates a signed-out controller.
    pub const fn new() -> Self {
        Self { current: None }
    }

    /// Returns the current session identity, if signed in.
    pub const fn current(&self) -> Option<SessionIdentity> {
        self.current
    }

    /// Returns true when a session is signed in (locked or unlocked).
    pub const fn is_signed_in(&self) -> bool {
        self.current.is_some()
    }

    /// Clears the current session after sign-out or a failed sign-in bind.
    pub fn clear(&mut self) {
        self.current = None;
    }

    /// Restores a previously captured session snapshot after a failed bind.
    ///
    /// The service calls this when credential verification succeeded but the
    /// kernel rejected the principal bind, so no session changes remain.
    pub fn restore(&mut self, previous: Option<SessionIdentity>) {
        self.current = previous;
    }

    /// Signs in with a username and password. On success the controller holds
    /// the new unlocked identity. Any existing session is replaced only after
    /// the new credentials verify.
    pub fn sign_in(
        &mut self,
        store: &mut AccountStore,
        username: &str,
        password: &str,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        let identity = store.sign_in(username, password, now)?;
        self.current = Some(identity);
        Ok(identity)
    }

    /// Signs in with an account PIN.
    pub fn sign_in_pin(
        &mut self,
        store: &mut AccountStore,
        account: AccountId,
        pin: &str,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        let identity = store.sign_in_pin(account, pin, now)?;
        self.current = Some(identity);
        Ok(identity)
    }

    /// Signs in using the explicit passwordless opt-in policy.
    pub fn sign_in_passwordless(
        &mut self,
        store: &mut AccountStore,
        policy: &crate::SignInPolicy,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        let identity = store.sign_in_passwordless(policy, now)?;
        self.current = Some(identity);
        Ok(identity)
    }

    /// Records user activity and applies idle locking with the supplied
    /// policy. Returns the resulting locked state, or `None` when no session
    /// is signed in.
    pub fn activity(&mut self, now: u64, policy: &crate::SignInPolicy) -> Option<bool> {
        let session = self.current.as_mut()?;
        if session.lock_if_idle(now, policy) {
            return Some(true);
        }
        session.touch(now);
        Some(session.is_locked())
    }

    /// Applies idle locking at `now` using an explicit policy. Returns the
    /// resulting locked state, or `None` when no session exists.
    pub fn lock_if_idle(&mut self, now: u64, policy: &crate::SignInPolicy) -> Option<bool> {
        let session = self.current.as_mut()?;
        Some(session.lock_if_idle(now, policy))
    }

    /// Manually locks the current session. Returns true if a session existed.
    pub fn lock(&mut self) -> bool {
        match self.current.as_mut() {
            Some(session) => {
                session.lock();
                true
            }
            None => false,
        }
    }

    /// Unlocks a locked session by re-verifying the signed-in account's
    /// credentials. A different username fails without changing session state.
    /// The original sign-in timestamp is preserved on success.
    pub fn unlock_with_password(
        &mut self,
        store: &mut AccountStore,
        username: &str,
        password: &str,
        now: u64,
    ) -> Result<SessionIdentity, SignInError> {
        let Some(current) = self.current else {
            return Err(SignInError::InvalidCredentials { delay_ms: 0 });
        };
        let Some(info) = store.account_by_username(username) else {
            return Err(SignInError::InvalidCredentials { delay_ms: 0 });
        };
        if info.id != current.account {
            return Err(SignInError::InvalidCredentials { delay_ms: 0 });
        }
        let fresh = store.sign_in(username, password, now)?;
        let mut unlocked = SessionIdentity::new(fresh.account, fresh.role, current.signed_in_at);
        unlocked.touch(now);
        self.current = Some(unlocked);
        Ok(unlocked)
    }

    /// Signs out. A guest logout returns a temporary-home wipe plan that the
    /// storage service must apply; non-guest accounts return `None`.
    pub fn sign_out(
        &mut self,
        store: &mut AccountStore,
        now: u64,
    ) -> Result<Option<WipePlan>, AccountError> {
        let Some(session) = self.current.take() else {
            return Ok(None);
        };
        if session.is_guest() {
            store.guest_logout_wipe(session, now).map(Some)
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::password::TEST_ONLY_LOW_COST_PARAMS;
    use crate::{Role, SignInPolicy};

    const SALT: [u8; 16] = [0x31; 16];
    const PASSWORD: &str = "quiet harbor breeze 47";

    fn store_with_users() -> (AccountStore, AccountId, AccountId) {
        let mut store = AccountStore::with_params(TEST_ONLY_LOW_COST_PARAMS).unwrap();
        let owner = store.bootstrap_owner("alice", PASSWORD, &SALT, 10).unwrap();
        let bob = store
            .create_account(
                owner,
                "bob",
                "silver mountain lake 83",
                Role::Standard,
                &SALT,
                20,
            )
            .unwrap();
        (store, owner, bob)
    }

    #[test]
    fn session_sign_in_lock_idle_unlock_and_sign_out() {
        let (mut store, _owner, bob) = store_with_users();
        let mut controller = SessionController::new();
        assert!(!controller.is_signed_in());
        assert!(matches!(
            controller.sign_in(&mut store, "bob", "wrong password value 99", 100),
            Err(SignInError::InvalidCredentials { .. })
        ));
        assert!(!controller.is_signed_in());
        let identity = controller
            .sign_in(&mut store, "bob", "silver mountain lake 83", 100)
            .unwrap();
        assert_eq!(identity.account, bob);
        assert!(controller.is_signed_in());
        let policy = SignInPolicy::default();
        assert_eq!(
            controller.lock_if_idle(100 + policy.idle_lock_seconds - 1, &policy),
            Some(false)
        );
        assert_eq!(
            controller.lock_if_idle(100 + policy.idle_lock_seconds, &policy),
            Some(true)
        );
        // Wrong account cannot unlock.
        assert!(matches!(
            controller.unlock_with_password(&mut store, "alice", PASSWORD, 1200),
            Err(SignInError::InvalidCredentials { .. })
        ));
        assert!(controller.current().unwrap().is_locked());
        // Correct account unlocks and preserves signed_in_at.
        let unlocked = controller
            .unlock_with_password(&mut store, "bob", "silver mountain lake 83", 1300)
            .unwrap();
        assert!(!unlocked.is_locked());
        assert_eq!(unlocked.signed_in_at, 100);
        assert_eq!(controller.sign_out(&mut store, 1400), Ok(None));
        assert!(!controller.is_signed_in());
    }

    #[test]
    fn clear_and_restore_roll_back_a_session_snapshot() {
        let (mut store, _owner, bob) = store_with_users();
        let mut controller = SessionController::new();
        let identity = controller
            .sign_in(&mut store, "bob", "silver mountain lake 83", 100)
            .unwrap();
        assert_eq!(identity.account, bob);
        let snapshot = controller.current();
        controller.clear();
        assert!(!controller.is_signed_in());
        controller.restore(snapshot);
        assert!(controller.is_signed_in());
        assert_eq!(controller.current().expect("restored").account, bob);
    }

    #[test]
    fn guest_logout_returns_wipe_plan() {
        let (mut store, owner, _bob) = store_with_users();
        let guest = store
            .create_account(owner, "guest", PASSWORD, Role::Guest, &SALT, 30)
            .unwrap();
        let mut controller = SessionController::new();
        controller
            .sign_in(&mut store, "guest", PASSWORD, 40)
            .unwrap();
        let wipe = controller.sign_out(&mut store, 50).unwrap().expect("wipe");
        assert_eq!(wipe.account, guest);
        assert!(wipe.wipe_home && wipe.wipe_temp && wipe.preserve_shared);
        assert!(!controller.is_signed_in());
    }

    #[test]
    fn manual_lock_and_pin_sign_in_path() {
        let (mut store, owner, _bob) = store_with_users();
        store
            .set_pin(owner, owner, Some("482913"), &SALT, 30)
            .unwrap();
        let mut controller = SessionController::new();
        controller
            .sign_in_pin(&mut store, owner, "482913", 40)
            .unwrap();
        assert!(controller.lock());
        assert!(controller.current().unwrap().is_locked());
        let unlocked = controller
            .unlock_with_password(&mut store, "alice", PASSWORD, 50)
            .unwrap();
        assert!(!unlocked.is_locked());
        let policy = SignInPolicy::default();
        assert_eq!(controller.lock_if_idle(999_999, &policy), Some(true));
        assert!(controller.current().unwrap().is_locked());
        assert_eq!(controller.activity(1_000_000, &policy), Some(true));
    }
}
