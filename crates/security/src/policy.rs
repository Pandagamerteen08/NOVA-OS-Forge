//! User, application, service and permission policy for NOVA OS.
//!
//! The module owns portable policy decisions only. It uses no allocation,
//! no `unsafe`, and no external crates. Kernel mechanics, storage enforcement
//! and service brokers remain responsible for applying these decisions.
//!
//! Sensitive application permissions are denied until an account owner (or an
//! administrator) records explicit consent. Applications cannot grant
//! permissions to themselves. Delegation can only narrow an existing grant.
//! Every grant carries an optional expiry time in caller-supplied monotonic
//! ticks. Cross-user private data is never accessible without the owner's
//! explicit shared-data grant, including for administrators.

#![allow(clippy::needless_return)]

/// Maximum number of live or historical permission grants.
pub const MAX_GRANTS: usize = 64;
/// Maximum number of elevation grants.
pub const MAX_ELEVATIONS: usize = 16;
/// Maximum number of retained audit records.
pub const MAX_AUDIT_EVENTS: usize = 64;
/// Maximum number of audit records that may be cleared or exported at once.
pub const AUDIT_EXPORT_CAP: usize = 64;

/// A local account identifier. Zero is reserved and never valid.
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

/// Account role. Owner and administrator roles are administrative; standard
/// users and guests are not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    /// Device owner. Has all administrative abilities.
    Owner,
    /// Administrator account.
    Admin,
    /// Ordinary standard user.
    Standard,
    /// Temporary guest account with a wiped home.
    Guest,
}

impl Role {
    /// Returns true for owner and administrator roles.
    pub const fn is_admin(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Returns true when the role must have temporary, wiped user data.
    pub const fn is_guest(self) -> bool {
        matches!(self, Self::Guest)
    }

    /// Stable role code shared with `nova_accounts` persistence (owner=1,
    /// admin=2, standard=3, guest=4). Zero is never a valid role code.
    pub const fn accounts_code(self) -> u8 {
        match self {
            Self::Owner => 1,
            Self::Admin => 2,
            Self::Standard => 3,
            Self::Guest => 4,
        }
    }

    /// Decodes a role code produced by [`Role::accounts_code`].
    pub const fn from_accounts_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Owner),
            2 => Some(Self::Admin),
            3 => Some(Self::Standard),
            4 => Some(Self::Guest),
            _ => None,
        }
    }

    /// Stable lowercase account-role name used by settings and diagnostics.
    pub const fn accounts_name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Standard => "standard",
            Self::Guest => "guest",
        }
    }

    /// Parses a stable lowercase account-role name.
    pub fn from_accounts_name(text: &str) -> Option<Self> {
        match text {
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "standard" => Some(Self::Standard),
            "guest" => Some(Self::Guest),
            _ => None,
        }
    }

    /// Returns true when the role may change security policy.
    pub const fn can_change_security(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Returns true when the role may manage local accounts.
    pub const fn can_manage_accounts(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

/// An authenticated local account identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    /// Account identifier.
    pub account: AccountId,
    /// Account role.
    pub role: Role,
}

impl Identity {
    /// Creates an identity for a non-zero account.
    pub const fn new(account: AccountId, role: Role) -> Self {
        Self { account, role }
    }

    /// Bridges persisted `nova_accounts` role codes into a security identity.
    /// Returns `None` for account zero or an unknown role code.
    pub fn from_accounts_role(account_raw: u32, role_code: u8) -> Option<Self> {
        Some(Self::new(
            AccountId::new(account_raw)?,
            Role::from_accounts_code(role_code)?,
        ))
    }

    /// Rejects administrative actions for standard users and guests.
    pub const fn can_administer(self) -> bool {
        self.role.is_admin()
    }

    /// Returns true when this account may own persistent user data.
    pub const fn has_persistent_data(self) -> bool {
        !self.role.is_guest()
    }
}

/// Kind of application or service principal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrincipalKind {
    /// An ordinary sandboxed application.
    Application,
    /// A trusted or optional system service.
    Service,
    /// A per-user session identity acting on behalf of an account.
    SessionUser,
}

/// Identity of a resource requester. Applications and services have an
/// owning account; a package cannot claim another user's ownership silently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Principal {
    /// Principal kind.
    pub kind: PrincipalKind,
    /// Stable application, service or session identifier (non-zero).
    pub id: u32,
    /// Owning account for user applications and session identities.
    pub owner: AccountId,
}

impl Principal {
    /// Builds a principal. Identifier zero is rejected.
    pub const fn new(kind: PrincipalKind, id: u32, owner: AccountId) -> Option<Self> {
        if id == 0 {
            None
        } else {
            Some(Self { kind, id, owner })
        }
    }

    /// Returns true for an application principal.
    pub const fn is_application(self) -> bool {
        matches!(self.kind, PrincipalKind::Application)
    }

    /// Returns true for a service principal.
    pub const fn is_service(self) -> bool {
        matches!(self.kind, PrincipalKind::Service)
    }

    /// Builds an application principal for a non-zero id and owner.
    pub const fn application(id: u32, owner: AccountId) -> Option<Self> {
        Self::new(PrincipalKind::Application, id, owner)
    }

    /// Builds a trusted/optional service principal for a non-zero id and owner.
    pub const fn service(id: u32, owner: AccountId) -> Option<Self> {
        Self::new(PrincipalKind::Service, id, owner)
    }

    /// Builds a session-user principal for a non-zero id and owner.
    pub const fn session_user(id: u32, owner: AccountId) -> Option<Self> {
        Self::new(PrincipalKind::SessionUser, id, owner)
    }
}

/// Device classes that can be brokered to applications or services.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceClass {
    /// Block storage devices. Normally kernel/storage-service only.
    Storage,
    /// Display outputs.
    Display,
    /// Keyboard, pointer and other input devices.
    Input,
    /// Audio devices.
    Audio,
    /// Network interfaces.
    Network,
    /// Camera or imaging devices.
    Camera,
    /// USB devices.
    Usb,
    /// Other devices.
    Other,
}

