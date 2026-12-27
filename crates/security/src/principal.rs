//! Host-testable kernel process-principal table policy.
//!
//! The kernel owns one fixed slot table indexed by process slot. Every newly
//! created process receives a fresh, non-zero instance token. The instance is
//! independent of the PID: a later process in the same slot, or a future
//! process that reuses the same PID, gets a different instance and never
//! inherits the previous process's principal or authority.
//!
//! Trusted kernel service starts receive the `System` principal. Raw user
//! spawns from a `System` or unauthenticated parent are capped to
//! `Unauthenticated`; raw spawns from a bound user inherit that user's
//! principal fields with a fresh process instance and the same session epoch.
//! `bind_user` can only assign a standard user or administrator principal. It
//! never creates or upgrades a `System` principal; another process's `System`
//! principal is protected, while an identity-authority holder may lower its
//! own `System` principal (used by the diagnostic identity test fixture).

#![allow(clippy::module_name_repetitions)]

use nova_syscall::{
    CALLER_IDENTITY_ABI_VERSION, CALLER_IDENTITY_BYTES, CallerIdentity, PRINCIPAL_KIND_SYSTEM,
    PRINCIPAL_KIND_UNAUTHENTICATED, PRINCIPAL_KIND_USER, PRINCIPAL_ROLE_ADMINISTRATOR,
    PRINCIPAL_ROLE_NONE, PRINCIPAL_ROLE_STANDARD,
};

/// Failure from a principal table transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrincipalError {
    /// Slot index is outside the fixed table.
    SlotOutOfRange,
    /// The target slot already holds a live principal.
    SlotInUse,
    /// The target slot holds no live principal.
    SlotEmpty,
    /// The supplied target PID, instance token or process record is stale.
    StaleIdentity,
    /// A bind tried to modify another process's protected `System` principal.
    ProtectedSystem,
    /// The requested role is not a bindable user role.
    InvalidBindRole,
    /// A bind field is zero or otherwise invalid.
    InvalidBindFields,
}

/// Fixed-capacity process-principal table.
#[derive(Clone)]
pub struct PrincipalTable<const N: usize> {
    slots: [Option<CallerIdentity>; N],
    next_instance: u64,
    next_session_generation: u64,
}

impl<const N: usize> PrincipalTable<N> {
    /// Creates an empty table. Monotonic counters start at zero and are
    /// incremented before use, so issued values are never zero.
    pub const fn new() -> Self {
        Self {
            slots: [None; N],
            next_instance: 0,
            next_session_generation: 0,
        }
    }

    fn allocate_instance(&mut self) -> u64 {
        loop {
            self.next_instance = self.next_instance.wrapping_add(1);
            if self.next_instance != 0 {
                return self.next_instance;
            }
        }
    }

    fn allocate_session_generation(&mut self) -> u64 {
        loop {
            self.next_session_generation = self.next_session_generation.wrapping_add(1);
            if self.next_session_generation != 0 {
                return self.next_session_generation;
            }
        }
    }

    fn install(
        &mut self,
        slot: usize,
        pid: u64,
        identity: CallerIdentity,
    ) -> Result<CallerIdentity, PrincipalError> {
        if slot >= N {
            return Err(PrincipalError::SlotOutOfRange);
        }
        if pid == 0 {
            return Err(PrincipalError::StaleIdentity);
        }
        if self.slots[slot].is_some() {
            return Err(PrincipalError::SlotInUse);
        }
        if identity.validate().is_err() {
            return Err(PrincipalError::StaleIdentity);
        }
        self.slots[slot] = Some(identity);
        Ok(identity)
    }

    /// Assigns the trusted `System` principal to a kernel-created root or
    /// kernel-started trusted service process.
    pub fn create_trusted(
        &mut self,
        slot: usize,
        pid: u64,
    ) -> Result<CallerIdentity, PrincipalError> {
        let instance = self.allocate_instance();
        self.install(slot, pid, CallerIdentity::system(pid, instance))
    }

