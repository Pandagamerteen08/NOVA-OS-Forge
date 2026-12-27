//! Host-testable storage authorization over kernel-provided caller identity.
//!
//! The storage service validates the kernel-captured [`CallerIdentity`] for
//! every request and calls these functions for every access decision. The
//! caller record is never parsed from message bytes, so a client cannot forge
//! a UID, PID, role or session by adding fields to a storage request.
//!
//! Policy summary:
//! - `System` uses the explicit system grant on each volume.
//! - `User`/`Administrator` need an explicit per-volume grant for reads and
//!   writes. An administrator does not bypass the data grant.
//! - Only `System` or an authenticated `Administrator` may unmount, change
//!   grants, enumerate partitions, read storage statistics or flush globally.
//! - A storage handle is tied to the full caller identity that opened it.
//!   Another user or process gets a permission refusal; the same user with a
//!   different session generation or process instance gets a stale-handle
//!   refusal.

use crate::volume::{GrantSubject, MountGrant, MountMode, StorageErrorClass};
use nova_syscall::{
    CallerIdentity, CallerIdentityError, PRINCIPAL_KIND_SYSTEM, PRINCIPAL_KIND_USER,
    PRINCIPAL_ROLE_ADMINISTRATOR, PRINCIPAL_ROLE_STANDARD,
};

/// Why a storage authorization check refused a caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizationError {
    /// The identity record failed structural validation.
    InvalidIdentity(CallerIdentityError),
    /// The identity's sender PID does not match the kernel-supplied sender.
    IdentityPidMismatch,
    /// The caller is unauthenticated and has no storage authority.
    Unauthenticated,
    /// The caller has no grant or lacks the required privileged role.
    Permission,
}

impl AuthorizationError {
    /// Maps every authorization refusal to a fail-closed storage error class.
    pub const fn storage_class(self) -> StorageErrorClass {
        StorageErrorClass::Permission
    }
}

/// Why a storage handle cannot be used by the current caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandleAccessError {
    /// The caller identity record is invalid or belongs to another principal.
    Foreign,
    /// The same user or process lineage presented a stale session/instance.
    Stale,
}

/// Validates one kernel-provided identity against the sender PID in the
/// receive record. A mismatch means the records disagree and must fail closed.
pub fn validate_caller(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
) -> Result<(), AuthorizationError> {
    identity
        .validate()
        .map_err(AuthorizationError::InvalidIdentity)?;
    if expected_sender_pid == 0 || identity.sender_pid != expected_sender_pid {
        return Err(AuthorizationError::IdentityPidMismatch);
    }
    Ok(())
}

/// Resolves a validated caller identity to the existing mount-grant subject.
pub fn resolve_subject(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
) -> Result<GrantSubject, AuthorizationError> {
    validate_caller(identity, expected_sender_pid)?;
    match identity.principal_kind {
        PRINCIPAL_KIND_SYSTEM => Ok(GrantSubject::System),
        PRINCIPAL_KIND_USER => match identity.role {
            PRINCIPAL_ROLE_ADMINISTRATOR => Ok(GrantSubject::Administrator(identity.uid)),
            PRINCIPAL_ROLE_STANDARD => Ok(GrantSubject::User(identity.uid)),
            _ => Err(AuthorizationError::Permission),
        },
        _ => Err(AuthorizationError::Unauthenticated),
    }
}

/// Authorizes read access to one volume using its explicit grant table.
pub fn authorize_read(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
    grant: &MountGrant,
) -> Result<GrantSubject, AuthorizationError> {
    let subject = resolve_subject(identity, expected_sender_pid)?;
    grant
        .allows(subject, MountMode::ReadOnly)
        .map_err(|_| AuthorizationError::Permission)?;
    Ok(subject)
}

/// Authorizes write access to one volume using its explicit grant table.
/// Callers must still check the mount mode, refusal state and lifecycle.
pub fn authorize_write(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
    grant: &MountGrant,
) -> Result<GrantSubject, AuthorizationError> {
    let subject = resolve_subject(identity, expected_sender_pid)?;
    grant
        .allows(subject, MountMode::ReadWrite)
        .map_err(|_| AuthorizationError::Permission)?;
    Ok(subject)
}

/// Authorizes flushing one volume. A writable mount requires the write grant;
/// a read-only mount requires only the read grant because flush is a no-op.
pub fn authorize_flush_volume(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
    grant: &MountGrant,
    writable_mount: bool,
) -> Result<GrantSubject, AuthorizationError> {
    if writable_mount {
        authorize_write(identity, expected_sender_pid, grant)
    } else {
        authorize_read(identity, expected_sender_pid, grant)
    }
}