/// Named application or service permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission {
    /// Read files in the principal owner's own home.
    FilesReadOwn,
    /// Write files in the principal owner's own home.
    FilesWriteOwn,
    /// Read files in the shared directory or explicitly shared items.
    FilesReadShared,
    /// Write files in the shared directory or explicitly shared items.
    FilesWriteShared,
    /// Read another user's private home. This requires an explicit granted
    /// share; even administrators do not get this by role alone.
    FilesReadOtherUser,
    /// Write another user's private home. This requires an explicit grant.
    FilesWriteOtherUser,
    /// Connect to local IPC/loopback services.
    NetworkLocal,
    /// Initiate outbound Internet connections.
    NetworkInternet,
    /// Accept unsolicited inbound network connections.
    NetworkInbound,
    /// Access a classified hardware device.
    Device(DeviceClass),
    /// Render audio.
    AudioPlayback,
    /// Capture audio from an input device.
    AudioCapture,
    /// Read the clipboard.
    ClipboardRead,
    /// Write the clipboard.
    ClipboardWrite,
    /// Capture the screen.
    ScreenCapture,
    /// Read the accessibility semantic tree.
    AccessibilityRead,
    /// Request accessibility actions. Cannot bypass security prompts.
    AccessibilityControl,
    /// Start, stop or reconfigure services.
    ServiceControl,
    /// Manage accounts, roles and policy.
    AccountAdmin,
    /// Read the local audit trail.
    AuditRead,
    /// Update operating-system components.
    SystemUpdate,
}

impl Permission {
    /// Returns true for permissions that only administrators may grant.
    pub const fn admin_only(self) -> bool {
        matches!(
            self,
            Self::ServiceControl | Self::AccountAdmin | Self::SystemUpdate
        )
    }

    /// Returns true for sensitive permissions that need explicit consent.
    pub const fn sensitive(self) -> bool {
        !matches!(
            self,
            Self::FilesReadOwn | Self::FilesWriteOwn | Self::AudioPlayback
        )
    }

    /// Returns true for permissions that guests may never receive.
    pub const fn forbidden_for_guest(self) -> bool {
        matches!(
            self,
            Self::AccountAdmin
                | Self::ServiceControl
                | Self::FilesReadOtherUser
                | Self::FilesWriteOtherUser
                | Self::SystemUpdate
                | Self::NetworkInbound
        )
    }

    /// Returns true for permissions that can be granted to applications.
    pub const fn application_grantable(self) -> bool {
        !matches!(self, Self::AccountAdmin | Self::ServiceControl)
    }

    /// Returns the stable short name used in audit labels and diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::FilesReadOwn => "files.read.own",
            Self::FilesWriteOwn => "files.write.own",
            Self::FilesReadShared => "files.read.shared",
            Self::FilesWriteShared => "files.write.shared",
            Self::FilesReadOtherUser => "files.read.other-user",
            Self::FilesWriteOtherUser => "files.write.other-user",
            Self::NetworkLocal => "network.local",
            Self::NetworkInternet => "network.internet",
            Self::NetworkInbound => "network.inbound",
            Self::Device(DeviceClass::Storage) => "device.storage",
            Self::Device(DeviceClass::Display) => "device.display",
            Self::Device(DeviceClass::Input) => "device.input",
            Self::Device(DeviceClass::Audio) => "device.audio",
            Self::Device(DeviceClass::Network) => "device.network",
            Self::Device(DeviceClass::Camera) => "device.camera",
            Self::Device(DeviceClass::Usb) => "device.usb",
            Self::Device(DeviceClass::Other) => "device.other",
            Self::AudioPlayback => "audio.playback",
            Self::AudioCapture => "audio.capture",
            Self::ClipboardRead => "clipboard.read",
            Self::ClipboardWrite => "clipboard.write",
            Self::ScreenCapture => "screen.capture",
            Self::AccessibilityRead => "accessibility.read",
            Self::AccessibilityControl => "accessibility.control",
            Self::ServiceControl => "service.control",
            Self::AccountAdmin => "account.admin",
            Self::AuditRead => "audit.read",
            Self::SystemUpdate => "system.update",
        }
    }
}

/// The caller trying to grant a permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrantCaller {
    /// A local user granting access for an application or service.
    User {
        /// Authenticated user identity.
        identity: Identity,
        /// True only after the trusted prompt recorded explicit consent.
        explicit_consent: bool,
    },
    /// An application trying to grant a permission. Always rejected.
    Application(Principal),
    /// A service delegating a subset of a permission it already holds.
    Service(Principal),
}

/// Recorded permission grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Grant {
    /// Target principal.
    pub principal: Principal,
    /// Granted permission.
    pub permission: Permission,
    /// Account that recorded the grant.
    pub granted_by: AccountId,
    /// Expiry tick, or `None` for no time limit.
    pub expires_at: Option<u64>,
    /// True when this was delegated from a service grant.
    pub delegated: bool,
    /// True when the target principal is still the recorded owner.
    pub active: bool,
}

/// Explicit, time-limited administrative elevation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Elevation {
    /// Account that receives elevation.
    pub account: AccountId,
    /// Tick at which the elevation becomes invalid.
    pub expires_at: u64,
    /// Scope label code. Kept as a stable number so no free text enters audit.
    pub scope: u16,
    /// Active flag; revoked elevations are cleared.
    pub active: bool,
}

/// Actions represented in the local audit trail. There is deliberately no
/// free-text field, so passwords, keys and user file contents cannot enter it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditAction {
    PermissionGranted,
    PermissionRevoked,
    ElevationGranted,
    AccessAllowed,
    AccessDenied,
    SelfGrantDenied,
    DelegationDenied,
    GrantExpired,
    AuditExported,
}

impl AuditAction {
    /// Stable static label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PermissionGranted => "permission_granted",
            Self::PermissionRevoked => "permission_revoked",
            Self::ElevationGranted => "elevation_granted",
            Self::AccessAllowed => "access_allowed",
            Self::AccessDenied => "access_denied",
            Self::SelfGrantDenied => "self_grant_denied",
            Self::DelegationDenied => "delegation_denied",
            Self::GrantExpired => "grant_expired",
            Self::AuditExported => "audit_exported",
        }
    }
}

/// One local audit record. Only identifiers, stable labels and times are kept.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuditEvent {
    /// Monotonic event sequence within this engine, starting at one.
    pub sequence: u32,
    /// Time tick supplied by the caller.
    pub time: u64,
    /// Acting account, or `None` for an anonymous caller.
    pub actor: Option<AccountId>,
    /// Target account or principal id, zero when not applicable.
    pub target: u32,
    /// Target principal kind code: 0 none, 1 app, 2 service, 3 session.
    pub target_kind: u8,
    /// Action code.
    pub action: AuditAction,
    /// Permission bit index when the event concerns a permission, otherwise
    /// `u16::MAX`.
    pub permission_index: u16,
    /// True when the action was denied or failed.
    pub denied: bool,
}

impl AuditEvent {
    /// Returns the permission name for this event, if any.
    pub fn permission_name(&self) -> Option<&'static str> {
        if self.permission_index == u16::MAX {
            None
        } else {
            permission_by_index(self.permission_index).map(Permission::name)
        }
    }
}