    /// Assigns a child process principal. Only a bound user parent passes its
    /// user fields; every other parent produces an unauthenticated principal.
    /// The child always receives a fresh process instance.
    pub fn create_child(
        &mut self,
        slot: usize,
        pid: u64,
        parent: Option<CallerIdentity>,
    ) -> Result<CallerIdentity, PrincipalError> {
        let instance = self.allocate_instance();
        let identity = match parent {
            Some(parent)
                if parent.validate().is_ok() && parent.principal_kind == PRINCIPAL_KIND_USER =>
            {
                CallerIdentity::user(
                    pid,
                    instance,
                    parent.role,
                    parent.account_id,
                    parent.uid,
                    parent.gid,
                    parent.session_id,
                    parent.session_generation,
                )
            }
            _ => CallerIdentity::unauthenticated(pid, instance),
        };
        self.install(slot, pid, identity)
    }

    /// Binds a verified local account principal to one live target process.
    ///
    /// `caller_pid` is the process holding the identity-authority capability.
    /// A target `System` principal may only be lowered by that same process;
    /// no bind can create or upgrade to `System`. Rebinding a `User` target
    /// allocates a fresh session generation and also lowers every other live
    /// `User` principal that shares the target's previous session generation
    /// (inherited children of the earlier session) to `Unauthenticated`, with
    /// its own PID and instance preserved.
    #[allow(clippy::too_many_arguments)]
    pub fn bind_user(
        &mut self,
        caller_pid: u64,
        target_slot: usize,
        target_pid: u64,
        target_instance: u64,
        role: u32,
        account_id: u32,
        uid: u32,
        gid: u32,
        session_id: u32,
    ) -> Result<CallerIdentity, PrincipalError> {
        if role != PRINCIPAL_ROLE_STANDARD && role != PRINCIPAL_ROLE_ADMINISTRATOR {
            return Err(PrincipalError::InvalidBindRole);
        }
        if target_slot >= N {
            return Err(PrincipalError::SlotOutOfRange);
        }
        if target_pid == 0
            || target_instance == 0
            || account_id == 0
            || uid == 0
            || gid == 0
            || session_id == 0
        {
            return Err(PrincipalError::InvalidBindFields);
        }
        let Some(current) = self.slots[target_slot] else {
            return Err(PrincipalError::StaleIdentity);
        };
        if current.sender_pid != target_pid || current.sender_instance != target_instance {
            return Err(PrincipalError::StaleIdentity);
        }
        if current.principal_kind == PRINCIPAL_KIND_SYSTEM && target_pid != caller_pid {
            return Err(PrincipalError::ProtectedSystem);
        }
        if current.principal_kind != PRINCIPAL_KIND_SYSTEM
            && current.principal_kind != PRINCIPAL_KIND_UNAUTHENTICATED
            && current.principal_kind != PRINCIPAL_KIND_USER
        {
            return Err(PrincipalError::StaleIdentity);
        }
        let previous_generation =
            (current.principal_kind == PRINCIPAL_KIND_USER).then_some(current.session_generation);
        let session_generation = self.allocate_session_generation();
        let identity = CallerIdentity::user(
            current.sender_pid,
            current.sender_instance,
            role,
            account_id,
            uid,
            gid,
            session_id,
            session_generation,
        );
        if let Some(previous) = previous_generation {
            for (slot_index, slot) in self.slots.iter_mut().enumerate() {
                if slot_index == target_slot {
                    continue;
                }
                if let Some(existing) = slot
                    && existing.principal_kind == PRINCIPAL_KIND_USER
                    && existing.session_generation == previous
                {
                    *slot = Some(CallerIdentity::unauthenticated(
                        existing.sender_pid,
                        existing.sender_instance,
                    ));
                }
            }
        }
        self.slots[target_slot] = Some(identity);
        Ok(identity)
    }