/// Returns true when a volume or tombstone is visible to the caller.
pub fn volume_visible(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
    grant: &MountGrant,
) -> bool {
    authorize_read(identity, expected_sender_pid, grant).is_ok()
}

/// Authorizes unmount and force-unmount. Only `System` or an authenticated
/// `Administrator` may unmount; standard users are refused even with grants.
pub fn authorize_unmount(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
) -> Result<GrantSubject, AuthorizationError> {
    let subject = resolve_subject(identity, expected_sender_pid)?;
    match subject {
        GrantSubject::System | GrantSubject::Administrator(_) => Ok(subject),
        GrantSubject::User(_) => Err(AuthorizationError::Permission),
    }
}

/// Authorizes a privileged administrative operation: mount-grant changes,
/// partition enumeration, storage statistics and global flush.
pub fn authorize_admin(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
) -> Result<GrantSubject, AuthorizationError> {
    let subject = resolve_subject(identity, expected_sender_pid)?;
    if MountGrant::can_manage_grants(subject) {
        Ok(subject)
    } else {
        Err(AuthorizationError::Permission)
    }
}

/// Authorizes changing mount grants and returns the actor subject.
pub fn authorize_manage_grants(
    identity: &CallerIdentity,
    expected_sender_pid: u64,
) -> Result<GrantSubject, AuthorizationError> {
    authorize_admin(identity, expected_sender_pid)
}

