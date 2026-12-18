//! Builds the embedded native NOVA services, Terminal and test-probe ELFs.
//!
//! The host toolchain compiles `no_std` rlibs (`nova_syscall` and
//! `nova_terminal`) and links static `x86_64-unknown-none` ELFs. The kernel
//! embeds the bytes with `include_bytes!` and loads them through its normal
//! ring-3 ELF loader. The normal Terminal image is always built; the two
//! lifecycle test variants compile the same Terminal source with a test-only
//! `cfg`, and the security probe is a separate small ring-3 program.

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

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let root = manifest.parent().expect("workspace root").to_path_buf();
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rustc = env::var("RUSTC").unwrap_or_else(|_| String::from("rustc"));
    let cargo_target = env::var("TARGET").expect("target triple");
    let storage_probe_test = env::var_os("CARGO_FEATURE_STORAGE_PROBE_TEST").is_some();
    assert_eq!(
        cargo_target, FREESTANDING_TARGET,
        "nova-kernel must be built for {FREESTANDING_TARGET}, not {cargo_target}; pass --target {FREESTANDING_TARGET}"
    );

    for path in [
        root.join("kernel/build.rs"),
        root.join("crates/terminal/src/lib.rs"),
        root.join("crates/terminal/src/info.rs"),
        root.join("crates/terminal/src/parser.rs"),
        root.join("crates/terminal/src/registry.rs"),
        root.join("crates/terminal/src/session.rs"),
        root.join("crates/terminal/src/screen.rs"),
        root.join("crates/terminal/src/editor.rs"),
        root.join("crates/terminal/src/history.rs"),
        root.join("crates/terminal/src/font.rs"),
        root.join("crates/syscall/src/lib.rs"),
        root.join("applications/terminal/src/main.rs"),
        root.join("tests/probes/terminal-security/src/main.rs"),
        root.join("applications/terminal/linker.ld"),
        root.join("startup/linker.ld"),
        root.join("startup/src/main.rs"),
        root.join("startup/src/protocol.rs"),
        root.join("services/session/linker.ld"),
        root.join("services/session/src/main.rs"),
        root.join("services/storage/src/main.rs"),
        root.join("tests/probes/storage-probe/src/main.rs"),
        root.join("services/supervisor/src/main.rs"),
        root.join("crates/storage/src/lib.rs"),
        root.join("crates/storage/src/fat.rs"),
        root.join("crates/storage/src/gpt.rs"),
        root.join("crates/storage/src/partition.rs"),
        root.join("crates/storage/src/range.rs"),
        root.join("crates/filesystem/src/lib.rs"),
        root.join("crates/filesystem/src/fat.rs"),
        root.join("crates/filesystem/src/fat/directory.rs"),
        root.join("crates/filesystem/src/fat/file.rs"),
        root.join("crates/filesystem/src/fat/mount.rs"),
        root.join("crates/filesystem/src/fat/path.rs"),
    ] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_STORAGE_PROBE_TEST");

    let remap = format!("--remap-path-prefix={}=/nova", root.display());

    build_rlib(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        "nova_syscall",
        &root.join("crates/syscall/src/lib.rs"),
        &remap,
        &[],
    );
    build_rlib(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        "nova_terminal",
        &root.join("crates/terminal/src/lib.rs"),
        &remap,
        &[],
    );
    build_rlib(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        "nova_storage",
        &root.join("crates/storage/src/lib.rs"),
        &remap,
        &[],
    );
    let storage_rlib = out.join("libnova_storage.rlib");
    build_rlib(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        "nova_filesystem",
        &root.join("crates/filesystem/src/lib.rs"),
        &remap,
        &[("nova_storage", storage_rlib.as_path())],
    );

    let syscall_rlib = out.join("libnova_syscall.rlib");
    let terminal_rlib = out.join("libnova_terminal.rlib");
    let filesystem_rlib = out.join("libnova_filesystem.rlib");
    let linker = root.join("applications/terminal/linker.ld");

    // Build the probe and survivor first: the exit-test Terminal variant
    // embeds the probe ELF and spawns it while holding live ownership.
    build_probe_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
        &syscall_rlib,
        "security_probe.elf",
        "nova_security_probe",
        &[],
        &remap,
    );
    build_probe_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
        &syscall_rlib,
        "survivor_probe.elf",
        "nova_survivor_probe",
        &["--cfg", "survivor_probe"],
        &remap,
    );
    build_terminal_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
        &syscall_rlib,
        &terminal_rlib,
        "terminal.elf",
        "nova_terminal_app",
        &[],
        &remap,
    );
    build_terminal_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
        &syscall_rlib,
        &terminal_rlib,
        "terminal_exit_test.elf",
        "nova_terminal_exit_test",
        &["--cfg", "terminal_test_exit"],
        &remap,
    );
    build_terminal_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
        &syscall_rlib,
        &terminal_rlib,
        "terminal_fault_test.elf",
        "nova_terminal_fault_test",
        &["--cfg", "terminal_test_fault"],
        &remap,
    );
    let startup_linker = root.join("startup/linker.ld");
    build_service_elf(
        &rustc,
        FREESTANDING_TARGET,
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
    let session_linker = root.join("services/session/linker.ld");
    build_service_elf(
        &rustc,
        FREESTANDING_TARGET,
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
    build_service_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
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
    if storage_probe_test {
        build_service_elf(
            &rustc,
            FREESTANDING_TARGET,
            &root,
            &out,
            &linker,
            &syscall_rlib,
            &[],
            "storage_probe.elf",
            "nova_storage_probe",
            root.join("tests/probes/storage-probe/src/main.rs"),
            &[],
            &remap,
        );
    }
    let supervisor_extra_args: &[&str] = if storage_probe_test {
        &["--cfg", "storage_probe_test"]
    } else {
        &[]
    };
    build_service_elf(
        &rustc,
        FREESTANDING_TARGET,
        &root,
        &out,
        &linker,
        &syscall_rlib,
        &[],
        "supervisor.elf",
        "nova_supervisor",
        root.join("services/supervisor/src/main.rs"),
        supervisor_extra_args,
        &remap,
    );
}

#[allow(clippy::too_many_arguments)]
fn build_service_elf(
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
        .expect("run rustc for a service userland ELF");

    assert!(status.success(), "service userland ELF build failed");

    check_elf_image(&elf, output_name);
}

#[allow(clippy::too_many_arguments)]
fn build_terminal_elf(
    rustc: &str,
    target: &str,
    root: &Path,
    out: &Path,
    linker: &Path,
    syscall_rlib: &Path,
    terminal_rlib: &Path,
    output_name: &str,
    crate_name: &str,
    extra_args: &[&str],
    remap: &str,
) {
    let elf = out.join(output_name);
    let status = Command::new(rustc)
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
        .arg(format!("nova_terminal={}", terminal_rlib.display()))
        .arg("--extern")
        .arg(format!("nova_syscall={}", syscall_rlib.display()))
        .arg("-L")
        .arg(format!("dependency={}", out.display()))
        .arg("-o")
        .arg(&elf)
        .arg(root.join("applications/terminal/src/main.rs"))
        .status()
        .expect("run rustc for the Terminal ELF");

    assert!(status.success(), "Terminal userland ELF build failed");

    check_elf_image(&elf, output_name);
}

#[allow(clippy::too_many_arguments)]
fn build_probe_elf(
    rustc: &str,
    target: &str,
    root: &Path,
    out: &Path,
    linker: &Path,
    syscall_rlib: &Path,
    output_name: &str,
    crate_name: &str,
    extra_args: &[&str],
    remap: &str,
) {
    let elf = out.join(output_name);
    let status = Command::new(rustc)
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
        .arg(format!("nova_syscall={}", syscall_rlib.display()))
        .arg("-L")
        .arg(format!("dependency={}", out.display()))
        .arg("-o")
        .arg(&elf)
        .arg(root.join("tests/probes/terminal-security/src/main.rs"))
        .status()
        .expect("run rustc for the security probe ELF");

    assert!(status.success(), "security probe userland ELF build failed");

    check_elf_image(&elf, output_name);

    if output_name == "security_probe.elf" {
        let size = fs::metadata(&elf)
            .unwrap_or_else(|_| panic!("missing built ELF {output_name}"))
            .len();
        assert!(
            size <= MAX_SPAWN_PROBE_BYTES,
            "{output_name} exceeds the SYS_SPAWN limit: {size} > {MAX_SPAWN_PROBE_BYTES}"
        );
    }
}

fn check_elf_image(elf: &Path, output_name: &str) {
    check_elf_header(elf, output_name);
    check_image_size(elf, output_name);
}

fn check_elf_header(elf: &Path, output_name: &str) {
    let data = fs::read(elf).unwrap_or_else(|_| panic!("missing built ELF {output_name}"));
    assert!(
        data.len() >= 20,
        "{output_name} is too short for an ELF64 header: {} bytes",
        data.len()
    );
    assert!(
        data.starts_with(b"\x7fELF"),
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
}

fn check_image_size(elf: &Path, output_name: &str) {
    let size = fs::metadata(elf)
        .unwrap_or_else(|_| panic!("missing built ELF {output_name}"))
        .len();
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
