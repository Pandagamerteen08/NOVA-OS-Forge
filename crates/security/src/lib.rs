//! Generation-tagged capability handles and per-process handle tables.
//!
//! The kernel owns the objects that capabilities name. This crate owns the
//! portable policy: object types, the rights mask for each type, opaque
//! generation-tagged handle values, and the fixed-capacity table that maps a
//! handle to one live capability. Closing a handle increments the slot
//! generation on reuse, so an old handle value becomes stale.
//!
//! The module is `no_std`, allocates nothing and uses no `unsafe`.

#![no_std]

pub mod policy;
pub mod principal;

/// Meaning of the object named by a capability handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectType {
    /// A synchronous IPC endpoint.
    Endpoint,
    /// A one-shot reply capability for one pending request.
    Reply,
    /// A storage block-device capability.
    BlockDevice,
    /// A kernel-granted service supervisor control capability.
    ServiceControl,
    /// A bounded kernel-owned graphics shared surface.
    SharedSurface,
    /// A kernel audio-device capability granted to the trusted audio service.
    AudioDevice,
    /// A kernel network-device capability granted to the trusted network service.
    NetworkDevice,
    /// Kernel-only authority to bind verified user principals to processes.
    IdentityAuthority,
}

impl ObjectType {
    /// Returns the complete set of rights that this object type may carry.
    pub const fn allowed_rights(self) -> Rights {
        match self {
            Self::Endpoint => Rights::SEND
                .union(Rights::RECEIVE)
                .union(Rights::CALL)
                .union(Rights::TRANSFER),
            Self::Reply => Rights::REPLY,
            Self::BlockDevice => Rights::BLOCK_READ
                .union(Rights::BLOCK_INFO)
                .union(Rights::BLOCK_WRITE),
            Self::ServiceControl => Rights::SERVICE_START,
            Self::SharedSurface => Rights::SURFACE_MAP
                .union(Rights::SURFACE_READ)
                .union(Rights::SURFACE_WRITE)
                .union(Rights::TRANSFER),
            Self::AudioDevice => Rights::AUDIO_CONTROL,
            Self::NetworkDevice => Rights::NETWORK_CONTROL,
            Self::IdentityAuthority => Rights::IDENTITY_BIND,
        }
    }

    /// Returns true only for an object type that may be transferred between
    /// processes.
    ///
    /// Only endpoints and bounded graphics shared surfaces may be transferred
    /// to another process. Reply handles are tied to one caller, block-device
    /// access belongs only to the trusted storage service, and supervisor
    /// control is granted only by the kernel.
    pub const fn is_transferable(self) -> bool {
        matches!(self, Self::Endpoint | Self::SharedSurface)
    }
}

/// A checked rights mask.
///
/// Every capability has a non-empty rights mask that is valid for its object
/// type. Operations request a required mask; a capability grants the operation
/// only when it contains every requested right.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rights(u32);

impl Rights {
    /// The empty rights mask.
    pub const NONE: Self = Self(0);
    /// Send a one-way message to an endpoint.
    pub const SEND: Self = Self(1 << 0);
    /// Receive a message from an endpoint.
    pub const RECEIVE: Self = Self(1 << 1);
    /// Send a request and wait for its reply.
    pub const CALL: Self = Self(1 << 2);
    /// Reply once through a one-shot reply handle.
    pub const REPLY: Self = Self(1 << 3);
    /// Transfer a handle with a subset of its rights.
    pub const TRANSFER: Self = Self(1 << 4);
    /// Read one block through a block-device capability.
    pub const BLOCK_READ: Self = Self(1 << 5);
    /// Query block-device metadata through a capability.
    pub const BLOCK_INFO: Self = Self(1 << 7);
    /// Map a bounded graphics shared surface into the caller address space.
    pub const SURFACE_MAP: Self = Self(1 << 8);
    /// Read pixels from a mapped graphics shared surface.
    pub const SURFACE_READ: Self = Self(1 << 9);
    /// Write pixels through a mapped graphics shared surface.
    pub const SURFACE_WRITE: Self = Self(1 << 10);
    /// Write or flush blocks through a block-device capability.
    pub const BLOCK_WRITE: Self = Self(1 << 11);
    /// Control the kernel audio device through the trusted audio service.
    pub const AUDIO_CONTROL: Self = Self(1 << 12);
    /// Control the kernel network device through the trusted network service.
    pub const NETWORK_CONTROL: Self = Self(1 << 13);
    /// Bind a verified local account principal to one live process instance.
    pub const IDENTITY_BIND: Self = Self(1 << 14);