/// Checks whether one caller may use a handle opened by `owner`.
///
/// The complete identity is compared. A different principal, account or user
/// is foreign. The same user with a changed session generation, session,
/// process instance or PID is stale. No caller may borrow another process's
/// handle merely by presenting the same UID.
pub fn authorize_handle(
    owner: &CallerIdentity,
    caller: &CallerIdentity,
    expected_sender_pid: u64,
) -> Result<(), HandleAccessError> {
    if validate_caller(caller, expected_sender_pid).is_err() || owner.validate().is_err() {
        return Err(HandleAccessError::Foreign);
    }
    if owner.principal_kind != caller.principal_kind {
        return Err(HandleAccessError::Foreign);
    }
    match caller.principal_kind {
        PRINCIPAL_KIND_SYSTEM => {
            if owner.sender_pid != caller.sender_pid {
                Err(HandleAccessError::Foreign)
            } else if owner.sender_instance != caller.sender_instance {
                Err(HandleAccessError::Stale)
            } else {
                Ok(())
            }
        }
        PRINCIPAL_KIND_USER => {
            if owner.account_id != caller.account_id
                || owner.uid != caller.uid
                || owner.gid != caller.gid
                || owner.role != caller.role
            {
                return Err(HandleAccessError::Foreign);
            }
            if owner.session_id != caller.session_id
                || owner.session_generation != caller.session_generation
                || owner.sender_pid != caller.sender_pid
                || owner.sender_instance != caller.sender_instance
            {
                return Err(HandleAccessError::Stale);
            }
            Ok(())
        }
        _ => Err(HandleAccessError::Foreign),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::volume::{GrantError, VolumeRefusal};
    use nova_syscall::{
        PRINCIPAL_KIND_UNAUTHENTICATED, PRINCIPAL_ROLE_NONE, PRINCIPAL_ROLE_SERVICE,
    };

    fn system(pid: u64) -> CallerIdentity {
        CallerIdentity::system(pid, 100 + pid)
    }

    fn user(pid: u64, role: u32, uid: u32, session_generation: u64) -> CallerIdentity {
        CallerIdentity::user(pid, 200 + pid, role, uid, uid, uid, 1, session_generation)
    }

    fn admin(pid: u64, uid: u32, generation: u64) -> CallerIdentity {
        user(pid, PRINCIPAL_ROLE_ADMINISTRATOR, uid, generation)
    }

    fn standard(pid: u64, uid: u32, generation: u64) -> CallerIdentity {
        user(pid, PRINCIPAL_ROLE_STANDARD, uid, generation)
    }

    fn grant_with(entries: &[(u32, MountMode)]) -> MountGrant {
        let mut grant = MountGrant::system(MountMode::ReadWrite);
        for &(uid, mode) in entries {
            grant
                .grant_user(GrantSubject::System, uid, mode, false)
                .expect("grant");
        }
        grant
    }

    #[test]
    fn authorized_user_read_access() {
        let grant = grant_with(&[(1000, MountMode::ReadOnly)]);
        let identity = standard(11, 1000, 3);
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Ok(GrantSubject::User(1000))
        );
        assert!(volume_visible(&identity, 11, &grant));
    }

    #[test]
    fn authorized_user_write_access() {
        let grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let identity = standard(11, 1000, 3);
        assert_eq!(
            authorize_write(&identity, 11, &grant),
            Ok(GrantSubject::User(1000))
        );
        assert_eq!(
            authorize_flush_volume(&identity, 11, &grant, true),
            Ok(GrantSubject::User(1000))
        );
    }

    #[test]
    fn read_only_grant_refuses_writes() {
        let grant = grant_with(&[(1000, MountMode::ReadOnly)]);
        let identity = standard(11, 1000, 3);
        assert_eq!(
            authorize_write(&identity, 11, &grant),
            Err(AuthorizationError::Permission)
        );
        assert!(authorize_read(&identity, 11, &grant).is_ok());
        assert_eq!(
            authorize_flush_volume(&identity, 11, &grant, true),
            Err(AuthorizationError::Permission)
        );
    }

    #[test]
    fn unauthorized_user_access_is_refused() {
        let grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let other = standard(12, 1002, 3);
        assert_eq!(
            authorize_read(&other, 12, &grant),
            Err(AuthorizationError::Permission)
        );
        assert_eq!(
            authorize_write(&other, 12, &grant),
            Err(AuthorizationError::Permission)
        );
        assert!(!volume_visible(&other, 12, &grant));

        let nobody = CallerIdentity::unauthenticated(13, 99);
        assert_eq!(
            authorize_read(&nobody, 13, &grant),
            Err(AuthorizationError::Unauthenticated)
        );
        let empty = MountGrant::none();
        assert_eq!(
            authorize_read(&system(1), 1, &empty),
            Err(AuthorizationError::Permission)
        );
    }

    #[test]
    fn unauthorized_unmount_and_force_unmount_are_refused() {
        let user = standard(11, 1000, 3);
        assert_eq!(
            authorize_unmount(&user, 11),
            Err(AuthorizationError::Permission)
        );
        let admin = admin(12, 1001, 4);
        assert_eq!(
            authorize_unmount(&admin, 12),
            Ok(GrantSubject::Administrator(1001))
        );
        assert_eq!(authorize_unmount(&system(1), 1), Ok(GrantSubject::System));
        let nobody = CallerIdentity::unauthenticated(13, 99);
        assert_eq!(
            authorize_unmount(&nobody, 13),
            Err(AuthorizationError::Unauthenticated)
        );
        // Standard users cannot gain administrative authority from storage.
        assert_eq!(
            authorize_manage_grants(&user, 11),
            Err(AuthorizationError::Permission)
        );
    }

    #[test]
    fn authorized_administrative_operation_uses_approved_policy() {
        let grant = grant_with(&[(1001, MountMode::ReadWrite)]);
        let admin_caller = admin(12, 1001, 4);
        assert_eq!(
            authorize_manage_grants(&admin_caller, 12),
            Ok(GrantSubject::Administrator(1001))
        );
        assert_eq!(
            authorize_admin(&admin_caller, 12),
            Ok(GrantSubject::Administrator(1001))
        );
        assert_eq!(
            authorize_read(&admin_caller, 12, &grant),
            Ok(GrantSubject::Administrator(1001))
        );

        // An administrator still needs an explicit data grant.
        let ungranted = admin(14, 1009, 5);
        assert_eq!(
            authorize_read(&ungranted, 14, &grant),
            Err(AuthorizationError::Permission)
        );
        assert_eq!(
            authorize_write(&ungranted, 14, &grant),
            Err(AuthorizationError::Permission)
        );
        assert_eq!(
            authorize_admin(&ungranted, 14),
            Ok(GrantSubject::Administrator(1009))
        );
    }

    #[test]
    fn forged_uid_or_pid_is_rejected() {
        let grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let identity = standard(11, 1000, 3);
        // The kernel receive record says PID 12, but the identity claims 11.
        assert_eq!(
            authorize_read(&identity, 12, &grant),
            Err(AuthorizationError::IdentityPidMismatch)
        );
        // A zero expected PID is never accepted.
        assert_eq!(
            authorize_read(&identity, 0, &grant),
            Err(AuthorizationError::IdentityPidMismatch)
        );
        // Changing only a UID in a locally forged record fails validation or
        // resolves to the forged user, which has no grant.
        let mut forged = standard(11, 1002, 3);
        forged.reserved0 = 1;
        assert_eq!(
            authorize_read(&forged, 11, &grant),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::ReservedNonZero
            ))
        );
    }

    #[test]
    fn stale_process_identity_is_rejected() {
        let grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let owner = standard(11, 1000, 3);
        let mut stale = owner;
        stale.session_generation = 4;
        assert_eq!(
            authorize_read(&stale, 11, &grant),
            Ok(GrantSubject::User(1000))
        );
        assert_eq!(
            authorize_handle(&owner, &stale, 11),
            Err(HandleAccessError::Stale)
        );
        let moved = standard(12, 1000, 3);
        assert_eq!(
            authorize_handle(&owner, &moved, 12),
            Err(HandleAccessError::Stale)
        );
    }

    #[test]
    fn pid_reuse_without_inherited_authority_is_denied() {
        let grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let old_owner = standard(11, 1000, 3);
        // New process instance with the same PID: fresh instance, unauth.
        let reused = CallerIdentity::unauthenticated(11, 999);
        assert_eq!(
            authorize_read(&reused, 11, &grant),
            Err(AuthorizationError::Unauthenticated)
        );
        assert_eq!(
            authorize_handle(&old_owner, &reused, 11),
            Err(HandleAccessError::Foreign)
        );
        // Even if the new instance is bound to the same UID, its generation
        // and instance differ, so the old handle is stale, not inherited.
        let rebound = standard(11, 1000, 7);
        assert_eq!(
            authorize_handle(&old_owner, &rebound, 11),
            Err(HandleAccessError::Stale)
        );
    }

    #[test]
    fn grant_revocation_immediately_removes_access() {
        let mut grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let identity = standard(11, 1000, 3);
        assert!(authorize_write(&identity, 11, &grant).is_ok());
        assert_eq!(grant.revoke_user(GrantSubject::System, 1000), Ok(true));
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Err(AuthorizationError::Permission)
        );
        assert_eq!(
            authorize_write(&identity, 11, &grant),
            Err(AuthorizationError::Permission)
        );
        assert_eq!(
            grant.grant_user(GrantSubject::User(1000), 1001, MountMode::ReadWrite, false),
            Err(GrantError::NotAuthorized)
        );
    }

    #[test]
    fn cross_user_handle_isolation() {
        let owner = standard(11, 1000, 3);
        let other = standard(12, 1002, 3);
        assert_eq!(
            authorize_handle(&owner, &other, 12),
            Err(HandleAccessError::Foreign)
        );
        assert_eq!(authorize_handle(&owner, &owner, 11), Ok(()));
        let system_owner = system(1);
        assert_eq!(
            authorize_handle(&system_owner, &owner, 11),
            Err(HandleAccessError::Foreign)
        );
        assert_eq!(
            authorize_handle(&owner, &system_owner, 1),
            Err(HandleAccessError::Foreign)
        );
        let mut same_user_other_role = admin(11, 1000, 3);
        assert_eq!(
            authorize_handle(&owner, &same_user_other_role, 11),
            Err(HandleAccessError::Foreign)
        );
        same_user_other_role.role = PRINCIPAL_ROLE_STANDARD;
        assert_eq!(authorize_handle(&owner, &same_user_other_role, 11), Ok(()));
    }

    #[test]
    fn unsupported_and_malformed_identity_records_are_rejected() {
        let grant = grant_with(&[(1000, MountMode::ReadWrite)]);
        let mut identity = standard(11, 1000, 3);
        identity.abi_version = 2;
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::UnsupportedVersion
            ))
        );
        let mut identity = standard(11, 1000, 3);
        identity.size = 64;
        assert_eq!(
            authorize_write(&identity, 11, &grant),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::InvalidSize
            ))
        );
        let mut identity = standard(11, 1000, 3);
        identity.reserved0 = 1;
        assert_eq!(
            authorize_manage_grants(&identity, 11),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::ReservedNonZero
            ))
        );
        let mut identity = standard(11, 1000, 3);
        identity.reserved1 = 0x80;
        assert_eq!(
            authorize_unmount(&identity, 11),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::ReservedNonZero
            ))
        );
        let mut identity = standard(11, 1000, 3);
        identity.principal_kind = 7;
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::InvalidKind
            ))
        );
        let mut identity = standard(11, 1000, 3);
        identity.role = 9;
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::InvalidRole
            ))
        );
        let mut identity = standard(11, 1000, 3);
        identity.account_id = 0;
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::InvalidFields
            ))
        );
        let mut identity = CallerIdentity::system(11, 12);
        identity.role = PRINCIPAL_ROLE_NONE;
        assert_eq!(
            authorize_unmount(&identity, 11),
            Err(AuthorizationError::InvalidIdentity(
                CallerIdentityError::InvalidFields
            ))
        );
        let mut identity = CallerIdentity::unauthenticated(11, 12);
        identity.principal_kind = PRINCIPAL_KIND_UNAUTHENTICATED;
        assert_eq!(identity.role, PRINCIPAL_ROLE_NONE);
        assert_eq!(
            authorize_read(&identity, 11, &grant),
            Err(AuthorizationError::Unauthenticated)
        );
        let mut system = CallerIdentity::system(11, 12);
        system.role = PRINCIPAL_ROLE_SERVICE;
        assert_eq!(system.validate(), Ok(()));
        assert_eq!(VolumeRefusal::NotGranted.code(), 11);
    }
}