/// Errors returned by the policy engine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyError {
    /// The caller is not allowed to perform this policy action.
    PermissionDenied,
    /// No matching grant exists.
    NotGranted,
    /// The matching grant is expired.
    GrantExpired,
    /// The grant table is full.
    GrantTableFull,
    /// The elevation table is full.
    ElevationTableFull,
    /// An application attempted to grant a permission to itself.
    SelfGrantDenied,
    /// A delegation asked for broader rights or a later expiry.
    DelegationNotNarrowing,
    /// Explicit user consent is required for this sensitive grant.
    ConsentRequired,
    /// A guest cannot keep persistent data or admin permissions.
    GuestRestricted,
    /// The target principal does not exist or has an invalid id/owner.
    InvalidPrincipal,
    /// The requested expiry is not valid.
    InvalidExpiry,
    /// The elevation grant is not active or has expired.
    ElevationExpired,
    /// Cross-user private access is forbidden without an explicit share.
    CrossUserDenied,
    /// The requested operation is unsupported for this principal kind.
    Unsupported,
    /// Time arithmetic overflowed.
    TimeOverflow,
}

impl PolicyError {
    /// Stable short description.
    pub const fn description(self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission denied",
            Self::NotGranted => "not granted",
            Self::GrantExpired => "grant expired",
            Self::GrantTableFull => "grant table full",
            Self::ElevationTableFull => "elevation table full",
            Self::SelfGrantDenied => "self-grant denied",
            Self::DelegationNotNarrowing => "delegation must narrow rights",
            Self::ConsentRequired => "explicit user consent required",
            Self::GuestRestricted => "guest accounts are restricted",
            Self::InvalidPrincipal => "invalid principal",
            Self::InvalidExpiry => "invalid expiry",
            Self::ElevationExpired => "elevation expired",
            Self::CrossUserDenied => "cross-user access denied",
            Self::Unsupported => "unsupported policy operation",
            Self::TimeOverflow => "time overflow",
        }
    }
}

/// Fixed index mapping for audit permission names. The order is stable.
fn permission_index(permission: Permission) -> u16 {
    match permission {
        Permission::FilesReadOwn => 0,
        Permission::FilesWriteOwn => 1,
        Permission::FilesReadShared => 2,
        Permission::FilesWriteShared => 3,
        Permission::FilesReadOtherUser => 4,
        Permission::FilesWriteOtherUser => 5,
        Permission::NetworkLocal => 6,
        Permission::NetworkInternet => 7,
        Permission::NetworkInbound => 8,
        Permission::Device(_) => 9,
        Permission::AudioPlayback => 10,
        Permission::AudioCapture => 11,
        Permission::ClipboardRead => 12,
        Permission::ClipboardWrite => 13,
        Permission::ScreenCapture => 14,
        Permission::AccessibilityRead => 15,
        Permission::AccessibilityControl => 16,
        Permission::ServiceControl => 17,
        Permission::AccountAdmin => 18,
        Permission::AuditRead => 19,
        Permission::SystemUpdate => 20,
    }
}

fn permission_by_index(index: u16) -> Option<Permission> {
    match index {
        0 => Some(Permission::FilesReadOwn),
        1 => Some(Permission::FilesWriteOwn),
        2 => Some(Permission::FilesReadShared),
        3 => Some(Permission::FilesWriteShared),
        4 => Some(Permission::FilesReadOtherUser),
        5 => Some(Permission::FilesWriteOtherUser),
        6 => Some(Permission::NetworkLocal),
        7 => Some(Permission::NetworkInternet),
        8 => Some(Permission::NetworkInbound),
        9 => Some(Permission::Device(DeviceClass::Other)),
        10 => Some(Permission::AudioPlayback),
        11 => Some(Permission::AudioCapture),
        12 => Some(Permission::ClipboardRead),
        13 => Some(Permission::ClipboardWrite),
        14 => Some(Permission::ScreenCapture),
        15 => Some(Permission::AccessibilityRead),
        16 => Some(Permission::AccessibilityControl),
        17 => Some(Permission::ServiceControl),
        18 => Some(Permission::AccountAdmin),
        19 => Some(Permission::AuditRead),
        20 => Some(Permission::SystemUpdate),
        _ => None,
    }
}

/// Return true when two principals refer to the same app/service identity.
fn same_principal(a: Principal, b: Principal) -> bool {
    a.kind == b.kind && a.id == b.id && a.owner == b.owner
}

/// Portable policy engine with fixed-size tables.
#[derive(Clone, Debug)]
pub struct PolicyEngine {
    grants: [Option<Grant>; MAX_GRANTS],
    elevations: [Option<Elevation>; MAX_ELEVATIONS],
    audit: [Option<AuditEvent>; MAX_AUDIT_EVENTS],
    audit_next: usize,
    audit_sequence: u32,
    guest_deadline: [Option<u64>; 8],
}

impl Default for PolicyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyEngine {
    /// Creates an empty policy engine.
    pub const fn new() -> Self {
        Self {
            grants: [None; MAX_GRANTS],
            elevations: [None; MAX_ELEVATIONS],
            audit: [None; MAX_AUDIT_EVENTS],
            audit_next: 0,
            audit_sequence: 1,
            guest_deadline: [None; 8],
        }
    }

    /// Sets an optional end-of-session deadline for a guest account. Guest
    /// grants always expire at or before this deadline.
    pub fn set_guest_deadline(
        &mut self,
        identity: Identity,
        deadline: u64,
    ) -> Result<(), PolicyError> {
        if !identity.role.is_guest() {
            return Err(PolicyError::Unsupported);
        }
        let index = identity.account.raw() as usize % self.guest_deadline.len();
        self.guest_deadline[index] = Some(deadline);
        Ok(())
    }

    fn guest_deadline(&self, account: AccountId) -> Option<u64> {
        self.guest_deadline[account.raw() as usize % self.guest_deadline.len()]
    }

    /// Checks whether an active grant exists. Expired grants fail closed and
    /// are audited once as an access denial.
    pub fn check(
        &mut self,
        principal: Principal,
        permission: Permission,
        now: u64,
    ) -> Result<(), PolicyError> {
        if principal.id == 0 || principal.owner.raw() == 0 {
            return Err(PolicyError::InvalidPrincipal);
        }
        let mut expired = false;
        let mut found = false;
        for grant in self.grants.iter().flatten() {
            if grant.active && grant.principal == principal && grant.permission == permission {
                found = true;
                match grant.expires_at {
                    None => return Ok(()),
                    Some(expiry) if now < expiry => return Ok(()),
                    Some(_) => expired = true,
                }
            }
        }
        if found && expired {
            self.record_audit(
                now,
                Some(principal.owner),
                principal,
                permission,
                AuditAction::AccessDenied,
                true,
            );
            Err(PolicyError::GrantExpired)
        } else if found {
            Err(PolicyError::PermissionDenied)
        } else {
            self.record_audit(
                now,
                Some(principal.owner),
                principal,
                permission,
                AuditAction::AccessDenied,
                true,
            );
            Err(PolicyError::NotGranted)
        }
    }

