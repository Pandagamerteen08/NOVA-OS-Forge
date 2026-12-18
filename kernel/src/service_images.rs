#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test",
        feature = "storage-probe-test"
    ),
    allow(dead_code)
)]

//! Embedded trusted-service, application, client-probe and supervisor ELFs.
//!
//! `kernel/build.rs` builds these freestanding ring-3 images. The kernel loads
//! each through the same validated static ELF loader as the Terminal. Only the
//! kernel decides which initial capabilities a service receives.

/// Trusted storage and filesystem service.
pub static STORAGE_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/storage_service.elf"));

/// Development-only ring-3 client probe for the storage service.
#[cfg(feature = "storage-probe-test")]
pub static STORAGE_PROBE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/storage_probe.elf"));

/// Development-only ring-3 write probe for the storage service.
#[cfg(feature = "storage-probe-test")]
pub static STORAGE_WRITE_PROBE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/storage_write_probe.elf"));

/// Development-only negative signed-container probe.
#[cfg(feature = "storage-probe-test")]
pub static NEXE_PROBE_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nexe_probe.elf"));

/// Minimal trusted supervisor that owns service handoff.
pub static SUPERVISOR_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/supervisor.elf"));

/// Ring-3 startup overlay that displays real supervisor progress.
pub static STARTUP_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/startup.elf"));

/// Neutral post-startup session screen. Terminal is never started automatically.
pub static SESSION_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/session.elf"));

/// Trusted display service and compositor owner.
pub static DISPLAY_SERVICE_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/display.elf"));

/// Trusted service registry and lifecycle manager.
pub static SERVICE_MANAGER_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/service_manager.elf"));

/// Device inventory service backed by the kernel device list.
pub static DEVICE_MANAGER_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/device_manager.elf"));

/// Persistent settings service.
pub static SETTINGS_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/settings_service.elf"));

/// Persistent accounts and Argon2id authentication service.
pub static ACCOUNTS_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/accounts_service.elf"));

/// Package metadata service.
pub static PACKAGE_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/package_service.elf"));

/// Audio device service and startup composition playback.
pub static AUDIO_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/audio_service.elf"));

/// Wired network service.
pub static NETWORK_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/network_service.elf"));

/// Installer service for disposable target disks.
pub static INSTALLER_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/installer_service.elf"));

/// First-run setup service.
pub static SETUP_SERVICE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/setup_service.elf"));

/// Real two-window graphical test application.
pub static WINDOW_TEST_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window_test.elf"));

/// Pre-desktop application images.
pub static FILES_APP_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/files.elf"));
pub static SETTINGS_APP_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/settings.elf"));
pub static SYSTEM_MONITOR_APP_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/system_monitor.elf"));
pub static PACKAGE_MANAGER_APP_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/package_manager.elf"));
pub static HELP_APP_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/help.elf"));
