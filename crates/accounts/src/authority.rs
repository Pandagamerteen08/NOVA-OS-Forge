//! Host-testable caller policy for the local accounts service.
//!
//! The service maps each kernel-captured `CallerIdentity` into [`CallerFacts`]
//! and calls [`authorize`] for every sensitive operation. Keeping this decision
//! table independent of syscalls lets host tests cover the caller/session
//! binding rules that the ring-3 service enforces.

/// Principal kind code copied from the kernel identity record.
pub const KIND_UNAUTHENTICATED: u8 = 0;
/// Principal kind code for a kernel-trusted system service.
pub const KIND_SYSTEM: u8 = 1;
/// Principal kind code for a bound local user.
pub const KIND_USER: u8 = 2;
/// Role code for a trusted system service.
pub const ROLE_SERVICE: u32 = 3;

/// Flat, validated caller facts taken from one kernel identity record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallerFacts {
    /// True when the source identity record passed structural validation.
    pub valid: bool,
    /// Sender process identifier.
    pub pid: u64,
    /// Sender process instance token.
    pub instance: u64,
    /// Principal kind code (`KIND_*`).
    pub principal_kind: u8,
    /// Role code.
    pub role: u32,
    /// Bound account identifier, zero for non-user principals.
    pub account_id: u32,
    /// Bound user identifier, zero for non-user principals.
    pub uid: u32,
    /// Bound primary group identifier, zero for non-user principals.
    pub gid: u32,
    /// Bound account session identifier, zero for non-user principals.
    pub session_id: u32,
    /// Kernel-assigned session generation, zero for revoked/non-user principals.
    pub session_generation: u64,
}

impl CallerFacts {
    /// Builds a caller record from already decoded identity fields.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        valid: bool,
        pid: u64,
        instance: u64,
        principal_kind: u8,
        role: u32,
        account_id: u32,
        uid: u32,
        gid: u32,
        session_id: u32,
        session_generation: u64,
    ) -> Self {
        Self {
            valid,
            pid,
            instance,
            principal_kind,
            role,
            account_id,
            uid,
            gid,
            session_id,
            session_generation,
        }
    }
}

/// Process/session binding recorded after a successful principal bind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoundSession {
    /// Bound caller process identifier.
    pub pid: u64,
    /// Bound caller process instance token.
    pub instance: u64,
    /// Bound user role code.
    pub role: u32,
    /// Bound account identifier.
    pub account_id: u32,
    /// Bound user identifier.
    pub uid: u32,
    /// Bound primary group identifier.
    pub gid: u32,
    /// Bound account session identifier.
    pub session_id: u32,
    /// Kernel-assigned session generation.
    pub session_generation: u64,
}

impl BoundSession {
    /// Returns true when the caller is the bound user identity itself.
    pub fn matches_user(self, caller: &CallerFacts) -> bool {
        caller.valid
            && caller.principal_kind == KIND_USER
            && caller.pid == self.pid
            && caller.instance == self.instance
            && caller.role == self.role
            && caller.account_id == self.account_id
            && caller.uid == self.uid
            && caller.gid == self.gid
            && caller.session_id == self.session_id
            && caller.session_generation == self.session_generation
    }

    /// Returns true when the caller is the same live process instance after
    /// its user principal was revoked for a locked session.
    pub fn matches_revoked_process(self, caller: &CallerFacts) -> bool {
        caller.valid
            && caller.principal_kind == KIND_UNAUTHENTICATED
            && caller.pid == self.pid
            && caller.instance == self.instance
    }
}

/// Sensitive accounts operation that requires caller authorization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountOperation {
    /// Bootstrap the first owner; trusted system setup only.
    CreateOwner,
    /// Sign in and bind the caller process to the verified account.
    SignIn,
    /// List accounts; system or the bound signed-in user only.
    List,
    /// Change a password; the bound signed-in user only.
    ChangePassword,
    /// Lock the active session and revoke the kernel user principal.
    Lock,
    /// Unlock a locked session; same revoked process instance only.
    Unlock,
    /// Sign out and revoke the kernel user principal.
    SignOut,
}

/// Returns true when the caller is a valid trusted system service principal.
pub fn is_system_service(caller: CallerFacts) -> bool {
    caller.valid && caller.principal_kind == KIND_SYSTEM && caller.role == ROLE_SERVICE
}

