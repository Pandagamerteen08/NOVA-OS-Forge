#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test",
        feature = "storage-probe-test"
    ),
    allow(dead_code)
)]

//! Embedded trusted-service, client-probe and supervisor ELFs.
//!
//! `kernel/build.rs` builds these freestanding ring-3 images. The kernel loads
//! each through the same validated static ELF loader as the Terminal. Only the
//! kernel decides which initial capabilities a service receives.

/// Read-only user-space storage/filesystem service.
pub static STORAGE_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/storage_service.elf"));

/// Development-only ring-3 client probe for the storage service.
///
/// The ELF is embedded only in the isolated `storage-probe-test` diagnostic
/// build. Normal kernels contain no probe image or probe launch path.
#[cfg(feature = "storage-probe-test")]
pub static STORAGE_PROBE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/storage_probe.elf"));

/// Minimal trusted supervisor that starts the storage service and Terminal.
pub static SUPERVISOR_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/supervisor.elf"));

/// Ring-3 startup overlay that displays real supervisor progress.
pub static STARTUP_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/startup.elf"));

/// Neutral post-startup session screen. Terminal is never started automatically.
pub static SESSION_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/session.elf"));