    /// Revokes a bound user principal and returns it to `Unauthenticated`.
    ///
    /// The target PID and instance must match the live record. Revocation is
    /// only defined for a `User` principal; `System` is protected unless the
    /// authority lowers itself, and unauthenticated records reject revocation
    /// with `StaleIdentity`. The process instance is preserved so a later
    /// unlock can bind the same process with a fresh session generation.
    /// Every other live `User` principal that shares the revoked session
    /// generation (a raw child spawned while the session was active) is also
    /// lowered to `Unauthenticated` with its own PID and instance preserved;
    /// independently bound sessions and `System` principals are unchanged.
    pub fn revoke_user(
        &mut self,
        caller_pid: u64,
        target_slot: usize,
        target_pid: u64,
        target_instance: u64,
    ) -> Result<CallerIdentity, PrincipalError> {
        if target_slot >= N {
            return Err(PrincipalError::SlotOutOfRange);
        }
        if target_pid == 0 || target_instance == 0 {
            return Err(PrincipalError::InvalidBindFields);
        }
        let Some(current) = self.slots[target_slot] else {
            return Err(PrincipalError::StaleIdentity);
        };
        if current.sender_pid != target_pid || current.sender_instance != target_instance {
            return Err(PrincipalError::StaleIdentity);
        }
        if current.principal_kind == PRINCIPAL_KIND_SYSTEM {
            if target_pid != caller_pid {
                return Err(PrincipalError::ProtectedSystem);
            }
            return Err(PrincipalError::InvalidBindRole);
        }
        if current.principal_kind != PRINCIPAL_KIND_USER {
            return Err(PrincipalError::StaleIdentity);
        }
        let session_generation = current.session_generation;
        let identity = CallerIdentity::unauthenticated(target_pid, target_instance);
        self.slots[target_slot] = Some(identity);
        for slot in &mut self.slots {
            if let Some(existing) = slot
                && existing.principal_kind == PRINCIPAL_KIND_USER
                && existing.session_generation == session_generation
            {
                *slot = Some(CallerIdentity::unauthenticated(
                    existing.sender_pid,
                    existing.sender_instance,
                ));
            }
        }
        Ok(identity)
    }

    /// Lowers every live `User` principal to `Unauthenticated`.
    ///
    /// Used when the last process holding `IdentityAuthority` exits (for
    /// example, an accounts service restart). Every lowered record keeps its
    /// PID and process instance but loses all user, account and session fields.
    /// `System` and already unauthenticated records are unchanged. Returns the
    /// number of lowered user records, including invalid user records.
    pub fn revoke_all_users(&mut self) -> usize {
        let mut revoked = 0usize;
        for slot in &mut self.slots {
            if let Some(existing) = slot
                && existing.principal_kind == PRINCIPAL_KIND_USER
            {
                *slot = Some(CallerIdentity::unauthenticated(
                    existing.sender_pid,
                    existing.sender_instance,
                ));
                revoked += 1;
            }
        }
        revoked
    }

    /// Returns the live principal in one slot without revalidating it.
    pub fn get(&self, slot: usize) -> Option<CallerIdentity> {
        self.slots.get(slot).copied().flatten()
    }

    /// Returns the live principal in one slot only when its record validates.
    pub fn get_valid(&self, slot: usize) -> Option<CallerIdentity> {
        let identity = self.get(slot)?;
        (identity.abi_version == CALLER_IDENTITY_ABI_VERSION
            && identity.size == CALLER_IDENTITY_BYTES as u32
            && identity.validate().is_ok())
        .then_some(identity)
    }

    /// Finds one live, valid principal by PID.
    pub fn find_valid_by_pid(&self, pid: u64) -> Option<CallerIdentity> {
        if pid == 0 {
            return None;
        }
        self.slots
            .iter()
            .flatten()
            .find(|identity| identity.sender_pid == pid)
            .copied()
            .filter(|identity| identity.validate().is_ok())
    }

    /// Releases the principal record in one slot on process teardown.
    pub fn remove(&mut self, slot: usize) -> Option<CallerIdentity> {
        self.slots.get_mut(slot)?.take()
    }

    /// Returns the number of live principal records.
    pub fn len(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_some()).count()
    }

    /// Returns true when no principal is live.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<const N: usize> Default for PrincipalTable<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Failure when resolving the identity of a queued IPC sender at delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryIdentityError {
    /// The sender process no longer exists, its record is invalid, or its PID
    /// now belongs to a different process instance.
    PeerDead,
}