    /// Records an explicit grant. Applications are never allowed to call this
    /// as a grantor. Standard users may only grant their own applications or
    /// session identities, cannot grant admin-only permissions, and must pass
    /// explicit consent for sensitive permissions. Guests receive only
    /// temporary grants bounded by their session deadline.
    pub fn grant(
        &mut self,
        caller: GrantCaller,
        target: Principal,
        permission: Permission,
        expires_at: Option<u64>,
        now: u64,
    ) -> Result<(), PolicyError> {
        if target.id == 0 || target.owner.raw() == 0 {
            return Err(PolicyError::InvalidPrincipal);
        }
        let (actor, explicit_consent, is_delegation) = match caller {
            GrantCaller::Application(application) => {
                self.record_audit(
                    now,
                    Some(target.owner),
                    target,
                    permission,
                    AuditAction::SelfGrantDenied,
                    true,
                );
                if same_principal(application, target) {
                    return Err(PolicyError::SelfGrantDenied);
                }
                return Err(PolicyError::PermissionDenied);
            }
            GrantCaller::User {
                identity,
                explicit_consent,
            } => (identity, explicit_consent, false),
            GrantCaller::Service(service) => {
                if !service.is_service() {
                    return Err(PolicyError::InvalidPrincipal);
                }
                (Identity::new(service.owner, Role::Standard), false, true)
            }
        };

        if expires_at.is_some_and(|expiry| expiry <= now) {
            return Err(PolicyError::InvalidExpiry);
        }

        if !is_delegation {
            if !actor.role.can_manage_accounts()
                && (actor.account != target.owner
                    || (matches!(target.kind, PrincipalKind::Service) && permission.admin_only())
                    || permission.admin_only())
            {
                return Err(PolicyError::PermissionDenied);
            }
            if !actor.role.can_manage_accounts() && permission.sensitive() && !explicit_consent {
                return Err(PolicyError::ConsentRequired);
            }
            if actor.role.is_guest() || (target.owner == actor.account && actor.role.is_guest()) {
                let Some(deadline) = self.guest_deadline(actor.account) else {
                    return Err(PolicyError::GuestRestricted);
                };
                if permission.forbidden_for_guest() {
                    return Err(PolicyError::GuestRestricted);
                }
                if expires_at.is_none_or(|expiry| expiry > deadline) {
                    return Err(PolicyError::GuestRestricted);
                }
            }
            if target.kind == PrincipalKind::Application && !permission.application_grantable() {
                return Err(PolicyError::PermissionDenied);
            }
        } else {
            // Service delegation must already hold the permission and can only
            // pass an equal or earlier expiry.
            let service_principal = match caller {
                GrantCaller::Service(principal) => principal,
                _ => return Err(PolicyError::Unsupported),
            };
            let source = self.find_active_grant(service_principal, permission, now)?;
            let source_expiry = source.expires_at;
            if let Some(requested) = expires_at {
                if let Some(limit) = source_expiry
                    && requested > limit
                {
                    self.record_audit(
                        now,
                        Some(actor.account),
                        target,
                        permission,
                        AuditAction::DelegationDenied,
                        true,
                    );
                    return Err(PolicyError::DelegationNotNarrowing);
                }
            } else if source_expiry.is_some() {
                self.record_audit(
                    now,
                    Some(actor.account),
                    target,
                    permission,
                    AuditAction::DelegationDenied,
                    true,
                );
                return Err(PolicyError::DelegationNotNarrowing);
            }
            if target.owner == service_principal.owner && permission.admin_only() {
                return Err(PolicyError::PermissionDenied);
            }
        }

        // Replace an existing grant for the same principal and permission.
        if let Some(existing) = self
            .grants
            .iter_mut()
            .flatten()
            .find(|grant| grant.principal == target && grant.permission == permission)
        {
            existing.granted_by = actor.account;
            existing.expires_at = expires_at;
            existing.delegated = is_delegation;
            existing.active = true;
            self.record_audit(
                now,
                Some(actor.account),
                target,
                permission,
                AuditAction::PermissionGranted,
                false,
            );
            return Ok(());
        }

        let Some(slot) = self.grants.iter_mut().find(|slot| slot.is_none()) else {
            return Err(PolicyError::GrantTableFull);
        };
        *slot = Some(Grant {
            principal: target,
            permission,
            granted_by: actor.account,
            expires_at,
            delegated: is_delegation,
            active: true,
        });
        self.record_audit(
            now,
            Some(actor.account),
            target,
            permission,
            AuditAction::PermissionGranted,
            false,
        );
        Ok(())
    }

    fn find_active_grant(
        &mut self,
        principal: Principal,
        permission: Permission,
        now: u64,
    ) -> Result<Grant, PolicyError> {
        let mut expired = false;
        for grant in self.grants.iter().flatten() {
            if grant.active && grant.principal == principal && grant.permission == permission {
                match grant.expires_at {
                    None => return Ok(*grant),
                    Some(expiry) if now < expiry => return Ok(*grant),
                    Some(_) => expired = true,
                }
            }
        }
        if expired {
            Err(PolicyError::GrantExpired)
        } else {
            Err(PolicyError::NotGranted)
        }
    }

    /// Revokes one permission from a principal. Only an owner/administrator or
    /// the target's owning account may revoke.
    pub fn revoke(
        &mut self,
        caller: Identity,
        target: Principal,
        permission: Permission,
        now: u64,
    ) -> Result<(), PolicyError> {
        if target.id == 0 || target.owner.raw() == 0 {
            return Err(PolicyError::InvalidPrincipal);
        }
        if !caller.role.can_manage_accounts()
            && !(caller.account == target.owner && !caller.role.is_guest())
        {
            return Err(PolicyError::PermissionDenied);
        }
        let mut removed = false;
        for grant in self.grants.iter_mut().flatten() {
            if grant.principal == target && grant.permission == permission && grant.active {
                grant.active = false;
                removed = true;
            }
        }
        if removed {
            self.record_audit(
                now,
                Some(caller.account),
                target,
                permission,
                AuditAction::PermissionRevoked,
                false,
            );
            Ok(())
        } else {
            Err(PolicyError::NotGranted)
        }
    }