    // Keep the service bit stable and separate from the storage bits above.
    /// Start and supervise a kernel-registered service.
    pub const SERVICE_START: Self = Self(1 << 6);

    /// Creates a rights mask from raw bit values.
    ///
    /// Unknown bits are preserved so the object-type validity check rejects
    /// them instead of silently discarding caller input.
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Returns the raw bit values.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Combines two rights masks.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns the intersection of two rights masks.
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Returns true when no right bit is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns true when this mask contains every bit of `required`.
    pub const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }

    /// Returns true when every bit of this mask is present in `other`.
    pub const fn is_subset_of(self, other: Self) -> bool {
        self.0 & !other.0 == 0
    }

    /// Returns true when this mask is non-empty and valid for `object_type`.
    pub const fn is_valid_for(self, object_type: ObjectType) -> bool {
        !self.is_empty() && self.is_subset_of(object_type.allowed_rights())
    }
}

/// An opaque generation-tagged handle.
///
/// Bits 0..16 store the one-based slot index. Bits 16..64 store the non-zero
/// generation of that slot. Handles are only meaningful in the process whose
/// handle table issued them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handle(u64);

impl Handle {
    /// Low 16 bits carry the one-based slot index.
    const INDEX_MASK: u64 = 0xffff;
    /// High 48 bits carry the non-zero generation.
    const GENERATION_MASK: u64 = (1u64 << 48) - 1;

    /// Reconstructs a handle from its raw wire value.
    ///
    /// The value is not trusted: table lookup rejects a zero index, an index
    /// outside the table and a zero or mismatched generation.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw wire value.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the zero-based slot index encoded in the handle.
    ///
    /// An invalid zero index saturates to zero; lookup still rejects it as
    /// `InvalidHandle` before using the index.
    pub const fn index(self) -> usize {
        (self.0 & Self::INDEX_MASK).saturating_sub(1) as usize
    }

    /// Returns the 48-bit generation encoded in the handle.
    pub const fn generation(self) -> u64 {
        (self.0 >> 16) & Self::GENERATION_MASK
    }

    /// Encodes a one-based slot index and a non-zero generation.
    ///
    /// Returns `None` when the index cannot fit in 16 bits or the generation
    /// is zero or wider than 48 bits.
    const fn encode(index: usize, generation: u64) -> Option<Self> {
        let Some(one_based) = index.checked_add(1) else {
            return None;
        };

        if one_based > Self::INDEX_MASK as usize
            || generation == 0
            || generation > Self::GENERATION_MASK
        {
            return None;
        }

        Some(Self(
            ((generation & Self::GENERATION_MASK) << 16) | one_based as u64,
        ))
    }
}

/// A live capability mapped by one handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capability {
    /// Type of the named object.
    pub object_type: ObjectType,
    /// Kernel-owned object identifier. Zero is never valid.
    pub object_id: u32,
    /// Rights granted by this handle.
    pub rights: Rights,
}

/// Why a handle or capability operation failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapabilityError {
    /// The handle does not encode an index inside this table.
    InvalidHandle,
    /// The slot is empty or its generation does not match the handle.
    StaleHandle,
    /// The capability names a different object type.
    WrongType,
    /// The capability does not grant the requested rights.
    InsufficientRights,
    /// Every handle slot is in use.
    TableFull,
    /// The object type cannot be transferred between processes.
    NotTransferable,
    /// The rights mask is empty, contains unknown bits, is not valid for the
    /// object type, or requests rights the source does not grant.
    InvalidRights,
}

impl CapabilityError {
    /// Returns a short diagnostic for serial output or tests.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidHandle => "the handle is invalid",
            Self::StaleHandle => "the handle is stale or closed",
            Self::WrongType => "the capability names a different object type",
            Self::InsufficientRights => "the capability does not grant the required rights",
            Self::TableFull => "the handle table is full",
            Self::NotTransferable => "the object type cannot be transferred",
            Self::InvalidRights => "the rights mask or object identifier is invalid",
        }
    }
}

/// Failure when revalidating a queued handle transfer at delivery.
///
/// The kernel resolves the sender's live capability at delivery time; this
/// portable decision covers both a rejected lookup (closed, revoked or
/// replaced source handle) and a live handle that now names a different
/// object (slot reuse).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryTransferError {
    /// The sender no longer holds the source handle or it names another
    /// object, so the queued transfer installs nothing.
    StaleHandle,
}

