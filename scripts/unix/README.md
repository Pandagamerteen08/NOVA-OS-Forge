# Linux, Unix, and macOS scripts

These scripts run on **Linux, Unix, and macOS**. They also work in FreeBSD and Git Bash on Windows.

Use `sh` to start them. The main entry point is `nova.sh`.

## Main commands

```sh
sh scripts/unix/nova.sh env
sh scripts/unix/nova.sh check
sh scripts/unix/nova.sh test
sh scripts/unix/nova.sh format
sh scripts/unix/nova.sh build
sh scripts/unix/nova.sh boot-test --all
sh scripts/unix/nova.sh vm
sh scripts/unix/nova.sh verify
sh scripts/unix/nova.sh clean --preview
```

## Short scripts

Each file is a small wrapper around `nova.sh`:

| Script | Task |
| --- | --- |
| `build.sh` | Build the candidate ISO |
| `boot-test.sh` | Boot a candidate ISO entry in QEMU |
| `check.sh` | Run the repository checks |
| `check-all.sh` | Run the full host gate |
| `clean.sh` | Remove disposable staging |
| `env.sh` | Check host tools and files |
| `format.sh` | Check or apply Rust formatting |
| `languages.sh` | Write or check the language summary |
| `promote.sh` | Promote a validated candidate |
| `report.sh` | Report host toolchains |
| `run-host-checks.sh` | Run tests, Clippy, Python syntax and whitespace |
| `test.sh` | Run the workspace tests |
| `verify.sh` | Verify the repository structure |
| `vm.sh` | Open the graphical QEMU virtual machine |

Put new Linux, Unix, and macOS scripts in this folder.

[Back to top](#linux-unix-and-macos-scripts)
