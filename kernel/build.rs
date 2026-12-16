//! Builds the embedded native NOVA Terminal user-space ELF.
//!
//! The host toolchain compiles two `no_std` rlibs (`nova_syscall` and
//! `nova_terminal`) and links the Terminal entry point as a static
//! `x86_64-unknown-none` ELF. The kernel embeds the bytes with
//! `include_bytes!` and loads them through its normal ring-3 ELF loader.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let root = manifest.parent().expect("workspace root").to_path_buf();
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rustc = env::var("RUSTC").unwrap_or_else(|_| String::from("rustc"));
    let target = env::var("TARGET").expect("target triple");

    for path in [
        root.join("kernel/build.rs"),
        root.join("crates/terminal/src/lib.rs"),
        root.join("crates/terminal/src/parser.rs"),
        root.join("crates/terminal/src/registry.rs"),
        root.join("crates/terminal/src/session.rs"),
        root.join("crates/terminal/src/screen.rs"),
        root.join("crates/terminal/src/editor.rs"),
        root.join("crates/terminal/src/history.rs"),
        root.join("crates/terminal/src/font.rs"),
        root.join("crates/syscall/src/lib.rs"),
        root.join("userland/terminal/src/main.rs"),
        root.join("userland/terminal/linker.ld"),
    ] {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    let remap = format!("--remap-path-prefix={}=/nova", root.display());

    build_rlib(
        &rustc,
        &target,
        &root,
        &out,
        "nova_syscall",
        &root.join("crates/syscall/src/lib.rs"),
        &remap,
    );
    build_rlib(
        &rustc,
        &target,
        &root,
        &out,
        "nova_terminal",
        &root.join("crates/terminal/src/lib.rs"),
        &remap,
    );

    let syscall_rlib = out.join("libnova_syscall.rlib");
    let terminal_rlib = out.join("libnova_terminal.rlib");
    let elf = out.join("terminal.elf");

    let status = Command::new(&rustc)
        .arg("--edition=2024")
        .arg("--target")
        .arg(&target)
        .args(["-C", "opt-level=2"])
        .args(["-C", "debuginfo=0"])
        .args(["-C", "strip=symbols"])
        .args(["-C", "panic=abort"])
        .args(["-C", "relocation-model=static"])
        .args(["-C", "code-model=large"])
        .args(["-C", "codegen-units=1"])
        .arg(&remap)
        .arg("-C")
        .arg(format!(
            "link-arg=-T{}",
            root.join("userland/terminal/linker.ld").display()
        ))
        .args(["-C", "link-arg=-nostdlib"])
        .arg("--crate-name")
        .arg("nova_terminal_app")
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
        .arg(root.join("userland/terminal/src/main.rs"))
        .status()
        .expect("run rustc for the Terminal ELF");

    assert!(status.success(), "Terminal userland ELF build failed");

    let size = fs::metadata(&elf).expect("Terminal ELF metadata").len();
    assert!(
        size > 0 && size <= 512 * 1024,
        "Terminal ELF size is outside the loader budget: {size}"
    );
}

fn build_rlib(
    rustc: &str,
    target: &str,
    root: &Path,
    out: &Path,
    name: &str,
    source: &Path,
    remap: &str,
) {
    let output = out.join(format!("lib{name}.rlib"));
    let status = Command::new(rustc)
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
        .arg("rlib")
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