/// Revalidates one queued handle transfer against the sender's live lookup.
///
/// `expected` is the capability captured at send time. `live` is the result
/// of the sender's current handle-table lookup for the source handle with the
/// same object type and rights. The transfer is valid only when that live
/// capability still names the same object; everything else fails closed.
///
pub fn delivery_transfer(
    expected: &Capability,
    live: Result<Capability, CapabilityError>,
) -> Result<Capability, DeliveryTransferError> {
    let live = live.map_err(|_| DeliveryTransferError::StaleHandle)?;
    if expected.object_id == 0
        || live.object_type != expected.object_type
        || live.object_id != expected.object_id
    {
        return Err(DeliveryTransferError::StaleHandle);
    }
    Ok(*expected)
}

/// One handle-table slot.
#[derive(Clone, Copy)]
struct HandleSlot {
    generation: u64,
    capability: Capability,
    live: bool,
}

impl HandleSlot {
    const EMPTY: Self = Self {
        generation: 0,
        capability: Capability {
            object_type: ObjectType::Endpoint,
            object_id: 0,
            rights: Rights::NONE,
        },
        live: false,
    };
}

/// Fixed-capacity generation-tagged handle table for one process.
///
/// Slots are selected by lowest free index. A slot keeps its generation after
/// close and advances it on the next install. Every live handle has a non-empty
/// rights mask that is valid for its object type.
pub struct HandleTable<const N: usize> {
    slots: [HandleSlot; N],
}

impl<const N: usize> HandleTable<N> {
    /// Creates an empty table whose first installed handles use generation 1.
    pub const fn new() -> Self {
        Self {
            slots: [HandleSlot::EMPTY; N],
        }
    }

    /// Installs one capability in the lowest free slot and returns its handle.
    ///
    /// Rejects object identifier zero, an empty or type-invalid rights mask,
    /// a table with no free slot, and a table too large to encode every slot.
    pub fn install(
        &mut self,
        object_type: ObjectType,
        object_id: u32,
        rights: Rights,
    ) -> Result<Handle, CapabilityError> {
        if object_id == 0 || !rights.is_valid_for(object_type) {
            return Err(CapabilityError::InvalidRights);
        }

        let Some(index) = self.slots.iter().position(|slot| !slot.live) else {
            return Err(CapabilityError::TableFull);
        };

        let slot = &mut self.slots[index];
        let next = slot.generation.wrapping_add(1) & Handle::GENERATION_MASK;
        let generation = if next == 0 { 1 } else { next };
        let handle = Handle::encode(index, generation).ok_or(CapabilityError::TableFull)?;

        *slot = HandleSlot {
            generation,
            capability: Capability {
                object_type,
                object_id,
                rights,
            },
            live: true,
        };

        Ok(handle)
    }

    /// Looks up one live handle and returns its capability.
    ///
    /// A malformed index or zero index is `InvalidHandle`. An in-range slot
    /// that is empty or has a different generation is `StaleHandle`.
    pub fn lookup(&self, handle: Handle) -> Result<Capability, CapabilityError> {
        let raw_index = (handle.0 & Handle::INDEX_MASK) as usize;

        if raw_index == 0 {
            return Err(CapabilityError::InvalidHandle);
        }

        let index = raw_index - 1;
        let Some(slot) = self.slots.get(index) else {
            return Err(CapabilityError::InvalidHandle);
        };

        let generation = handle.generation();

        if !slot.live || generation == 0 || slot.generation != generation {
            return Err(CapabilityError::StaleHandle);
        }

        Ok(slot.capability)
    }

    /// Requires one handle to name `object_type` with every right in `rights`.
    ///
    /// Validation order is handle validity and staleness, then object type,
    /// then rights-mask validity, then required rights. An empty or
    /// type-invalid request mask is `InvalidRights`.
    pub fn require(
        &self,
        handle: Handle,
        object_type: ObjectType,
        rights: Rights,
    ) -> Result<Capability, CapabilityError> {
        let capability = self.lookup(handle)?;

        if capability.object_type != object_type {
            return Err(CapabilityError::WrongType);
        }

        if !rights.is_valid_for(object_type) {
            return Err(CapabilityError::InvalidRights);
        }

        if !capability.rights.contains(rights) {
            return Err(CapabilityError::InsufficientRights);
        }

        Ok(capability)
    }

