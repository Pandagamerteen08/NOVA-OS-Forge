#![no_std]

//! General interrupt registration and dispatch.
//!
//! The registry stores one handler per device vector. Slots are atomic, so the
//! single-core kernel can dispatch without a lock. Exception vectors and the
//! spurious vector are reserved and cannot be registered.
//!
//! This crate executes no I/O instruction. The kernel owns the interrupt gates,
//! the controller end-of-interrupt and the handler bodies.

use core::sync::atomic::{AtomicU64, Ordering};

/// Number of architecturally reserved CPU exception vectors.
pub const EXCEPTION_VECTOR_COUNT: usize = 32;

/// Spurious local APIC vector.
///
/// A spurious interrupt has no handler and needs no end-of-interrupt.
pub const SPURIOUS_VECTOR: u8 = 0xff;

/// Number of IDT vectors.
pub const MAX_VECTORS: usize = 256;

/// A registered interrupt handler.
pub type Handler = fn();

/// A rejected registration or a missing handler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrqError {
    /// The vector belongs to a CPU exception.
    ExceptionVector,
    /// The vector is the spurious local APIC vector.
    SpuriousVector,
    /// The vector already has a handler.
    AlreadyRegistered,
    /// The vector has no handler to remove.
    NotRegistered,
}

impl IrqError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ExceptionVector => "the vector belongs to a CPU exception",
            Self::SpuriousVector => "the spurious vector cannot have a handler",
            Self::AlreadyRegistered => "the vector already has a handler",
            Self::NotRegistered => "the vector has no registered handler",
        }
    }
}

/// The result of one dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dispatch {
    /// A registered handler ran.
    Handled,
    /// No handler is registered for the vector.
    Unregistered,
    /// The vector is the spurious vector.
    Spurious,
}

/// One handler slot and one dispatch counter per IDT vector.
pub struct Registry {
    handlers: [AtomicU64; MAX_VECTORS],
    dispatches: [AtomicU64; MAX_VECTORS],
}

impl Registry {
    /// Creates an empty registry.
    pub const fn new() -> Self {
        Self {
            handlers: [const { AtomicU64::new(0) }; MAX_VECTORS],
            dispatches: [const { AtomicU64::new(0) }; MAX_VECTORS],
        }
    }

