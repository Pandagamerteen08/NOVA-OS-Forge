//! Builds the embedded native NOVA services, applications and test-probe ELFs.
//!
//! The host toolchain compiles the freestanding workspace library crates for
//! `x86_64-unknown-none` in a separate Cargo target directory, copies their
//! release rlibs into `OUT_DIR`, and links every ring-3 image with `rustc`.
//! The kernel embeds the ELF bytes with `include_bytes!` and loads them
//! through its normal validated ring-3 ELF loader. No image is downloaded and
//! no prebuilt binary is checked in.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Maximum image size accepted by the kernel loader budget used here.
const MAX_IMAGE_BYTES: u64 = 512 * 1024;
/// Largest probe ELF that the live-owner Terminal test can spawn via SYS_SPAWN.
const MAX_SPAWN_PROBE_BYTES: u64 = 16 * 1024;
/// The only target allowed for the freestanding userland images.
const FREESTANDING_TARGET: &str = "x86_64-unknown-none";
/// Release libraries needed by the ring-3 images. Release mode is required:
/// debug crypto rlibs make the accounts service exceed the loader budget.
const USERLAND_LIBRARIES: &[&str] = &[
    "nova-syscall",
    "nova-terminal",
    "nova-storage",
    "nova-filesystem",
    "nova-formats",
    "nova-accounts",
    "nova-settings",
    "nova-packages",
    "nova-compositor",
    "nova-ui",
    "nova-installer",
    "nova-networking",
    "nova-audio",
    "nova-updates",
    "nova-recovery",
    "nova-service-manager",
];

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let root = manifest.parent().expect("workspace root").to_path_buf();
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rustc = env::var("RUSTC").unwrap_or_else(|_| String::from("rustc"));
    let cargo = env::var("CARGO").unwrap_or_else(|_| String::from("cargo"));
    let cargo_target = env::var("TARGET").expect("target triple");
    let storage_probe_test = env::var_os("CARGO_FEATURE_STORAGE_PROBE_TEST").is_some();
    let storage_write_test = env::var_os("CARGO_FEATURE_STORAGE_WRITE_TEST").is_some();
    assert_eq!(
        cargo_target, FREESTANDING_TARGET,
        "nova-kernel must be built for {FREESTANDING_TARGET}, not {cargo_target}; pass --target {FREESTANDING_TARGET}"
    );

    for path in [
        root.join("kernel/build.rs"),
        root.join("kernel/Cargo.toml"),
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
        root.join(".cargo/config.toml"),
        root.join("assets/trust/nova-dev-root.pub"),
        root.join("assets/audio/startup/startup-chime.wav"),
        root.join("startup"),
        root.join("services"),
        root.join("applications"),
        root.join("tests/apps"),
        root.join("tests/probes"),
        root.join("userland"),
        root.join("crates/syscall"),
        root.join("crates/terminal"),
        root.join("crates/storage"),
        root.join("crates/filesystem"),
        root.join("crates/accounts"),
        root.join("crates/settings"),
        root.join("crates/packages"),
        root.join("crates/formats"),
        root.join("crates/compositor"),
        root.join("crates/ui"),
        root.join("crates/installer"),
        root.join("crates/setup"),
        root.join("crates/networking"),
        root.join("crates/audio"),
        root.join("crates/updates"),
        root.join("crates/recovery"),
        root.join("crates/service-manager"),
    ] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_STORAGE_PROBE_TEST");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_STORAGE_WRITE_TEST");
    println!("cargo:rerun-if-env-changed=NOVA_PAYLOAD_EXPORT_DIR");
    println!("cargo:rerun-if-env-changed=NOVA_SIGNED_NEXE_DIR");
    println!("cargo:rustc-check-cfg=cfg(nova_signed_nexe)");

    // Second production-build pass: the ring-3 images already exist in OUT_DIR
    // from the first pass, so embed the freshly signed `.nexe` containers
    // without rebuilding the userland images again.
    if let Some(signed_dir) = env::var_os("NOVA_SIGNED_NEXE_DIR")
        && userland_images_exist(&out)
    {
        embed_signed_nexes(&PathBuf::from(signed_dir), &out);
        return;
    }

    let target_dir = out.join("userland-target");
    build_userland_libraries(&cargo, &root, &target_dir);
    copy_rlibs(&target_dir.join(FREESTANDING_TARGET).join("release"), &out);

    let syscall_rlib = out.join("libnova_syscall.rlib");
    let terminal_rlib = out.join("libnova_terminal.rlib");
    let storage_rlib = out.join("libnova_storage.rlib");
    let filesystem_rlib = out.join("libnova_filesystem.rlib");
    let settings_rlib = out.join("libnova_settings.rlib");
    let accounts_rlib = out.join("libnova_accounts.rlib");
    let packages_rlib = out.join("libnova_packages.rlib");
    let compositor_rlib = out.join("libnova_compositor.rlib");
    let ui_rlib = out.join("libnova_ui.rlib");
    let installer_rlib = out.join("libnova_installer.rlib");
    let networking_rlib = out.join("libnova_networking.rlib");
    let audio_rlib = out.join("libnova_audio.rlib");
    let updates_rlib = out.join("libnova_updates.rlib");
    let recovery_rlib = out.join("libnova_recovery.rlib");
    let service_manager_rlib = out.join("libnova_service_manager.rlib");

    let remap = format!("--remap-path-prefix={}=/nova", root.display());
    build_rlib(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        "nova_userland_ui",
        &root.join("userland/libs/ui/src/lib.rs"),
        &remap,
        &[("nova_syscall", syscall_rlib.as_path())],
    );

    let terminal_linker = root.join("applications/terminal/linker.ld");
    let startup_linker = root.join("startup/linker.ld");
    let session_linker = root.join("services/session/linker.ld");
    let supervisor_linker = root.join("applications/terminal/linker.ld");

    // Lifecycle probes and Terminal variants first; the exit-test Terminal
    // variant embeds the probe ELF and spawns it while holding live ownership.
    build_image(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        "security_probe.elf",
        "nova_security_probe",
        root.join("tests/probes/terminal-security/src/main.rs"),
        &[],
        &remap,
        Some(MAX_SPAWN_PROBE_BYTES),
    );
    build_image(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        "survivor_probe.elf",
        "nova_survivor_probe",
        root.join("tests/probes/terminal-security/src/main.rs"),
        &["--cfg", "survivor_probe"],
        &remap,
        None,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        &[("nova_terminal", terminal_rlib.as_path())],
        "terminal.elf",
        "nova_terminal_app",
        root.join("applications/terminal/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        &[("nova_terminal", terminal_rlib.as_path())],
        "terminal_exit_test.elf",
        "nova_terminal_exit_test",
        root.join("applications/terminal/src/main.rs"),
        &["--cfg", "terminal_test_exit"],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        &[("nova_terminal", terminal_rlib.as_path())],
        "terminal_fault_test.elf",
        "nova_terminal_fault_test",
        root.join("applications/terminal/src/main.rs"),
        &["--cfg", "terminal_test_fault"],
        &remap,
    );

    build_service(
        &rustc,
        &root,
        &out,
        &startup_linker,
        &syscall_rlib,
        &[("nova_terminal", terminal_rlib.as_path())],
        "startup.elf",
        "nova_startup_app",
        root.join("startup/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &session_linker,
        &syscall_rlib,
        &[("nova_terminal", terminal_rlib.as_path())],
        "session.elf",
        "nova_session_service",
        root.join("services/session/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        &[
            ("nova_storage", storage_rlib.as_path()),
            ("nova_filesystem", filesystem_rlib.as_path()),
        ],
        "storage_service.elf",
        "nova_storage_service",
        root.join("services/storage/src/main.rs"),
        &[],
        &remap,
    );

    let mut supervisor_extra_args: Vec<&str> = Vec::new();
    if storage_probe_test {
        supervisor_extra_args.push("--cfg");
        supervisor_extra_args.push("storage_probe_test");
    }
    if storage_write_test {
        supervisor_extra_args.push("--cfg");
        supervisor_extra_args.push("storage_write_test");
    }
    build_service(
        &rustc,
        &root,
        &out,
        &supervisor_linker,
        &syscall_rlib,
        &[],
        "supervisor.elf",
        "nova_supervisor",
        root.join("services/supervisor/src/main.rs"),
        &supervisor_extra_args,
        &remap,
    );

    let display_linker = root.join("services/display/linker.ld");
    build_service(
        &rustc,
        &root,
        &out,
        &display_linker,
        &syscall_rlib,
        &[
            ("nova_compositor", compositor_rlib.as_path()),
            ("nova_ui", ui_rlib.as_path()),
        ],
        "display.elf",
        "nova_display_service",
        root.join("services/display/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/service-manager/linker.ld"),
        &syscall_rlib,
        &[("nova_service_manager", service_manager_rlib.as_path())],
        "service_manager.elf",
        "nova_service_manager",
        root.join("services/service-manager/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/device-manager/linker.ld"),
        &syscall_rlib,
        &[("nova_service_manager", service_manager_rlib.as_path())],
        "device_manager.elf",
        "nova_device_manager",
        root.join("services/device-manager/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/settings/linker.ld"),
        &syscall_rlib,
        &[
            ("nova_settings", settings_rlib.as_path()),
            ("nova_service_manager", service_manager_rlib.as_path()),
        ],
        "settings_service.elf",
        "nova_settings_service",
        root.join("services/settings/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/accounts/linker.ld"),
        &syscall_rlib,
        &[
            ("nova_accounts", accounts_rlib.as_path()),
            ("nova_service_manager", service_manager_rlib.as_path()),
        ],
        "accounts_service.elf",
        "nova_accounts_service",
        root.join("services/accounts/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/package/linker.ld"),
        &syscall_rlib,
        &[
            ("nova_packages", packages_rlib.as_path()),
            ("nova_service_manager", service_manager_rlib.as_path()),
        ],
        "package_service.elf",
        "nova_package_service",
        root.join("services/package/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/audio/linker.ld"),
        &syscall_rlib,
        &[("nova_audio", audio_rlib.as_path())],
        "audio_service.elf",
        "nova_audio_service",
        root.join("services/audio/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/network/linker.ld"),
        &syscall_rlib,
        &[("nova_networking", networking_rlib.as_path())],
        "network_service.elf",
        "nova_network_service",
        root.join("services/network/src/main.rs"),
        &[],
        &remap,
    );
    let service_linker = |directory: &str| {
        let local = root.join(format!("services/{directory}/linker.ld"));
        if local.is_file() {
            local
        } else {
            root.join("services/settings/linker.ld")
        }
    };
    build_service(
        &rustc,
        &root,
        &out,
        &service_linker("runtime-log"),
        &syscall_rlib,
        &[("nova_service_manager", service_manager_rlib.as_path())],
        "runtime_log_service.elf",
        "nova_runtime_log_service",
        root.join("services/runtime-log/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &service_linker("update"),
        &syscall_rlib,
        &[
            ("nova_updates", updates_rlib.as_path()),
            ("nova_service_manager", service_manager_rlib.as_path()),
        ],
        "update_service.elf",
        "nova_update_service",
        root.join("services/update/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &service_linker("recovery"),
        &syscall_rlib,
        &[
            ("nova_updates", updates_rlib.as_path()),
            ("nova_recovery", recovery_rlib.as_path()),
            ("nova_service_manager", service_manager_rlib.as_path()),
        ],
        "recovery_service.elf",
        "nova_recovery_service",
        root.join("services/recovery/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/installer/linker.ld"),
        &syscall_rlib,
        &[
            ("nova_terminal", terminal_rlib.as_path()),
            ("nova_installer", installer_rlib.as_path()),
            ("nova_storage", storage_rlib.as_path()),
            ("nova_updates", updates_rlib.as_path()),
        ],
        "installer_service.elf",
        "nova_installer_service",
        root.join("services/installer/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("services/setup/linker.ld"),
        &syscall_rlib,
        &[("nova_terminal", terminal_rlib.as_path())],
        "setup_service.elf",
        "nova_setup_service",
        root.join("services/setup/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("tests/apps/window-test/linker.ld"),
        &syscall_rlib,
        &[
            ("nova_compositor", compositor_rlib.as_path()),
            ("nova_ui", ui_rlib.as_path()),
            (
                "nova_userland_ui",
                out.join("libnova_userland_ui.rlib").as_path(),
            ),
        ],
        "window_test.elf",
        "nova_window_test",
        root.join("tests/apps/window-test/src/main.rs"),
        &[],
        &remap,
    );
    for (name, directory, crate_name) in [
        ("files", "files", "nova_files_app"),
        ("settings", "settings", "nova_settings_app"),
        (
            "system_monitor",
            "system-monitor",
            "nova_system_monitor_app",
        ),
        (
            "package_manager",
            "package-manager",
            "nova_package_manager_app",
        ),
        ("help", "help", "nova_help_app"),
    ] {
        build_service(
            &rustc,
            &root,
            &out,
            &root.join(format!("applications/{directory}/linker.ld")),
            &syscall_rlib,
            &[
                ("nova_compositor", compositor_rlib.as_path()),
                ("nova_terminal", terminal_rlib.as_path()),
            ],
            &format!("{name}.elf"),
            crate_name,
            root.join(format!("applications/{directory}/src/main.rs")),
            &[],
            &remap,
        );
    }

    build_service(
        &rustc,
        &root,
        &out,
        &terminal_linker,
        &syscall_rlib,
        &[],
        "storage_probe.elf",
        "nova_storage_probe",
        root.join("tests/probes/storage-probe/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("tests/probes/storage-write-probe/linker.ld"),
        &syscall_rlib,
        &[],
        "ipc_queue_probe.elf",
        "nova_ipc_queue_probe",
        root.join("tests/probes/ipc-queue-probe/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("tests/probes/storage-write-probe/linker.ld"),
        &syscall_rlib,
        &[],
        "storage_write_probe.elf",
        "nova_storage_write_probe",
        root.join("tests/probes/storage-write-probe/src/main.rs"),
        &[],
        &remap,
    );
    build_service(
        &rustc,
        &root,
        &out,
        &root.join("tests/probes/nexe-probe/linker.ld"),
        &syscall_rlib,
        &[],
        "nexe_probe.elf",
        "nova_nexe_probe",
        root.join("tests/probes/nexe-probe/src/main.rs"),
        &[],
        &remap,
    );
    export_signing_payloads(&out);
    if let Some(signed_dir) = env::var_os("NOVA_SIGNED_NEXE_DIR") {
        embed_signed_nexes(&PathBuf::from(signed_dir), &out);
    }
}

/// Returns true when every ring-3 image that this build script emits already
/// exists in `out` from the first production-build pass.
fn userland_images_exist(out: &Path) -> bool {
    const IMAGES: &[&str] = &[
        "security_probe.elf",
        "survivor_probe.elf",
        "storage_probe.elf",
        "ipc_queue_probe.elf",
        "storage_write_probe.elf",
        "nexe_probe.elf",
        "terminal.elf",
        "terminal_exit_test.elf",
        "terminal_fault_test.elf",
        "startup.elf",
        "session.elf",
        "storage_service.elf",
        "supervisor.elf",
        "display.elf",
        "service_manager.elf",
        "device_manager.elf",
        "settings_service.elf",
        "accounts_service.elf",
        "package_service.elf",
        "audio_service.elf",
        "network_service.elf",
        "runtime_log_service.elf",
        "update_service.elf",
        "recovery_service.elf",
        "installer_service.elf",
        "setup_service.elf",
        "window_test.elf",
        "files.elf",
        "settings.elf",
        "system_monitor.elf",
        "package_manager.elf",
        "help.elf",
    ];
    IMAGES.iter().all(|name| out.join(name).is_file())
}

/// Copies the signed `.nexe` containers produced by the ISO builder into
/// `OUT_DIR/signed_nexe` and enables `cfg(nova_signed_nexe)`. The kernel then
/// verifies these exact containers against the embedded trust root before
/// spawning their payloads.
fn embed_signed_nexes(staging_root: &Path, out: &Path) {
    const SIGNED_IMAGES: &[(&str, &str)] = &[
        ("startup.nexe", "startup.nexe"),
        ("system/setup.nexe", "setup.nexe"),
        ("system/installer.nexe", "installer.nexe"),
        ("system/apps/org.nova.terminal.nexe", "terminal.nexe"),
        ("system/apps/org.nova.settings.nexe", "settings.nexe"),
        ("system/apps/org.nova.help.nexe", "help.nexe"),
        ("system/apps/org.nova.files.nexe", "files.nexe"),
        (
            "system/apps/org.nova.system-monitor.nexe",
            "system_monitor.nexe",
        ),
        (
            "system/apps/org.nova.package-manager.nexe",
            "package_manager.nexe",
        ),
        ("../built-embedded/window-test.nexe", "window_test.nexe"),
    ];
    let destination = out.join("signed_nexe");
    fs::create_dir_all(&destination).unwrap_or_else(|error| {
        panic!(
            "create signed nexe output directory {}: {error}",
            destination.display()
        )
    });
    for &(relative, output_name) in SIGNED_IMAGES {
        let source = if let Some(extra) = relative.strip_prefix("../built-embedded/") {
            staging_root.join("built-embedded").join(extra)
        } else {
            staging_root.join("built").join(relative)
        };
        let bytes = fs::read(&source)
            .unwrap_or_else(|error| panic!("read signed container {}: {error}", source.display()));
        assert!(
            !bytes.is_empty() && bytes.len() <= 512 * 1024,
            "signed container {} is outside the kernel embed budget: {} bytes",
            source.display(),
            bytes.len()
        );
        let target = destination.join(output_name);
        fs::write(&target, &bytes)
            .unwrap_or_else(|error| panic!("write signed container {}: {error}", target.display()));
        println!("cargo:rerun-if-changed={}", source.display());
    }
    println!("cargo:rustc-cfg=nova_signed_nexe");
}

/// Copies the ring-3 ELF payloads used for signed `.nexe` ISO packaging into
/// a caller-selected directory. Normal builds do not set the variable; the
/// ISO builder sets it and signs these exact bytes with the external key.
fn export_signing_payloads(out: &Path) {
    let Some(destination) = env::var_os("NOVA_PAYLOAD_EXPORT_DIR") else {
        return;
    };
    let destination = PathBuf::from(destination);
    fs::create_dir_all(&destination).unwrap_or_else(|error| {
        panic!(
            "create payload export directory {}: {error}",
            destination.display()
        )
    });
    for name in [
        "startup.elf",
        "setup_service.elf",
        "installer_service.elf",
        "terminal.elf",
        "settings.elf",
        "system_monitor.elf",
        "package_manager.elf",
        "files.elf",
        "help.elf",
        "window_test.elf",
    ] {
        let source = out.join(name);
        let target = destination.join(name);
        fs::copy(&source, &target)
            .unwrap_or_else(|error| panic!("copy payload {}: {error}", source.display()));
    }
}

fn build_userland_libraries(cargo: &str, root: &Path, target_dir: &Path) {
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .arg("build")
        .arg("--release")
        .arg("--lib")
        .arg("--target")
        .arg(FREESTANDING_TARGET)
        .arg("--target-dir")
        .arg(target_dir)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env(
            "RUSTFLAGS",
            "-C relocation-model=static -C code-model=large --cfg curve25519_dalek_backend=\"serial\" --cfg feature=\"force-soft\"",
        );
    for package in USERLAND_LIBRARIES {
        command.arg("-p").arg(package);
    }
    let status = command
        .status()
        .expect("run Cargo for the freestanding userland libraries");
    assert!(
        status.success(),
        "freestanding userland library build failed"
    );
}

fn copy_rlibs(source: &Path, destination: &Path) {
    copy_rlibs_depth(source, destination, 0);
}

fn copy_rlibs_depth(source: &Path, destination: &Path, depth: usize) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(source) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_rlibs_depth(&path, destination, depth + 1);
        } else if path.extension().and_then(|value| value.to_str()) == Some("rlib") {
            let Some(name) = path.file_name() else {
                continue;
            };
            let target = destination.join(name);
            fs::copy(&path, &target)
                .unwrap_or_else(|error| panic!("copy rlib {}: {error}", path.display()));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_service(
    rustc: &str,
    root: &Path,
    out: &Path,
    linker: &Path,
    syscall_rlib: &Path,
    externs: &[(&str, &Path)],
    output_name: &str,
    crate_name: &str,
    source: PathBuf,
    extra_args: &[&str],
    remap: &str,
) {
    compile_image(
        rustc,
        FREESTANDING_TARGET,
        root,
        out,
        linker,
        syscall_rlib,
        externs,
        output_name,
        crate_name,
        source,
        extra_args,
        remap,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn build_image(
    rustc: &str,
    target: &str,
    root: &Path,
    out: &Path,
    linker: &Path,
    syscall_rlib: &Path,
    output_name: &str,
    crate_name: &str,
    source: PathBuf,
    extra_args: &[&str],
    remap: &str,
    max_size: Option<u64>,
) {
    compile_image(
        rustc,
        target,
        root,
        out,
        linker,
        syscall_rlib,
        &[],
        output_name,
        crate_name,
        source,
        extra_args,
        remap,
        max_size,
    );
}

#[allow(clippy::too_many_arguments)]
fn compile_image(
    rustc: &str,
    target: &str,
    _root: &Path,
    out: &Path,
    linker: &Path,
    syscall_rlib: &Path,
    externs: &[(&str, &Path)],
    output_name: &str,
    crate_name: &str,
    source: PathBuf,
    extra_args: &[&str],
    remap: &str,
    max_size: Option<u64>,
) {
    let elf = out.join(output_name);
    let mut command = Command::new(rustc);
    command
        .arg("--edition=2024")
        .arg("--target")
        .arg(target)
        .args(["-C", "opt-level=2"])
        .args(["-C", "debuginfo=0"])
        .args(["-C", "strip=symbols"])
        .args(["-C", "panic=abort"])
        .args(["-C", "relocation-model=static"])
        .args(["-C", "code-model=large"])
        .args(["-C", "linker=rust-lld"])
        .args(["-C", "codegen-units=1"])
        .arg(remap)
        .args(extra_args)
        .arg("-C")
        .arg(format!("link-arg=-T{}", linker.display()))
        .args(["-C", "link-arg=-nostdlib"])
        .arg("--crate-name")
        .arg(crate_name)
        .arg("--crate-type")
        .arg("bin")
        .arg("--extern")
        .arg(format!("nova_syscall={}", syscall_rlib.display()));

    for (name, path) in externs {
        command
            .arg("--extern")
            .arg(format!("{name}={}", path.display()));
    }

    let status = command
        .arg("-L")
        .arg(format!("dependency={}", out.display()))
        .arg("-o")
        .arg(&elf)
        .arg(source)
        .status()
        .expect("run rustc for a ring-3 userland ELF");

    assert!(
        status.success(),
        "ring-3 ELF build failed for {output_name}"
    );
    check_elf_image(&elf, output_name);

    if let Some(limit) = max_size {
        let size = fs::metadata(&elf)
            .unwrap_or_else(|_| panic!("missing built ELF {output_name}"))
            .len();
        assert!(
            size <= limit,
            "{output_name} exceeds its size limit: {size} > {limit}"
        );
    }
}

fn check_elf_image(elf: &Path, output_name: &str) {
    let data = fs::read(elf).unwrap_or_else(|_| panic!("missing built ELF {output_name}"));
    assert!(
        data.len() >= 64,
        "{output_name} is too short for an ELF64 header: {} bytes",
        data.len()
    );
    assert!(
        data.starts_with(b"ELF"),
        "{output_name} is not an ELF image"
    );
    assert_eq!(data[4], 2, "{output_name} is not 64-bit ELF");
    assert_eq!(data[5], 1, "{output_name} is not little-endian ELF");
    let elf_type = u16::from_le_bytes([data[16], data[17]]);
    assert_eq!(
        elf_type, 2,
        "{output_name} is not an ELF executable (e_type={elf_type})"
    );
    let machine = u16::from_le_bytes([data[18], data[19]]);
    assert_eq!(
        machine, 62,
        "{output_name} is not an x86-64 ELF binary (e_machine={machine})"
    );
    let size = data.len() as u64;
    assert!(
        size > 0 && size <= MAX_IMAGE_BYTES,
        "{output_name} size is outside the loader budget: {size}"
    );
}

#[allow(clippy::too_many_arguments)]
fn build_rlib(
    rustc: &str,
    target: &str,
    root: &Path,
    out: &Path,
    name: &str,
    source: &Path,
    remap: &str,
    externs: &[(&str, &Path)],
) {
    let output = out.join(format!("lib{name}.rlib"));
    let mut command = Command::new(rustc);
    command
        .arg("--edition=2024")
        .arg("--target")
        .arg(target)
        .args(["-C", "opt-level=2"])
        .args(["-C", "debuginfo=0"])
        .args(["-C", "panic=abort"])
        .args(["-C", "codegen-units=1"])
        .arg(remap)
        .arg("--crate-name")
        .arg(name)
        .arg("--crate-type")
        .arg("rlib");

    for (extern_name, path) in externs {
        command
            .arg("--extern")
            .arg(format!("{extern_name}={}", path.display()));
    }

    let status = command
        .arg("-L")
        .arg(format!("dependency={}", out.display()))
        .arg("-o")
        .arg(&output)
        .arg(source)
        .current_dir(root)
        .status()
        .expect("run rustc for userland dependency");

    assert!(
        status.success(),
        "userland dependency {name} failed to build"
    );
}