    /// Closes one live handle and invalidates it permanently.
    ///
    /// The slot retains its generation so the next install advances it. A
    /// second close of the same handle or a close of a reused slot's old
    /// handle returns `StaleHandle`.
    pub fn remove(&mut self, handle: Handle) -> Result<Capability, CapabilityError> {
        let raw_index = (handle.0 & Handle::INDEX_MASK) as usize;

        if raw_index == 0 {
            return Err(CapabilityError::InvalidHandle);
        }

        let index = raw_index - 1;
        let Some(slot) = self.slots.get_mut(index) else {
            return Err(CapabilityError::InvalidHandle);
        };

        let generation = handle.generation();

        if !slot.live || generation == 0 || slot.generation != generation {
            return Err(CapabilityError::StaleHandle);
        }

        slot.live = false;
        Ok(slot.capability)
    }

    /// Derives a transferable capability for the same object with a subset of
    /// the source handle's rights.
    ///
    /// The source must be a live, transferable handle and must itself include
    /// `Rights::TRANSFER`. The requested mask must be non-empty, valid for the
    /// object type and a subset of the source rights; transfer can never add a
    /// right. The returned capability is not installed in any table.
    pub fn duplicate_subset(
        &self,
        handle: Handle,
        requested: Rights,
    ) -> Result<Capability, CapabilityError> {
        let source = self.lookup(handle)?;

        if !source.object_type.is_transferable() {
            return Err(CapabilityError::NotTransferable);
        }

        if !source.rights.contains(Rights::TRANSFER) {
            return Err(CapabilityError::InsufficientRights);
        }

        if !requested.is_valid_for(source.object_type) || !requested.is_subset_of(source.rights) {
            return Err(CapabilityError::InvalidRights);
        }

        Ok(Capability {
            object_type: source.object_type,
            object_id: source.object_id,
            rights: requested,
        })
    }

    /// Closes every live handle that names the given object.
    ///
    /// Returns the number of handles invalidated. Generations stay retained so
    /// every revoked handle value is stale even if its slot is reused.
    pub fn revoke_object(&mut self, object_type: ObjectType, object_id: u32) -> usize {
        if object_id == 0 {
            return 0;
        }

        let mut revoked = 0;

        for slot in &mut self.slots {
            if slot.live
                && slot.capability.object_type == object_type
                && slot.capability.object_id == object_id
            {
                slot.live = false;
                revoked += 1;
            }
        }

        revoked
    }

    /// Closes every handle and resets all slot generations.
    pub fn clear(&mut self) {
        self.slots = [HandleSlot::EMPTY; N];
    }

    /// Returns the number of live handles.
    pub fn len(&self) -> usize {
        self.capabilities().count()
    }

    /// Returns the fixed slot capacity.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Returns true when no handle is live.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns true when any live handle names the object and grants every
    /// right in `rights`.
    ///
    /// An empty or type-invalid mask never matches.
    pub fn has_object_rights(
        &self,
        object_type: ObjectType,
        object_id: u32,
        rights: Rights,
    ) -> bool {
        if object_id == 0 || !rights.is_valid_for(object_type) {
            return false;
        }

        self.slots.iter().any(|slot| {
            slot.live
                && slot.capability.object_type == object_type
                && slot.capability.object_id == object_id
                && slot.capability.rights.contains(rights)
        })
    }

    /// Iterates over every live capability in slot order.
    fn capabilities(&self) -> impl Iterator<Item = &Capability> {
        self.slots
            .iter()
            .filter(|slot| slot.live)
            .map(|slot| &slot.capability)
    }
}

