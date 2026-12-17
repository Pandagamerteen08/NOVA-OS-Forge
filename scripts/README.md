# NOVA OS scripts

This folder holds the development scripts.

## Platform folders

- `unix/` holds scripts for **Linux, Unix, and macOS**. They also work in FreeBSD and Git Bash.
- `windows/` holds scripts for **Windows**.

Do not add a launcher script to this folder. Put it in `unix/` or `windows/`.

The root of `scripts/` contains this README, `unix/` and `windows/`; there is no `.gitkeep`. The shared Python code is in the top-level `core/` folder, outside this folder.

## Main entry points

Linux, Unix, and macOS:

```sh
sh scripts/unix/nova.sh --help
```

Windows:

```powershell
.\scripts\windows\nova.ps1 --help
```

Each platform folder has its own README. The shared code has its own README in `../core/`.

[Back to top](#nova-os-scripts)