    /// Registers one handler for a device vector.
    ///
    /// Vectors below [`EXCEPTION_VECTOR_COUNT`] and the spurious vector are
    /// rejected. A vector accepts one handler at a time.
    pub fn register(&self, vector: u8, handler: Handler) -> Result<(), IrqError> {
        if (vector as usize) < EXCEPTION_VECTOR_COUNT {
            return Err(IrqError::ExceptionVector);
        }

        if vector == SPURIOUS_VECTOR {
            return Err(IrqError::SpuriousVector);
        }

        self.handlers[vector as usize]
            .compare_exchange(
                0,
                handler as usize as u64,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .map(|_| ())
            .map_err(|_| IrqError::AlreadyRegistered)
    }

    /// Removes the handler for one vector.
    pub fn unregister(&self, vector: u8) -> Result<(), IrqError> {
        if self.handlers[vector as usize].swap(0, Ordering::SeqCst) == 0 {
            return Err(IrqError::NotRegistered);
        }

        Ok(())
    }

    /// Returns true when the vector has a handler.
    pub fn is_registered(&self, vector: u8) -> bool {
        self.handlers[vector as usize].load(Ordering::SeqCst) != 0
    }

    /// Returns the handler for a vector, when one is registered.
    pub fn handler(&self, vector: u8) -> Option<Handler> {
        let raw = self.handlers[vector as usize].load(Ordering::SeqCst);

        if raw == 0 {
            return None;
        }

        // Safety: the slot only holds a value written from a `Handler`.
        Some(unsafe { core::mem::transmute::<u64, Handler>(raw) })
    }

    /// Dispatches one vector to its registered handler.
    ///
    /// The dispatch counter increments only when a handler runs. The caller
    /// owns the controller acknowledgement after [`Dispatch::Handled`] and
    /// [`Dispatch::Unregistered`].
    pub fn dispatch(&self, vector: u8) -> Dispatch {
        if vector == SPURIOUS_VECTOR {
            return Dispatch::Spurious;
        }

        let raw = self.handlers[vector as usize].load(Ordering::SeqCst);

        if raw == 0 {
            return Dispatch::Unregistered;
        }

        self.dispatches[vector as usize].fetch_add(1, Ordering::SeqCst);

        // Safety: the slot only holds a value written from a `Handler`.
        let handler: Handler = unsafe { core::mem::transmute::<u64, Handler>(raw) };
        handler();

        Dispatch::Handled
    }

    /// Returns how many times a vector was dispatched to a handler.
    pub fn dispatch_count(&self, vector: u8) -> u64 {
        self.dispatches[vector as usize].load(Ordering::SeqCst)
    }

    /// Returns the number of registered vectors.
    pub fn registered_count(&self) -> usize {
        self.handlers
            .iter()
            .filter(|slot| slot.load(Ordering::SeqCst) != 0)
            .count()
    }

    /// Sets every dispatch counter to zero.
    pub fn clear_counts(&self) {
        for slot in &self.dispatches {
            slot.store(0, Ordering::SeqCst);
        }
    }
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static HANDLER_A_COUNT: AtomicU64 = AtomicU64::new(0);
    static HANDLER_B_COUNT: AtomicU64 = AtomicU64::new(0);
    static HANDLER_C_COUNT: AtomicU64 = AtomicU64::new(0);
    static HANDLER_D_COUNT: AtomicU64 = AtomicU64::new(0);

    fn handler_a() {
        HANDLER_A_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    fn handler_b() {
        HANDLER_B_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    fn handler_c() {
        HANDLER_C_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    fn handler_d() {
        HANDLER_D_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn a_new_registry_is_empty() {
        let registry = Registry::new();

        assert_eq!(registry.registered_count(), 0);
        assert!(!registry.is_registered(0x50));
        assert!(registry.handler(0x50).is_none());
        assert_eq!(registry.dispatch(0x50), Dispatch::Unregistered);
    }

    #[test]
    fn registers_a_device_vector_and_dispatches_it() {
        let registry = Registry::new();
        let before = HANDLER_A_COUNT.load(Ordering::SeqCst);

        assert_eq!(registry.register(0x50, handler_a), Ok(()));
        assert!(registry.is_registered(0x50));
        assert_eq!(registry.dispatch(0x50), Dispatch::Handled);
        assert_eq!(HANDLER_A_COUNT.load(Ordering::SeqCst), before + 1);
        assert_eq!(registry.dispatch_count(0x50), 1);
    }

    #[test]
    fn rejects_exception_vectors() {
        let registry = Registry::new();

        assert_eq!(
            registry.register(0, handler_a),
            Err(IrqError::ExceptionVector)
        );
        assert_eq!(
            registry.register(14, handler_a),
            Err(IrqError::ExceptionVector)
        );
        assert_eq!(
            registry.register(31, handler_a),
            Err(IrqError::ExceptionVector)
        );
        assert_eq!(registry.registered_count(), 0);
    }

    #[test]
    fn rejects_the_spurious_vector() {
        let registry = Registry::new();

        assert_eq!(
            registry.register(SPURIOUS_VECTOR, handler_a),
            Err(IrqError::SpuriousVector)
        );
        assert_eq!(registry.dispatch(SPURIOUS_VECTOR), Dispatch::Spurious);
        assert_eq!(registry.dispatch_count(SPURIOUS_VECTOR), 0);
    }

    #[test]
    fn accepts_the_first_and_last_device_vectors() {
        let registry = Registry::new();

        assert_eq!(
            registry.register(EXCEPTION_VECTOR_COUNT as u8, handler_a),
            Ok(())
        );
        assert_eq!(registry.register(0xfe, handler_b), Ok(()));
        assert_eq!(registry.registered_count(), 2);
    }

    #[test]
    fn rejects_a_duplicate_registration() {
        let registry = Registry::new();

        assert_eq!(registry.register(0x51, handler_c), Ok(()));
        assert_eq!(
            registry.register(0x51, handler_d),
            Err(IrqError::AlreadyRegistered)
        );

        // The first handler must still own the vector.
        assert_eq!(registry.dispatch(0x51), Dispatch::Handled);
        assert_eq!(HANDLER_C_COUNT.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn unregisters_a_handler() {
        let registry = Registry::new();

        assert_eq!(registry.register(0x52, handler_b), Ok(()));
        assert_eq!(registry.unregister(0x52), Ok(()));
        assert!(!registry.is_registered(0x52));
        assert_eq!(registry.dispatch(0x52), Dispatch::Unregistered);
    }

    #[test]
    fn rejects_removing_an_absent_handler() {
        let registry = Registry::new();

        assert_eq!(registry.unregister(0x53), Err(IrqError::NotRegistered));
    }

    #[test]
    fn allows_registration_after_removal() {
        let registry = Registry::new();

        assert_eq!(registry.register(0x54, handler_c), Ok(()));
        assert_eq!(registry.unregister(0x54), Ok(()));
        assert_eq!(registry.register(0x54, handler_d), Ok(()));
        assert_eq!(registry.dispatch(0x54), Dispatch::Handled);
        assert_eq!(HANDLER_D_COUNT.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_unregistered_dispatch_runs_no_handler() {
        let registry = Registry::new();
        let before = HANDLER_B_COUNT.load(Ordering::SeqCst);

        assert_eq!(registry.dispatch(0x55), Dispatch::Unregistered);
        assert_eq!(HANDLER_B_COUNT.load(Ordering::SeqCst), before);
        assert_eq!(registry.dispatch_count(0x55), 0);
    }

    #[test]
    fn clears_dispatch_counts() {
        let registry = Registry::new();

        assert_eq!(registry.register(0x56, handler_a), Ok(()));
        assert_eq!(registry.dispatch(0x56), Dispatch::Handled);
        assert_eq!(registry.dispatch_count(0x56), 1);

        registry.clear_counts();

        assert_eq!(registry.dispatch_count(0x56), 0);
        assert!(registry.is_registered(0x56));
    }

    #[test]
    fn reports_clear_error_descriptions() {
        assert_eq!(
            IrqError::ExceptionVector.description(),
            "the vector belongs to a CPU exception"
        );
        assert_eq!(
            IrqError::SpuriousVector.description(),
            "the spurious vector cannot have a handler"
        );
        assert_eq!(
            IrqError::AlreadyRegistered.description(),
            "the vector already has a handler"
        );
        assert_eq!(
            IrqError::NotRegistered.description(),
            "the vector has no registered handler"
        );
    }

    #[test]
    fn the_default_registry_is_empty() {
        let registry = Registry::default();

        assert_eq!(registry.registered_count(), 0);
    }
}