impl<const N: usize> Default for HandleTable<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDPOINT: ObjectType = ObjectType::Endpoint;
    const REPLY: ObjectType = ObjectType::Reply;
    const BLOCK: ObjectType = ObjectType::BlockDevice;
    const SERVICE: ObjectType = ObjectType::ServiceControl;

    fn endpoint_rights() -> Rights {
        Rights::SEND.union(Rights::RECEIVE).union(Rights::TRANSFER)
    }

    fn table() -> HandleTable<4> {
        HandleTable::new()
    }

    #[test]
    fn const_new_creates_an_empty_table() {
        const EMPTY: HandleTable<2> = HandleTable::new();

        assert_eq!(EMPTY.capacity(), 2);
        assert!(EMPTY.is_empty());
        assert_eq!(EMPTY.len(), 0);
    }

    #[test]
    fn installs_and_looks_up_a_handle() {
        let mut table = table();
        let handle = table
            .install(ENDPOINT, 7, endpoint_rights())
            .expect("install");

        assert_eq!(handle.index(), 0);
        assert_eq!(handle.generation(), 1);
        assert_eq!(handle.raw() & 0xffff, 1);
        assert_eq!(table.len(), 1);
        assert!(!table.is_empty());
        assert_eq!(
            table.lookup(handle),
            Ok(Capability {
                object_type: ENDPOINT,
                object_id: 7,
                rights: endpoint_rights(),
            })
        );
    }

    #[test]
    fn first_handles_use_successive_empty_slots() {
        let mut table = table();
        let first = table.install(ENDPOINT, 1, Rights::SEND).unwrap();
        let second = table.install(REPLY, 2, Rights::REPLY).unwrap();

        assert_eq!(first.index(), 0);
        assert_eq!(second.index(), 1);
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn rejects_zero_handle_and_out_of_range_indexes() {
        let mut table = table();
        let zero = Handle::from_raw(0);
        let out_of_range = Handle::from_raw((1u64 << 16) | 5);
        let zero_index = Handle::from_raw(1u64 << 16);

        assert_eq!(table.lookup(zero), Err(CapabilityError::InvalidHandle));
        assert_eq!(
            table.lookup(out_of_range),
            Err(CapabilityError::InvalidHandle)
        );
        assert_eq!(
            table.lookup(zero_index),
            Err(CapabilityError::InvalidHandle)
        );
        assert_eq!(table.remove(zero), Err(CapabilityError::InvalidHandle));

        let empty = HandleTable::<0>::new();
        assert_eq!(
            empty.lookup(Handle::from_raw(1)),
            Err(CapabilityError::InvalidHandle)
        );
    }

    #[test]
    fn rejects_zero_object_id_and_invalid_rights() {
        let mut table = table();

        assert_eq!(
            table.install(ENDPOINT, 0, Rights::SEND),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.install(ENDPOINT, 1, Rights::NONE),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.install(ENDPOINT, 1, Rights::REPLY),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.install(REPLY, 1, Rights::REPLY.union(Rights::SEND)),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.install(ENDPOINT, 1, Rights::from_bits(1 << 31)),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.install(BLOCK, 1, Rights::SERVICE_START),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn table_full_is_reported_and_remove_recovers_a_slot() {
        let mut table = table();
        let handles = [
            table.install(ENDPOINT, 1, Rights::SEND).unwrap(),
            table.install(ENDPOINT, 2, Rights::SEND).unwrap(),
            table.install(ENDPOINT, 3, Rights::SEND).unwrap(),
            table.install(ENDPOINT, 4, Rights::SEND).unwrap(),
        ];

        assert_eq!(
            table.install(ENDPOINT, 5, Rights::SEND),
            Err(CapabilityError::TableFull)
        );
        assert_eq!(table.len(), 4);
        assert!(!table.is_empty());

        table.remove(handles[1]).unwrap();
        assert_eq!(table.len(), 3);

        let replacement = table.install(ENDPOINT, 9, Rights::SEND).unwrap();
        assert_eq!(replacement.index(), 1);
        assert_eq!(table.len(), 4);
    }

    #[test]
    fn reuse_advances_generation_and_makes_old_handle_stale() {
        let mut table = table();
        let first = table.install(ENDPOINT, 1, Rights::SEND).unwrap();
        let old = first;

        table.remove(first).unwrap();
        let second = table.install(ENDPOINT, 2, Rights::SEND).unwrap();

        assert_eq!(first.index(), second.index());
        assert_eq!(second.generation(), 2);
        assert_ne!(first, second);
        assert_eq!(table.lookup(old), Err(CapabilityError::StaleHandle));
        assert_eq!(table.lookup(second).unwrap().object_id, 2);
        assert_eq!(table.remove(old), Err(CapabilityError::StaleHandle));
    }

    #[test]
    fn close_twice_and_close_after_reuse_are_stale() {
        let mut table = table();
        let handle = table.install(REPLY, 3, Rights::REPLY).unwrap();

        assert_eq!(table.remove(handle).unwrap().object_id, 3);
        assert_eq!(table.remove(handle), Err(CapabilityError::StaleHandle));
        assert_eq!(table.lookup(handle), Err(CapabilityError::StaleHandle));
        assert!(table.is_empty());

        let next = table.install(REPLY, 4, Rights::REPLY).unwrap();
        assert_eq!(table.remove(handle), Err(CapabilityError::StaleHandle));
        assert_eq!(next.generation(), 2);
    }

    #[test]
    fn zero_generation_handle_is_stale() {
        let mut table = table();
        table.install(ENDPOINT, 1, Rights::SEND).unwrap();
        let zero_generation = Handle::from_raw(1);

        assert_eq!(
            table.lookup(zero_generation),
            Err(CapabilityError::StaleHandle)
        );
        assert_eq!(
            table.remove(zero_generation),
            Err(CapabilityError::StaleHandle)
        );
    }

    #[test]
    fn require_checks_handle_then_type_then_rights() {
        let mut table = table();
        let handle = table
            .install(ENDPOINT, 8, Rights::SEND.union(Rights::TRANSFER))
            .unwrap();

        assert_eq!(
            table.require(handle, ENDPOINT, Rights::SEND),
            Ok(Capability {
                object_type: ENDPOINT,
                object_id: 8,
                rights: Rights::SEND.union(Rights::TRANSFER),
            })
        );
        assert_eq!(
            table.require(handle, REPLY, Rights::REPLY),
            Err(CapabilityError::WrongType)
        );
        assert_eq!(
            table.require(handle, ENDPOINT, Rights::RECEIVE),
            Err(CapabilityError::InsufficientRights)
        );
        assert_eq!(
            table.require(handle, ENDPOINT, Rights::NONE),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.require(handle, ENDPOINT, Rights::REPLY),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.require(Handle::from_raw(0), ENDPOINT, Rights::SEND),
            Err(CapabilityError::InvalidHandle)
        );
    }

    #[test]
    fn duplicate_subset_copies_only_a_rights_subset() {
        let mut table = table();
        let handle = table.install(ENDPOINT, 12, endpoint_rights()).unwrap();

        assert_eq!(
            table.duplicate_subset(handle, Rights::SEND),
            Ok(Capability {
                object_type: ENDPOINT,
                object_id: 12,
                rights: Rights::SEND,
            })
        );
        assert_eq!(
            table.duplicate_subset(handle, Rights::SEND.union(Rights::CALL)),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.duplicate_subset(handle, Rights::NONE),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.duplicate_subset(handle, Rights::REPLY),
            Err(CapabilityError::InvalidRights)
        );
        assert_eq!(
            table.duplicate_subset(handle, Rights::BLOCK_READ),
            Err(CapabilityError::InvalidRights)
        );
    }

    #[test]
    fn duplicate_subset_requires_transfer_right() {
        let mut table = table();
        let handle = table.install(ENDPOINT, 4, Rights::SEND).unwrap();

        assert_eq!(
            table.duplicate_subset(handle, Rights::SEND),
            Err(CapabilityError::InsufficientRights)
        );
    }

    #[test]
    fn only_endpoints_can_be_transferred() {
        let mut table = table();
        let reply = table.install(REPLY, 1, Rights::REPLY).unwrap();
        let block = table
            .install(BLOCK, 2, Rights::BLOCK_READ.union(Rights::BLOCK_INFO))
            .unwrap();
        let service = table.install(SERVICE, 3, Rights::SERVICE_START).unwrap();

        assert_eq!(
            table.duplicate_subset(reply, Rights::REPLY),
            Err(CapabilityError::NotTransferable)
        );
        assert_eq!(
            table.duplicate_subset(block, Rights::BLOCK_READ),
            Err(CapabilityError::NotTransferable)
        );
        assert_eq!(
            table.duplicate_subset(service, Rights::SERVICE_START),
            Err(CapabilityError::NotTransferable)
        );
    }

    #[test]
    fn duplicate_subset_rejects_invalid_source_handles() {
        let table = table();

        assert_eq!(
            table.duplicate_subset(Handle::from_raw(1), Rights::SEND),
            Err(CapabilityError::StaleHandle)
        );
        assert_eq!(
            table.duplicate_subset(Handle::from_raw((1u64 << 16) | 1), Rights::SEND),
            Err(CapabilityError::StaleHandle)
        );
        assert_eq!(
            table.duplicate_subset(Handle::from_raw(0), Rights::SEND),
            Err(CapabilityError::InvalidHandle)
        );
    }

    #[test]
    fn revoke_object_invalidates_every_handle_for_that_object() {
        let mut table = table();
        let first = table.install(ENDPOINT, 5, Rights::SEND).unwrap();
        let other_object = table.install(ENDPOINT, 6, Rights::SEND).unwrap();
        let second = table.install(ENDPOINT, 5, Rights::RECEIVE).unwrap();
        let other_type = table.install(REPLY, 5, Rights::REPLY).unwrap();

        assert_eq!(table.revoke_object(ENDPOINT, 5), 2);
        assert_eq!(table.lookup(first), Err(CapabilityError::StaleHandle));
        assert_eq!(table.lookup(second), Err(CapabilityError::StaleHandle));
        assert_eq!(table.lookup(other_object).unwrap().object_id, 6);
        assert_eq!(table.lookup(other_type).unwrap().object_type, REPLY);
        assert_eq!(table.len(), 2);
        assert_eq!(table.revoke_object(ENDPOINT, 5), 0);
        assert_eq!(table.revoke_object(ENDPOINT, 0), 0);

        let reused = table.install(ENDPOINT, 7, Rights::SEND).unwrap();
        assert_eq!(reused.index(), 0);
        assert_eq!(table.remove(first), Err(CapabilityError::StaleHandle));
    }

    #[test]
    fn has_object_rights_requires_all_rights_on_one_live_handle() {
        let mut table = table();
        let send_only = table.install(ENDPOINT, 9, Rights::SEND).unwrap();
        let receive = table.install(ENDPOINT, 9, Rights::RECEIVE).unwrap();

        assert!(table.has_object_rights(ENDPOINT, 9, Rights::SEND));
        assert!(table.has_object_rights(ENDPOINT, 9, Rights::RECEIVE));
        assert!(!table.has_object_rights(ENDPOINT, 9, Rights::SEND.union(Rights::RECEIVE)));
        assert!(!table.has_object_rights(ENDPOINT, 10, Rights::SEND));
        assert!(!table.has_object_rights(REPLY, 9, Rights::REPLY));
        assert!(!table.has_object_rights(ENDPOINT, 9, Rights::NONE));
        assert!(!table.has_object_rights(ENDPOINT, 9, Rights::REPLY));
        assert!(!table.has_object_rights(ENDPOINT, 0, Rights::SEND));

        table.remove(send_only).unwrap();
        assert!(!table.has_object_rights(ENDPOINT, 9, Rights::SEND));
        assert!(table.has_object_rights(ENDPOINT, 9, Rights::RECEIVE));

        table.remove(receive).unwrap();
        assert!(!table.has_object_rights(ENDPOINT, 9, Rights::RECEIVE));

        let combined_handle = table
            .install(ENDPOINT, 9, Rights::SEND.union(Rights::RECEIVE))
            .unwrap();
        assert!(table.has_object_rights(ENDPOINT, 9, Rights::SEND.union(Rights::RECEIVE)));
        assert_eq!(table.lookup(combined_handle).unwrap().object_id, 9);
    }

    #[test]
    fn clear_drops_every_handle() {
        let mut table = table();
        let first = table.install(ENDPOINT, 1, Rights::SEND).unwrap();
        let second = table.install(REPLY, 2, Rights::REPLY).unwrap();

        table.clear();

        assert!(table.is_empty());
        assert_eq!(table.len(), 0);
        assert_eq!(table.lookup(first), Err(CapabilityError::StaleHandle));
        assert_eq!(table.lookup(second), Err(CapabilityError::StaleHandle));
        assert!(!table.has_object_rights(ENDPOINT, 1, Rights::SEND));

        let fresh = table.install(ENDPOINT, 3, Rights::SEND).unwrap();
        assert_eq!(fresh.index(), 0);
        assert_eq!(fresh.generation(), 1);
    }

    #[test]
    fn shared_surfaces_are_transferable_with_subset_rights() {
        let mut table = table();
        let rights = Rights::SURFACE_MAP
            .union(Rights::SURFACE_READ)
            .union(Rights::SURFACE_WRITE)
            .union(Rights::TRANSFER);
        let surface = table.install(ObjectType::SharedSurface, 7, rights).unwrap();
        assert!(Rights::SURFACE_MAP.is_valid_for(ObjectType::SharedSurface));
        assert!(Rights::SURFACE_WRITE.is_valid_for(ObjectType::SharedSurface));
        assert!(!Rights::SEND.is_valid_for(ObjectType::SharedSurface));
        let read_only = table
            .duplicate_subset(surface, Rights::SURFACE_MAP.union(Rights::SURFACE_READ))
            .unwrap();
        assert_eq!(read_only.object_type, ObjectType::SharedSurface);
        assert_eq!(read_only.object_id, 7);
        assert!(!read_only.rights.contains(Rights::SURFACE_WRITE));
        assert_eq!(
            table.duplicate_subset(surface, Rights::SEND),
            Err(CapabilityError::InvalidRights)
        );
    }

    #[test]
    fn rights_mask_operations_and_type_validity() {
        let combined = Rights::SEND.union(Rights::RECEIVE);
        assert!(combined.contains(Rights::SEND));
        assert!(combined.contains(Rights::RECEIVE));
        assert!(!combined.contains(Rights::CALL));
        assert_eq!(combined.intersection(Rights::RECEIVE), Rights::RECEIVE);
        assert_eq!(
            combined.bits(),
            Rights::SEND.bits() | Rights::RECEIVE.bits()
        );
        assert!(Rights::SEND.is_subset_of(combined));
        assert!(!combined.is_subset_of(Rights::SEND));
        assert!(Rights::NONE.is_empty());
        assert!(!Rights::SEND.is_empty());

        assert!(Rights::SEND.is_valid_for(ENDPOINT));
        assert!(Rights::REPLY.is_valid_for(REPLY));
        assert!(!Rights::SEND.is_valid_for(REPLY));
        assert!(Rights::BLOCK_READ.is_valid_for(BLOCK));
        assert!(Rights::BLOCK_INFO.is_valid_for(BLOCK));
        assert!(Rights::BLOCK_WRITE.is_valid_for(BLOCK));
        assert!(!Rights::TRANSFER.is_valid_for(BLOCK));
        assert!(Rights::SERVICE_START.is_valid_for(SERVICE));
        assert_eq!(
            ENDPOINT.allowed_rights(),
            Rights::SEND
                .union(Rights::RECEIVE)
                .union(Rights::CALL)
                .union(Rights::TRANSFER)
        );
    }

    #[test]
    fn every_error_has_a_description() {
        for error in [
            CapabilityError::InvalidHandle,
            CapabilityError::StaleHandle,
            CapabilityError::WrongType,
            CapabilityError::InsufficientRights,
            CapabilityError::TableFull,
            CapabilityError::NotTransferable,
            CapabilityError::InvalidRights,
        ] {
            assert!(!error.description().is_empty());
        }
    }

    #[test]
    fn default_table_is_empty() {
        let table = HandleTable::<3>::default();

        assert_eq!(table.capacity(), 3);
        assert!(table.is_empty());
    }

    #[test]
    fn delivery_transfer_rejects_a_stale_or_replaced_source_handle() {
        let expected = Capability {
            object_type: ObjectType::Endpoint,
            object_id: 4,
            rights: Rights::SEND.union(Rights::TRANSFER),
        };
        // The source handle is still live and names the same object.
        assert_eq!(delivery_transfer(&expected, Ok(expected)), Ok(expected));
        // A closed, revoked or replaced source handle fails lookup.
        for error in [
            CapabilityError::StaleHandle,
            CapabilityError::InvalidHandle,
            CapabilityError::WrongType,
            CapabilityError::InsufficientRights,
        ] {
            assert_eq!(
                delivery_transfer(&expected, Err(error)),
                Err(DeliveryTransferError::StaleHandle)
            );
        }
        // A reused handle slot that now names another endpoint fails closed.
        let replaced = Capability {
            object_type: ObjectType::Endpoint,
            object_id: 5,
            rights: expected.rights,
        };
        assert_eq!(
            delivery_transfer(&expected, Ok(replaced)),
            Err(DeliveryTransferError::StaleHandle)
        );
        // A different object type is never a valid queued transfer.
        let other_type = Capability {
            object_type: ObjectType::Reply,
            object_id: 4,
            rights: Rights::REPLY,
        };
        assert_eq!(
            delivery_transfer(&expected, Ok(other_type)),
            Err(DeliveryTransferError::StaleHandle)
        );
        // A zero object identifier is never deliverable.
        let zero = Capability {
            object_id: 0,
            ..expected
        };
        assert_eq!(
            delivery_transfer(&zero, Ok(expected)),
            Err(DeliveryTransferError::StaleHandle)
        );
    }
}