/// Resolves the identity that a receiver must authorize for a queued message.
///
/// The receiver must see the sender's authority at delivery time, not the
/// send-time snapshot: a principal revoked, rebound or lowered while the
/// message was queued is returned with its current fields. A missing record,
/// an invalid current record, or a different process instance (PID reuse)
/// fails closed.
pub fn delivery_identity(
    send_time: &CallerIdentity,
    current: Option<&CallerIdentity>,
) -> Result<CallerIdentity, DeliveryIdentityError> {
    let current = current.ok_or(DeliveryIdentityError::PeerDead)?;
    if send_time.sender_pid == 0
        || send_time.sender_instance == 0
        || current.validate().is_err()
        || current.sender_pid != send_time.sender_pid
        || current.sender_instance != send_time.sender_instance
    {
        return Err(DeliveryIdentityError::PeerDead);
    }
    Ok(*current)
}

/// Returns true when the record is a valid `System` service principal.
pub fn is_system_service(identity: &CallerIdentity) -> bool {
    identity.is_system_service()
}

/// Returns true when the record is unauthenticated.
pub fn is_unauthenticated(identity: &CallerIdentity) -> bool {
    identity.validate().is_ok()
        && identity.principal_kind == PRINCIPAL_KIND_UNAUTHENTICATED
        && identity.role == PRINCIPAL_ROLE_NONE
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_syscall::{
        PRINCIPAL_KIND_SYSTEM, PRINCIPAL_ROLE_ADMINISTRATOR, PRINCIPAL_ROLE_SERVICE,
        PRINCIPAL_ROLE_STANDARD,
    };

    #[test]
    fn trusted_start_assigns_a_valid_system_principal() {
        let mut table = PrincipalTable::<16>::new();
        let identity = table.create_trusted(1, 7).expect("trusted principal");
        assert_eq!(identity.principal_kind, PRINCIPAL_KIND_SYSTEM);
        assert_eq!(identity.role, PRINCIPAL_ROLE_SERVICE);
        assert_eq!(identity.sender_pid, 7);
        assert_ne!(identity.sender_instance, 0);
        assert!(identity.validate().is_ok());
        assert!(is_system_service(&identity));
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn raw_children_never_inherit_system_and_get_fresh_instances() {
        let mut table = PrincipalTable::<16>::new();
        let system = table.create_trusted(1, 1).expect("system");
        let child = table.create_child(2, 2, Some(system)).expect("child");
        assert_eq!(child.principal_kind, PRINCIPAL_KIND_UNAUTHENTICATED);
        assert_eq!(child.role, PRINCIPAL_ROLE_NONE);
        assert_eq!(child.sender_pid, 2);
        assert_ne!(child.sender_instance, system.sender_instance);
        assert!(child.validate().is_ok());
        assert!(is_unauthenticated(&child));

        let orphan = table.create_child(3, 3, None).expect("orphan");
        assert_eq!(orphan.principal_kind, PRINCIPAL_KIND_UNAUTHENTICATED);
        assert!(orphan.validate().is_ok());
    }

    #[test]
    fn unauthenticated_parent_children_remain_unauthenticated() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("system");
        let parent = table.create_child(1, 2, None).expect("parent");
        let child = table.create_child(2, 3, Some(parent)).expect("child");
        assert_eq!(child.principal_kind, PRINCIPAL_KIND_UNAUTHENTICATED);
        assert_ne!(child.sender_instance, parent.sender_instance);
        assert!(child.validate().is_ok());
    }

    #[test]
    fn bind_and_inherit_user_principal() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 2, None).expect("target");
        let bound = table
            .bind_user(
                1,
                1,
                target.sender_pid,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                42,
                1000,
                1000,
                9,
            )
            .expect("bind");
        assert_eq!(bound.principal_kind, PRINCIPAL_KIND_USER);
        assert_eq!(bound.uid, 1000);
        assert_eq!(bound.session_generation, 1);

        let child = table.create_child(2, 3, Some(bound)).expect("user child");
        assert_eq!(child.principal_kind, PRINCIPAL_KIND_USER);
        assert_eq!(child.role, PRINCIPAL_ROLE_STANDARD);
        assert_eq!(child.account_id, 42);
        assert_eq!(child.uid, 1000);
        assert_eq!(child.gid, 1000);
        assert_eq!(child.session_id, 9);
        assert_eq!(child.session_generation, bound.session_generation);
        assert_ne!(child.sender_instance, bound.sender_instance);
        assert_ne!(child.sender_pid, bound.sender_pid);
        assert!(child.validate().is_ok());
    }

    #[test]
    fn bind_rejects_invalid_role_fields_and_stale_instances() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        assert_eq!(
            table.bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_SERVICE,
                1,
                1,
                1,
                1
            ),
            Err(PrincipalError::InvalidBindRole)
        );
        assert_eq!(
            table.bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                0,
                1,
                1,
                1
            ),
            Err(PrincipalError::InvalidBindFields)
        );
        assert_eq!(
            table.bind_user(
                1,
                1,
                5,
                target.sender_instance + 1,
                PRINCIPAL_ROLE_STANDARD,
                1,
                1,
                1,
                1
            ),
            Err(PrincipalError::StaleIdentity)
        );
        assert_eq!(
            table.bind_user(
                1,
                1,
                6,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                1,
                1,
                1,
                1
            ),
            Err(PrincipalError::StaleIdentity)
        );
    }

    #[test]
    fn system_principals_are_protected_from_other_binders_and_self_lowering_is_allowed() {
        let mut table = PrincipalTable::<16>::new();
        let authority = table.create_trusted(0, 1).expect("authority");
        let other = table.create_trusted(1, 2).expect("other service");
        assert_eq!(
            table.bind_user(
                authority.sender_pid,
                1,
                other.sender_pid,
                other.sender_instance,
                PRINCIPAL_ROLE_ADMINISTRATOR,
                1,
                1,
                1,
                1
            ),
            Err(PrincipalError::ProtectedSystem)
        );
        // The authority holder may lower its own System principal.
        let lowered = table
            .bind_user(
                authority.sender_pid,
                0,
                authority.sender_pid,
                authority.sender_instance,
                PRINCIPAL_ROLE_ADMINISTRATOR,
                1,
                1001,
                1001,
                1,
            )
            .expect("self lowering");
        assert_eq!(lowered.principal_kind, PRINCIPAL_KIND_USER);
        assert_eq!(lowered.role, PRINCIPAL_ROLE_ADMINISTRATOR);
        assert_eq!(lowered.sender_instance, authority.sender_instance);
        assert_ne!(lowered.session_generation, 0);
    }

    #[test]
    fn revoke_user_returns_process_to_unauthenticated_and_preserves_instance() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        let bound = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_ADMINISTRATOR,
                3,
                1001,
                1001,
                1,
            )
            .expect("bind admin");
        let revoked = table
            .revoke_user(1, 1, 5, target.sender_instance)
            .expect("revoke");
        assert!(is_unauthenticated(&revoked));
        assert_eq!(revoked.sender_pid, bound.sender_pid);
        assert_eq!(revoked.sender_instance, bound.sender_instance);
        assert_ne!(bound.session_generation, revoked.session_generation);
        assert_eq!(
            table.revoke_user(1, 1, 5, target.sender_instance),
            Err(PrincipalError::StaleIdentity)
        );
        // The same process instance can be bound again and gets a fresh
        // session generation that never repeats the revoked one.
        let rebound = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                3,
                1001,
                1001,
                2,
            )
            .expect("rebind");
        assert_ne!(rebound.session_generation, bound.session_generation);
        assert_eq!(rebound.sender_instance, target.sender_instance);
    }

    #[test]
    fn revoke_user_also_revokes_inherited_session_children() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let parent = table.create_child(1, 5, None).expect("parent");
        let bound = table
            .bind_user(
                1,
                1,
                5,
                parent.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                3,
                1000,
                1000,
                1,
            )
            .expect("bind");
        let child = table.create_child(2, 6, Some(bound)).expect("child");
        let other_target = table.create_child(3, 7, None).expect("other");
        let other = table
            .bind_user(
                1,
                3,
                7,
                other_target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                4,
                1001,
                1001,
                2,
            )
            .expect("other bind");
        assert_eq!(child.session_generation, bound.session_generation);
        assert_ne!(other.session_generation, bound.session_generation);

        let revoked = table
            .revoke_user(1, 1, 5, parent.sender_instance)
            .expect("revoke");
        assert!(is_unauthenticated(&revoked));
        let lowered_child = table.get_valid(2).expect("child record");
        assert!(is_unauthenticated(&lowered_child));
        assert_eq!(lowered_child.sender_pid, 6);
        assert_eq!(lowered_child.sender_instance, child.sender_instance);
        // An independently bound session and the System authority stay valid.
        assert_eq!(table.get_valid(3).expect("other record"), other);
        assert!(is_system_service(
            &table.get_valid(0).expect("authority record")
        ));
        // A child spawned after revocation inherits no user fields.
        let later = table
            .create_child(4, 8, Some(lowered_child))
            .expect("later child");
        assert!(is_unauthenticated(&later));
    }

    #[test]
    fn revoke_rejects_system_and_mismatched_targets() {
        let mut table = PrincipalTable::<16>::new();
        let authority = table.create_trusted(0, 1).expect("authority");
        let other = table.create_trusted(1, 2).expect("other");
        assert_eq!(
            table.revoke_user(1, 1, other.sender_pid, other.sender_instance),
            Err(PrincipalError::ProtectedSystem)
        );
        assert_eq!(
            table.revoke_user(1, 0, authority.sender_pid, authority.sender_instance),
            Err(PrincipalError::InvalidBindRole)
        );
        let target = table.create_child(2, 5, None).expect("target");
        assert_eq!(
            table.revoke_user(1, 2, 5, target.sender_instance + 1),
            Err(PrincipalError::StaleIdentity)
        );
        assert_eq!(
            table.revoke_user(1, 2, 6, target.sender_instance),
            Err(PrincipalError::StaleIdentity)
        );
    }

    #[test]
    fn revoke_all_users_lowers_every_user_and_keeps_system_and_unauthenticated() {
        let mut table = PrincipalTable::<16>::new();
        let authority = table.create_trusted(0, 1).expect("authority");
        let other_system = table.create_trusted(1, 2).expect("other system");
        let unauthenticated = table.create_child(2, 5, None).expect("child");
        let target = table.create_child(3, 6, None).expect("target");
        let bound = table
            .bind_user(
                3,
                3,
                6,
                target.sender_instance,
                PRINCIPAL_ROLE_ADMINISTRATOR,
                7,
                1001,
                1001,
                2,
            )
            .expect("bind");
        let inherited = table.create_child(4, 7, Some(bound)).expect("inherited");
        let other_target = table.create_child(5, 8, None).expect("other target");
        let other = table
            .bind_user(
                3,
                5,
                8,
                other_target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                8,
                1000,
                1000,
                1,
            )
            .expect("other bind");
        assert_ne!(bound.session_generation, other.session_generation);
        assert_eq!(inherited.session_generation, bound.session_generation);

        assert_eq!(table.revoke_all_users(), 3);
        for (slot, pid, instance) in [
            (3, 6, target.sender_instance),
            (4, 7, inherited.sender_instance),
            (5, 8, other_target.sender_instance),
        ] {
            let lowered = table.get_valid(slot).expect("lowered record");
            assert!(is_unauthenticated(&lowered));
            assert_eq!(lowered.sender_pid, pid);
            assert_eq!(lowered.sender_instance, instance);
        }
        assert_eq!(table.get_valid(0).expect("authority"), authority);
        assert_eq!(table.get_valid(1).expect("other system"), other_system);
        assert_eq!(
            table.get_valid(2).expect("unauthenticated"),
            unauthenticated
        );
        assert_eq!(table.revoke_all_users(), 0);
    }

    #[test]
    fn rebinding_a_user_parent_lowers_previous_generation_children() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let parent = table.create_child(1, 5, None).expect("parent");
        let first = table
            .bind_user(
                1,
                1,
                parent.sender_pid,
                parent.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                3,
                1000,
                1000,
                1,
            )
            .expect("first bind");
        let child = table.create_child(2, 6, Some(first)).expect("child");
        let other = table.create_child(3, 7, None).expect("other");
        let independent = table
            .bind_user(
                1,
                3,
                other.sender_pid,
                other.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                4,
                1001,
                1001,
                2,
            )
            .expect("independent bind");
        assert_eq!(child.session_generation, first.session_generation);
        assert_ne!(independent.session_generation, first.session_generation);

        // A second sign-in rebinds the parent with a fresh generation.
        let second = table
            .bind_user(
                1,
                1,
                parent.sender_pid,
                parent.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                3,
                1000,
                1000,
                1,
            )
            .expect("second bind");
        assert!(second.session_generation > first.session_generation);
        // The raw child of the earlier session loses its user fields with its
        // own PID and instance preserved; the new binding and the
        // independent session are unchanged.
        let lowered_child = table.get_valid(2).expect("child record");
        assert!(is_unauthenticated(&lowered_child));
        assert_eq!(lowered_child.sender_pid, 6);
        assert_eq!(lowered_child.sender_instance, child.sender_instance);
        assert_eq!(table.get_valid(1).expect("parent record"), second);
        assert_eq!(table.get_valid(3).expect("independent"), independent);
        assert!(is_system_service(
            &table.get_valid(0).expect("authority record")
        ));
        // A child spawned after the rebind inherits no user fields.
        let later = table
            .create_child(4, 8, Some(lowered_child))
            .expect("later child");
        assert!(is_unauthenticated(&later));
    }

    #[test]
    fn rebinding_changes_session_generation_and_never_keeps_old_generation() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        let first = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                1,
                1000,
                1000,
                1,
            )
            .expect("first bind");
        let second = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                1,
                1000,
                1000,
                1,
            )
            .expect("second bind");
        assert!(second.session_generation > first.session_generation);
        assert_eq!(first.sender_instance, second.sender_instance);
        assert_ne!(first.session_generation, second.session_generation);
    }

    #[test]
    fn removal_clears_principal_and_pid_reuse_gets_no_inherited_authority() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        let bound = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_ADMINISTRATOR,
                3,
                1001,
                1001,
                1,
            )
            .expect("bind admin");
        assert_eq!(bound.role, PRINCIPAL_ROLE_ADMINISTRATOR);

        let removed = table.remove(1).expect("removed");
        assert_eq!(removed, bound);
        assert!(table.get(1).is_none());
        assert_eq!(table.remove(1), None);

        // A future process can reuse the same PID (and the same slot), but
        // it receives a fresh instance and starts unauthenticated.
        let reused = table.create_child(1, 5, None).expect("reused");
        assert_eq!(reused.sender_pid, 5);
        assert_ne!(reused.sender_instance, target.sender_instance);
        assert_eq!(reused.principal_kind, PRINCIPAL_KIND_UNAUTHENTICATED);
        assert_eq!(reused.role, PRINCIPAL_ROLE_NONE);
        assert!(reused.validate().is_ok());
        // The old instance token cannot be bound onto the new process.
        assert_eq!(
            table.bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                1,
                1000,
                1000,
                1
            ),
            Err(PrincipalError::StaleIdentity)
        );
    }

    #[test]
    fn delivery_identity_reports_a_principal_revoked_while_queued() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        let bound = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                3,
                1000,
                1000,
                1,
            )
            .expect("bind");
        // The sender queued its message while it held the user principal.
        let send_time = table.get_valid(1).expect("send-time record");
        assert_eq!(send_time.principal_kind, PRINCIPAL_KIND_USER);
        // The authority revokes the sender before the receiver takes it.
        let revoked = table
            .revoke_user(1, 1, 5, target.sender_instance)
            .expect("revoke");
        let delivered =
            delivery_identity(&send_time, table.get_valid(1).as_ref()).expect("current identity");
        assert_eq!(delivered, revoked);
        assert!(is_unauthenticated(&delivered));
        assert_eq!(delivered.sender_pid, bound.sender_pid);
        assert_eq!(delivered.sender_instance, bound.sender_instance);
        assert_eq!(delivered.session_generation, 0);
        assert_ne!(delivered, send_time);
    }

    #[test]
    fn delivery_identity_reports_rebound_and_lowered_current_authority() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        let first = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_ADMINISTRATOR,
                3,
                1001,
                1001,
                1,
            )
            .expect("admin bind");
        let send_time = table.get_valid(1).expect("send-time record");
        // A second bind while the message is queued replaces the authority.
        let second = table
            .bind_user(
                1,
                1,
                5,
                target.sender_instance,
                PRINCIPAL_ROLE_STANDARD,
                3,
                1000,
                1000,
                2,
            )
            .expect("standard rebind");
        let delivered =
            delivery_identity(&send_time, table.get_valid(1).as_ref()).expect("current identity");
        assert_eq!(delivered, second);
        assert!(delivered.session_generation > first.session_generation);
        assert_eq!(delivered.role, PRINCIPAL_ROLE_STANDARD);
        assert_eq!(delivered.uid, 1000);
        // Closing the last authority lowers every live user before delivery.
        assert_eq!(table.revoke_all_users(), 1);
        let lowered =
            delivery_identity(&send_time, table.get_valid(1).as_ref()).expect("lowered identity");
        assert!(is_unauthenticated(&lowered));
        assert_eq!(lowered.sender_instance, target.sender_instance);
    }

    #[test]
    fn delivery_identity_fails_closed_for_dead_or_reused_senders() {
        let mut table = PrincipalTable::<16>::new();
        table.create_trusted(0, 1).expect("authority");
        let target = table.create_child(1, 5, None).expect("target");
        let send_time = table.get_valid(1).expect("send-time record");
        // A removed principal (sender torn down) cannot deliver.
        assert!(table.remove(1).is_some());
        assert_eq!(
            delivery_identity(&send_time, table.get_valid(1).as_ref()),
            Err(DeliveryIdentityError::PeerDead)
        );
        // A new process in the same slot and PID gets a new instance token.
        let reused = table.create_child(1, 5, None).expect("reused");
        assert_ne!(reused.sender_instance, target.sender_instance);
        assert_eq!(
            delivery_identity(&send_time, table.get_valid(1).as_ref()),
            Err(DeliveryIdentityError::PeerDead)
        );
        // A different PID with the old instance token is also stale.
        let mut mismatched = reused;
        mismatched.sender_pid = target.sender_pid.wrapping_add(1);
        mismatched.sender_instance = target.sender_instance;
        assert_eq!(
            delivery_identity(&send_time, Some(&mismatched)),
            Err(DeliveryIdentityError::PeerDead)
        );
        // An invalid current record fails closed.
        let mut invalid = reused;
        invalid.reserved0 = 1;
        assert_eq!(
            delivery_identity(&send_time, Some(&invalid)),
            Err(DeliveryIdentityError::PeerDead)
        );
        // A zero send-time record is never deliverable.
        assert_eq!(
            delivery_identity(&CallerIdentity::EMPTY, Some(&reused)),
            Err(DeliveryIdentityError::PeerDead)
        );
    }

    #[test]
    fn slot_lifecycle_rejects_double_install_and_out_of_range() {
        let mut table = PrincipalTable::<2>::new();
        table.create_trusted(0, 1).expect("first");
        assert_eq!(table.create_trusted(0, 2), Err(PrincipalError::SlotInUse));
        assert_eq!(
            table.create_trusted(2, 3),
            Err(PrincipalError::SlotOutOfRange)
        );
        assert_eq!(table.remove(9), None);
        assert_eq!(
            table.bind_user(1, 1, 1, 1, PRINCIPAL_ROLE_STANDARD, 1, 1, 1, 1),
            Err(PrincipalError::StaleIdentity)
        );
    }
}