/// Authorizes one sensitive accounts operation against the active session.
///
/// `binding` is the caller recorded for the single active session, and
/// `session_locked` is true when that session is currently locked and its
/// kernel user principal has been revoked back to `Unauthenticated`.
pub fn authorize(
    operation: AccountOperation,
    caller: CallerFacts,
    binding: Option<BoundSession>,
    session_locked: bool,
) -> bool {
    if !caller.valid {
        return false;
    }
    match operation {
        AccountOperation::CreateOwner => is_system_service(caller),
        AccountOperation::SignIn => {
            if caller.principal_kind == KIND_SYSTEM {
                return false;
            }
            match binding {
                Some(bound) => caller.pid == bound.pid && caller.instance == bound.instance,
                None => true,
            }
        }
        AccountOperation::List => {
            if is_system_service(caller) {
                return true;
            }
            binding.is_some_and(|bound| bound.matches_user(&caller))
        }
        AccountOperation::ChangePassword | AccountOperation::Lock => {
            binding.is_some_and(|bound| !session_locked && bound.matches_user(&caller))
        }
        AccountOperation::Unlock => {
            binding.is_some_and(|bound| session_locked && bound.matches_revoked_process(&caller))
        }
        AccountOperation::SignOut => match binding {
            Some(bound) if session_locked => bound.matches_revoked_process(&caller),
            Some(bound) => bound.matches_user(&caller),
            None => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> CallerFacts {
        CallerFacts::new(true, 3, 30, KIND_SYSTEM, ROLE_SERVICE, 0, 0, 0, 0, 0)
    }

    fn user(pid: u64, instance: u64, generation: u64) -> CallerFacts {
        CallerFacts::new(
            true, pid, instance, KIND_USER, 1, 7, 1000, 1000, 2, generation,
        )
    }

    fn revoked(pid: u64, instance: u64) -> CallerFacts {
        CallerFacts::new(true, pid, instance, KIND_UNAUTHENTICATED, 0, 0, 0, 0, 0, 0)
    }

    fn binding() -> BoundSession {
        BoundSession {
            pid: 10,
            instance: 100,
            role: 1,
            account_id: 7,
            uid: 1000,
            gid: 1000,
            session_id: 2,
            session_generation: 55,
        }
    }

    #[test]
    fn owner_creation_requires_a_valid_system_service_caller() {
        assert!(authorize(
            AccountOperation::CreateOwner,
            system(),
            None,
            false
        ));
        assert!(!authorize(
            AccountOperation::CreateOwner,
            user(10, 100, 55),
            Some(binding()),
            false
        ));
        assert!(!authorize(
            AccountOperation::CreateOwner,
            revoked(10, 100),
            Some(binding()),
            true
        ));
        let mut invalid = system();
        invalid.valid = false;
        assert!(!authorize(
            AccountOperation::CreateOwner,
            invalid,
            None,
            false
        ));
    }

    #[test]
    fn sign_in_rejects_system_and_other_processes_while_a_session_is_bound() {
        let bound = Some(binding());
        assert!(authorize(
            AccountOperation::SignIn,
            revoked(10, 100),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::SignIn,
            revoked(11, 101),
            bound,
            false
        ));
        assert!(!authorize(AccountOperation::SignIn, system(), None, false));
        assert!(authorize(
            AccountOperation::SignIn,
            revoked(12, 120),
            None,
            false
        ));
    }

    #[test]
    fn list_and_mutations_require_the_exact_bound_user_identity() {
        let bound = Some(binding());
        let exact = user(10, 100, 55);
        for operation in [
            AccountOperation::List,
            AccountOperation::ChangePassword,
            AccountOperation::Lock,
        ] {
            assert!(authorize(operation, exact, bound, false));
        }
        assert!(authorize(AccountOperation::List, system(), bound, false));
        assert!(!authorize(AccountOperation::Lock, system(), bound, false));
        // Different process, account, session or generation is refused.
        assert!(!authorize(
            AccountOperation::ChangePassword,
            user(11, 100, 55),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::ChangePassword,
            user(10, 101, 55),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::ChangePassword,
            user(10, 100, 54),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::List,
            user(10, 100, 54),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::ChangePassword,
            user(10, 100, 55),
            bound,
            true
        ));
    }

    #[test]
    fn unlock_and_locked_sign_out_require_the_same_revoked_process_instance() {
        let bound = Some(binding());
        assert!(authorize(
            AccountOperation::Unlock,
            revoked(10, 100),
            bound,
            true
        ));
        assert!(authorize(
            AccountOperation::SignOut,
            revoked(10, 100),
            bound,
            true
        ));
        assert!(!authorize(
            AccountOperation::Unlock,
            revoked(10, 101),
            bound,
            true
        ));
        assert!(!authorize(
            AccountOperation::Unlock,
            revoked(11, 100),
            bound,
            true
        ));
        assert!(!authorize(
            AccountOperation::Unlock,
            user(10, 100, 55),
            bound,
            true
        ));
        assert!(!authorize(
            AccountOperation::Unlock,
            revoked(10, 100),
            bound,
            false
        ));
        assert!(authorize(
            AccountOperation::SignOut,
            user(10, 100, 55),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::SignOut,
            revoked(10, 100),
            bound,
            false
        ));
        assert!(!authorize(
            AccountOperation::SignOut,
            revoked(10, 100),
            None,
            false
        ));
    }
}