    /// Grants explicit administrative elevation to an account. The caller must
    /// already be an administrator or owner; the elevation expires and never
    /// changes the account's persistent role.
    pub fn elevate(
        &mut self,
        caller: Identity,
        target: AccountId,
        duration_ticks: u64,
        scope: u16,
        now: u64,
    ) -> Result<Elevation, PolicyError> {
        if target.raw() == 0 || duration_ticks == 0 {
            return Err(PolicyError::InvalidExpiry);
        }
        if !caller.role.can_manage_accounts() {
            return Err(PolicyError::PermissionDenied);
        }
        let expires_at = now
            .checked_add(duration_ticks)
            .ok_or(PolicyError::TimeOverflow)?;
        let mut result = None;
        for elevation in self.elevations.iter_mut().flatten() {
            if elevation.account == target && elevation.scope == scope && elevation.active {
                elevation.expires_at = expires_at;
                result = Some(*elevation);
                break;
            }
        }
        if result.is_none() {
            let Some(slot) = self.elevations.iter_mut().find(|slot| slot.is_none()) else {
                return Err(PolicyError::ElevationTableFull);
            };
            let elevation = Elevation {
                account: target,
                expires_at,
                scope,
                active: true,
            };
            *slot = Some(elevation);
            result = Some(elevation);
        }
        let elevation = result.expect("elevation updated or inserted");
        self.record_audit_event(AuditEvent {
            sequence: self.audit_sequence,
            time: now,
            actor: Some(caller.account),
            target: target.raw(),
            target_kind: 0,
            action: AuditAction::ElevationGranted,
            permission_index: u16::MAX,
            denied: false,
        });
        Ok(elevation)
    }

    /// Checks whether an account may perform an administrative action at
    /// `now`, either through its role or through an explicit unexpired
    /// elevation for `scope`.
    pub fn admin_action_allowed(&self, identity: Identity, scope: u16, now: u64) -> bool {
        if !identity.role.can_manage_accounts() && !identity.role.is_admin() {
            // Standard accounts require an explicit elevation record.
            for elevation in self.elevations.iter().flatten() {
                if elevation.active
                    && elevation.account == identity.account
                    && elevation.scope == scope
                    && now < elevation.expires_at
                {
                    return true;
                }
            }
            return false;
        }
        true
    }

    /// Returns true when an application/service principal may read a file.
    /// Sibling users' private homes are never readable without an explicit
    /// shared grant, and no global administrator bypass exists.
    pub fn can_access_private_file(
        &mut self,
        principal: Principal,
        file_owner: AccountId,
        write: bool,
        now: u64,
    ) -> Result<(), PolicyError> {
        if principal.id == 0 || principal.owner.raw() == 0 || file_owner.raw() == 0 {
            return Err(PolicyError::InvalidPrincipal);
        }
        if principal.owner != file_owner || principal.kind != PrincipalKind::SessionUser {
            if principal.owner != file_owner {
                self.record_audit(
                    now,
                    Some(principal.owner),
                    principal,
                    if write {
                        Permission::FilesWriteOwn
                    } else {
                        Permission::FilesReadOwn
                    },
                    AuditAction::AccessDenied,
                    true,
                );
                return Err(PolicyError::CrossUserDenied);
            }
            return self.check(
                principal,
                if write {
                    Permission::FilesWriteOwn
                } else {
                    Permission::FilesReadOwn
                },
                now,
            );
        }
        // Session users may access their own home directly.
        Ok(())
    }

    /// Returns a bounded slice-like iterator over active grants for display in
    /// Settings. Inactive grants are skipped.
    pub fn active_grant(&self, index: usize) -> Option<Grant> {
        self.grants
            .get(index)
            .and_then(|slot| *slot)
            .filter(|grant| grant.active)
    }

    /// Returns the number of grant slots, including inactive history.
    pub const fn grant_capacity(&self) -> usize {
        MAX_GRANTS
    }

    /// Returns recent audit records from oldest to newest. At most
    /// `min(len, MAX_AUDIT_EVENTS)` records are returned.
    pub fn audit_event(&self, index: usize) -> Option<AuditEvent> {
        let mut selected: Option<AuditEvent> = None;
        let mut remaining = index;
        loop {
            let mut next: Option<AuditEvent> = None;
            for event in self.audit.iter().flatten() {
                if selected.is_none_or(|current| event.sequence > current.sequence)
                    && next.is_none_or(|candidate| event.sequence < candidate.sequence)
                {
                    next = Some(*event);
                }
            }
            let candidate = next?;
            if remaining == 0 {
                return Some(candidate);
            }
            remaining -= 1;
            selected = Some(candidate);
        }
    }

    /// Copies all retained audit records in chronological order into `out`.
    /// Returns the number copied. No secrets can exist in these records.
    pub fn export_audit(&self, out: &mut [AuditEvent]) -> usize {
        let mut copied = 0usize;
        while copied < out.len() && copied < AUDIT_EXPORT_CAP {
            let Some(event) = self.audit_event(copied) else {
                break;
            };
            out[copied] = event;
            copied += 1;
        }
        copied
    }

    /// Encodes one audit event in a fixed binary form that contains only
    /// numeric fields and enum codes. Never includes raw secret bytes.
    pub fn encode_audit(event: &AuditEvent, out: &mut [u8]) -> Result<usize, PolicyError> {
        const LEN: usize = 40;
        if out.len() < LEN {
            return Err(PolicyError::Unsupported);
        }
        out[..LEN].fill(0);
        out[0..4].copy_from_slice(&event.sequence.to_le_bytes());
        out[4..8].copy_from_slice(&(event.time as u32).to_le_bytes());
        // The full 64-bit time is stored at bytes 8..16.
        out[8..16].copy_from_slice(&event.time.to_le_bytes());
        out[16..20].copy_from_slice(&event.actor.map_or(0, |a| a.raw()).to_le_bytes());
        out[20..24].copy_from_slice(&event.target.to_le_bytes());
        out[24] = event.target_kind;
        out[25] = match event.action {
            AuditAction::PermissionGranted => 1,
            AuditAction::PermissionRevoked => 2,
            AuditAction::ElevationGranted => 3,
            AuditAction::AccessAllowed => 4,
            AuditAction::AccessDenied => 5,
            AuditAction::SelfGrantDenied => 6,
            AuditAction::DelegationDenied => 7,
            AuditAction::GrantExpired => 8,
            AuditAction::AuditExported => 9,
        };
        out[26] = u8::from(event.denied);
        out[28..30].copy_from_slice(&event.permission_index.to_le_bytes());
        Ok(LEN)
    }

    fn record_audit(
        &mut self,
        time: u64,
        actor: Option<AccountId>,
        target: Principal,
        permission: Permission,
        action: AuditAction,
        denied: bool,
    ) {
        let target_kind = match target.kind {
            PrincipalKind::Application => 1,
            PrincipalKind::Service => 2,
            PrincipalKind::SessionUser => 3,
        };
        let event = AuditEvent {
            sequence: self.audit_sequence,
            time,
            actor,
            target: target.id,
            target_kind,
            action,
            permission_index: permission_index(permission),
            denied,
        };
        self.record_audit_event(event);
    }

    fn record_audit_event(&mut self, event: AuditEvent) {
        let index = self.audit_next % MAX_AUDIT_EVENTS;
        self.audit[index] = Some(event);
        self.audit_next = (index + 1) % MAX_AUDIT_EVENTS;
        self.audit_sequence = self.audit_sequence.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn account(raw: u32) -> AccountId {
        AccountId::new(raw).unwrap()
    }

    fn user(raw: u32, role: Role) -> Identity {
        Identity::new(account(raw), role)
    }

    fn make_app(owner: AccountId, id: u32) -> Principal {
        Principal::new(PrincipalKind::Application, id, owner).unwrap()
    }

    fn service(owner: AccountId, id: u32) -> Principal {
        Principal::new(PrincipalKind::Service, id, owner).unwrap()
    }

    #[test]
    fn account_and_principal_validation() {
        assert_eq!(AccountId::new(0), None);
        assert_eq!(account(7).raw(), 7);
        assert_eq!(
            Principal::new(PrincipalKind::Application, 0, account(1)),
            None
        );
        assert_eq!(
            Principal::new(PrincipalKind::Service, 3, account(1))
                .unwrap()
                .kind,
            PrincipalKind::Service
        );
        assert!(Role::Owner.is_admin());
        assert!(Role::Admin.is_admin());
        assert!(!Role::Standard.is_admin());
        assert!(!Role::Guest.is_admin());
        assert!(Role::Guest.is_guest());
    }

    #[test]
    fn sensitive_access_is_denied_by_default() {
        let mut engine = PolicyEngine::new();
        let alice = account(1);
        let application = make_app(alice, 10);
        assert_eq!(
            engine.check(application, Permission::NetworkInternet, 5),
            Err(PolicyError::NotGranted)
        );
        assert_eq!(
            engine.check(application, Permission::AudioCapture, 5),
            Err(PolicyError::NotGranted)
        );
    }

    #[test]
    fn application_self_grant_is_always_denied() {
        let mut engine = PolicyEngine::new();
        let alice = account(1);
        let application = make_app(alice, 10);
        assert_eq!(
            engine.grant(
                GrantCaller::Application(application),
                application,
                Permission::AudioPlayback,
                None,
                1
            ),
            Err(PolicyError::SelfGrantDenied)
        );
        assert_eq!(
            engine.check(application, Permission::AudioPlayback, 1),
            Err(PolicyError::NotGranted)
        );
        let event = engine.export_audit(&mut []);
        assert_eq!(event, 0);
        assert_eq!(
            engine.audit_event(0).unwrap().action,
            AuditAction::SelfGrantDenied
        );
    }

    #[test]
    fn user_explicit_consent_grants_and_revokes() {
        let mut engine = PolicyEngine::new();
        let alice = user(1, Role::Standard);
        let application = make_app(account(1), 10);
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: alice,
                    explicit_consent: false
                },
                application,
                Permission::AudioCapture,
                None,
                1
            ),
            Err(PolicyError::ConsentRequired)
        );
        engine
            .grant(
                GrantCaller::User {
                    identity: alice,
                    explicit_consent: true,
                },
                application,
                Permission::AudioCapture,
                Some(50),
                1,
            )
            .unwrap();
        assert_eq!(
            engine.check(application, Permission::AudioCapture, 49),
            Ok(())
        );
        assert_eq!(
            engine.check(application, Permission::AudioCapture, 50),
            Err(PolicyError::GrantExpired)
        );
        engine
            .revoke(alice, application, Permission::AudioCapture, 2)
            .unwrap();
        assert_eq!(
            engine.check(application, Permission::AudioCapture, 2),
            Err(PolicyError::NotGranted)
        );
    }

    #[test]
    fn standard_user_cannot_grant_admin_or_other_users() {
        let mut engine = PolicyEngine::new();
        let alice = user(1, Role::Standard);
        let bob_app = make_app(account(2), 20);
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: alice,
                    explicit_consent: true
                },
                bob_app,
                Permission::FilesReadOwn,
                None,
                1
            ),
            Err(PolicyError::PermissionDenied)
        );
        let own_app = make_app(account(1), 11);
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: alice,
                    explicit_consent: true
                },
                own_app,
                Permission::ServiceControl,
                None,
                1
            ),
            Err(PolicyError::PermissionDenied)
        );
    }

    #[test]
    fn admin_can_grant_own_app_and_guest_is_bounded() {
        let mut engine = PolicyEngine::new();
        let admin = user(1, Role::Admin);
        let application = make_app(account(1), 10);
        engine
            .grant(
                GrantCaller::User {
                    identity: admin,
                    explicit_consent: true,
                },
                application,
                Permission::NetworkInternet,
                None,
                1,
            )
            .unwrap();
        assert_eq!(
            engine.check(application, Permission::NetworkInternet, 100),
            Ok(())
        );

        let guest = user(9, Role::Guest);
        engine.set_guest_deadline(guest, 30).unwrap();
        let guest_app = make_app(account(9), 90);
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: guest,
                    explicit_consent: true
                },
                guest_app,
                Permission::AudioPlayback,
                None,
                1
            ),
            Err(PolicyError::GuestRestricted)
        );
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: guest,
                    explicit_consent: true
                },
                guest_app,
                Permission::NetworkInternet,
                Some(31),
                1
            ),
            Err(PolicyError::GuestRestricted)
        );
        engine
            .grant(
                GrantCaller::User {
                    identity: guest,
                    explicit_consent: true,
                },
                guest_app,
                Permission::NetworkInternet,
                Some(30),
                1,
            )
            .unwrap();
        assert_eq!(
            engine.check(guest_app, Permission::NetworkInternet, 29),
            Ok(())
        );
        assert_eq!(
            engine.check(guest_app, Permission::NetworkInternet, 30),
            Err(PolicyError::GrantExpired)
        );
        assert!(!guest.has_persistent_data());
    }

    #[test]
    fn service_delegation_must_hold_and_narrow_rights() {
        let mut engine = PolicyEngine::new();
        let admin = user(1, Role::Owner);
        let svc = service(account(1), 5);
        let application = make_app(account(1), 10);
        engine
            .grant(
                GrantCaller::User {
                    identity: admin,
                    explicit_consent: true,
                },
                svc,
                Permission::NetworkInternet,
                Some(100),
                1,
            )
            .unwrap();
        // Delegating without an expiry is broader than the time-limited source.
        assert_eq!(
            engine.grant(
                GrantCaller::Service(svc),
                application,
                Permission::NetworkInternet,
                None,
                2
            ),
            Err(PolicyError::DelegationNotNarrowing)
        );
        // Delegating to a later expiry is broader.
        assert_eq!(
            engine.grant(
                GrantCaller::Service(svc),
                application,
                Permission::NetworkInternet,
                Some(101),
                2
            ),
            Err(PolicyError::DelegationNotNarrowing)
        );
        // A service cannot delegate a permission it does not hold.
        assert_eq!(
            engine.grant(
                GrantCaller::Service(svc),
                application,
                Permission::AudioCapture,
                Some(10),
                2
            ),
            Err(PolicyError::NotGranted)
        );
        engine
            .grant(
                GrantCaller::Service(svc),
                application,
                Permission::NetworkInternet,
                Some(50),
                2,
            )
            .unwrap();
        assert_eq!(
            engine.check(application, Permission::NetworkInternet, 49),
            Ok(())
        );
    }

    #[test]
    fn elevation_is_explicit_time_limited_and_admin_checked() {
        let mut engine = PolicyEngine::new();
        let owner = user(1, Role::Owner);
        let standard = user(2, Role::Standard);
        assert!(!engine.admin_action_allowed(standard, 7, 10));
        let elevation = engine.elevate(owner, standard.account, 50, 7, 10).unwrap();
        assert_eq!(elevation.expires_at, 60);
        assert!(engine.admin_action_allowed(standard, 7, 59));
        assert!(!engine.admin_action_allowed(standard, 7, 60));
        assert!(!engine.admin_action_allowed(standard, 8, 20));
        assert_eq!(
            engine.elevate(standard, standard.account, 10, 7, 10),
            Err(PolicyError::PermissionDenied)
        );
    }

    #[test]
    fn cross_user_private_files_are_isolated() {
        let mut engine = PolicyEngine::new();
        let alice = account(1);
        let bob = account(2);
        let alice_user = Principal::new(PrincipalKind::SessionUser, 1, alice).unwrap();
        let bob_app = make_app(bob, 30);
        let admin_app = make_app(account(9), 90);
        assert_eq!(
            engine.can_access_private_file(alice_user, alice, false, 1),
            Ok(())
        );
        assert_eq!(
            engine.can_access_private_file(bob_app, alice, false, 1),
            Err(PolicyError::CrossUserDenied)
        );
        assert_eq!(
            engine.can_access_private_file(admin_app, alice, true, 1),
            Err(PolicyError::CrossUserDenied)
        );
        assert_eq!(
            engine.can_access_private_file(make_app(alice, 10), alice, false, 1),
            Err(PolicyError::NotGranted)
        );
    }

    #[test]
    fn grant_table_is_bounded_and_audit_wraps() {
        let mut engine = PolicyEngine::new();
        let admin = user(1, Role::Owner);
        for index in 0..MAX_GRANTS {
            engine
                .grant(
                    GrantCaller::User {
                        identity: admin,
                        explicit_consent: true,
                    },
                    make_app(account(1), (index + 1) as u32),
                    Permission::AudioPlayback,
                    None,
                    1,
                )
                .unwrap();
        }
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: admin,
                    explicit_consent: true,
                },
                make_app(account(1), 999),
                Permission::AudioPlayback,
                None,
                1
            ),
            Err(PolicyError::GrantTableFull)
        );
        for index in 0..(MAX_AUDIT_EVENTS + 3) {
            let _ = engine.check(
                make_app(account(1), 10),
                Permission::AudioCapture,
                index as u64,
            );
        }
        let mut out = [AuditEvent {
            sequence: 0,
            time: 0,
            actor: None,
            target: 0,
            target_kind: 0,
            action: AuditAction::AccessDenied,
            permission_index: u16::MAX,
            denied: false,
        }; 64];
        let copied = engine.export_audit(&mut out);
        assert_eq!(copied, MAX_AUDIT_EVENTS);
        assert_eq!(engine.active_grant(0).unwrap().principal.id, 1);
    }

    #[test]
    fn audit_contains_no_secret_text() {
        let mut engine = PolicyEngine::new();
        let caller = GrantCaller::User {
            identity: user(1, Role::Admin),
            explicit_consent: true,
        };
        engine
            .grant(
                caller,
                make_app(account(1), 8),
                Permission::NetworkInternet,
                None,
                5,
            )
            .unwrap();
        let event = engine.audit_event(0).unwrap();
        let mut bytes = [0u8; 40];
        let len = PolicyEngine::encode_audit(&event, &mut bytes).unwrap();
        assert_eq!(len, 40);
        let text = std::str::from_utf8(&bytes).unwrap_or("");
        assert!(!text.contains("network.internet"));
        assert!(!text.contains("secret"));
        assert!(event.permission_name().is_some());
        let mut combined: Vec<u8> = Vec::new();
        combined.extend_from_slice(&bytes);
        assert!(!combined.windows(6).any(|window| window == b"secret"));
    }

    #[test]
    fn error_descriptions_are_non_empty() {
        let errors = [
            PolicyError::PermissionDenied,
            PolicyError::NotGranted,
            PolicyError::GrantExpired,
            PolicyError::GrantTableFull,
            PolicyError::ElevationTableFull,
            PolicyError::SelfGrantDenied,
            PolicyError::DelegationNotNarrowing,
            PolicyError::ConsentRequired,
            PolicyError::GuestRestricted,
            PolicyError::InvalidPrincipal,
            PolicyError::InvalidExpiry,
            PolicyError::ElevationExpired,
            PolicyError::CrossUserDenied,
            PolicyError::Unsupported,
            PolicyError::TimeOverflow,
        ];
        for error in errors {
            assert!(!error.description().is_empty());
        }
    }

    #[test]
    fn permission_names_are_distinct_and_stable_count() {
        let permissions = [
            Permission::FilesReadOwn,
            Permission::FilesWriteOwn,
            Permission::FilesReadShared,
            Permission::FilesWriteShared,
            Permission::FilesReadOtherUser,
            Permission::FilesWriteOtherUser,
            Permission::NetworkLocal,
            Permission::NetworkInternet,
            Permission::NetworkInbound,
            Permission::Device(DeviceClass::Audio),
            Permission::AudioPlayback,
            Permission::AudioCapture,
            Permission::ClipboardRead,
            Permission::ClipboardWrite,
            Permission::ScreenCapture,
            Permission::AccessibilityRead,
            Permission::AccessibilityControl,
            Permission::ServiceControl,
            Permission::AccountAdmin,
            Permission::AuditRead,
            Permission::SystemUpdate,
        ];
        for (index, permission) in permissions.iter().enumerate() {
            assert!(!permission.name().is_empty());
            assert!(permission_index(*permission) <= 20);
            for other in &permissions[index + 1..] {
                assert_ne!(permission.name(), other.name());
            }
        }
        assert!(Permission::ServiceControl.admin_only());
        assert!(Permission::AudioCapture.sensitive());
        assert!(Permission::NetworkInbound.forbidden_for_guest());
    }

    #[test]
    fn accounts_role_bridge_is_stable_and_rejects_invalid_codes() {
        let roles = [Role::Owner, Role::Admin, Role::Standard, Role::Guest];
        let names = ["owner", "admin", "standard", "guest"];
        for (index, role) in roles.iter().enumerate() {
            let code = role.accounts_code();
            assert_eq!(usize::from(code), index + 1);
            assert_eq!(Role::from_accounts_code(code), Some(*role));
            assert_eq!(role.accounts_name(), names[index]);
            assert_eq!(Role::from_accounts_name(names[index]), Some(*role));
        }
        assert_eq!(Role::from_accounts_code(0), None);
        assert_eq!(Role::from_accounts_code(5), None);
        assert_eq!(Role::from_accounts_name("Owner"), None);
        assert_eq!(Role::from_accounts_name(""), None);
        let identity = Identity::from_accounts_role(7, 3).unwrap();
        assert_eq!(identity, Identity::new(account(7), Role::Standard));
        assert_eq!(Identity::from_accounts_role(0, 1), None);
        assert_eq!(Identity::from_accounts_role(7, 0), None);
        assert_eq!(Identity::from_accounts_role(7, 9), None);
        let owner = account(1);
        assert_eq!(
            Principal::application(11, owner).unwrap().kind,
            PrincipalKind::Application
        );
        assert_eq!(
            Principal::service(12, owner).unwrap().kind,
            PrincipalKind::Service
        );
        assert_eq!(
            Principal::session_user(13, owner).unwrap().kind,
            PrincipalKind::SessionUser
        );
        assert_eq!(Principal::service(0, owner), None);
    }

    #[test]
    fn application_and_service_permissions_do_not_cross_apply() {
        let mut engine = PolicyEngine::new();
        let alice = account(1);
        let standard = user(1, Role::Standard);
        let owner = user(1, Role::Owner);
        let app = Principal::application(10, alice).unwrap();
        let service_principal = Principal::service(20, alice).unwrap();

        // Applications can never self-grant or grant to another principal.
        assert_eq!(
            engine.grant(
                GrantCaller::Application(app),
                app,
                Permission::NetworkInternet,
                None,
                1
            ),
            Err(PolicyError::SelfGrantDenied)
        );
        assert_eq!(
            engine.grant(
                GrantCaller::Application(app),
                service_principal,
                Permission::NetworkInternet,
                None,
                1
            ),
            Err(PolicyError::PermissionDenied)
        );

        // Sensitive network access requires explicit consent for a standard user.
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: standard,
                    explicit_consent: false
                },
                app,
                Permission::NetworkInternet,
                None,
                2
            ),
            Err(PolicyError::ConsentRequired)
        );
        engine
            .grant(
                GrantCaller::User {
                    identity: standard,
                    explicit_consent: true,
                },
                app,
                Permission::NetworkInternet,
                None,
                3,
            )
            .unwrap();
        assert_eq!(engine.check(app, Permission::NetworkInternet, 4), Ok(()));
        // The service does not inherit the application's grant.
        assert_eq!(
            engine.check(service_principal, Permission::NetworkInternet, 4),
            Err(PolicyError::NotGranted)
        );

        // ServiceControl is never grantable to an application, even by the owner.
        assert_eq!(
            engine.grant(
                GrantCaller::User {
                    identity: owner,
                    explicit_consent: true,
                },
                app,
                Permission::ServiceControl,
                None,
                5
            ),
            Err(PolicyError::PermissionDenied)
        );
        assert_eq!(
            engine.check(app, Permission::ServiceControl, 5),
            Err(PolicyError::NotGranted)
        );

        // A separate service grant does not authorize the application.
        engine
            .grant(
                GrantCaller::User {
                    identity: standard,
                    explicit_consent: true,
                },
                service_principal,
                Permission::NetworkInternet,
                Some(100),
                6,
            )
            .unwrap();
        engine
            .revoke(standard, app, Permission::NetworkInternet, 7)
            .unwrap();
        assert_eq!(
            engine.check(app, Permission::NetworkInternet, 8),
            Err(PolicyError::NotGranted)
        );
        assert_eq!(
            engine.check(service_principal, Permission::NetworkInternet, 8),
            Ok(())
        );
        assert_eq!(
            engine.check(service_principal, Permission::NetworkInternet, 100),
            Err(PolicyError::GrantExpired)
        );
    }

    #[test]
    fn service_delegation_cannot_widen_expiry_or_escalate() {
        let mut engine = PolicyEngine::new();
        let alice = account(1);
        let standard = user(1, Role::Standard);
        let app = Principal::application(10, alice).unwrap();
        let service_principal = Principal::service(20, alice).unwrap();
        let caller = GrantCaller::User {
            identity: standard,
            explicit_consent: true,
        };
        // Grant the service a bounded network permission.
        engine
            .grant(
                caller,
                service_principal,
                Permission::NetworkInternet,
                Some(100),
                1,
            )
            .unwrap();
        // A service can delegate the permission with an equal or earlier expiry.
        engine
            .grant(
                GrantCaller::Service(service_principal),
                app,
                Permission::NetworkInternet,
                Some(50),
                2,
            )
            .unwrap();
        assert_eq!(engine.check(app, Permission::NetworkInternet, 40), Ok(()));
        assert_eq!(
            engine.check(app, Permission::NetworkInternet, 50),
            Err(PolicyError::GrantExpired)
        );
        // A later expiry or unlimited delegation would widen the source grant.
        assert_eq!(
            engine.grant(
                GrantCaller::Service(service_principal),
                app,
                Permission::NetworkInternet,
                Some(101),
                3
            ),
            Err(PolicyError::DelegationNotNarrowing)
        );
        assert_eq!(
            engine.grant(
                GrantCaller::Service(service_principal),
                app,
                Permission::NetworkInternet,
                None,
                3
            ),
            Err(PolicyError::DelegationNotNarrowing)
        );
        // A service cannot delegate a permission it does not hold, including
        // administrative service control.
        assert_eq!(
            engine.grant(
                GrantCaller::Service(service_principal),
                app,
                Permission::ServiceControl,
                None,
                4
            ),
            Err(PolicyError::NotGranted)
        );
        // Revoking the service's source grant does not promote the app.
        engine
            .revoke(standard, service_principal, Permission::NetworkInternet, 5)
            .unwrap();
        assert_eq!(
            engine.check(service_principal, Permission::NetworkInternet, 6),
            Err(PolicyError::NotGranted)
        );
        assert_eq!(engine.check(app, Permission::NetworkInternet, 6), Ok(()));
    }
}
