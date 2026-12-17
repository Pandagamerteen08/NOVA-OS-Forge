# Windows scripts

These scripts run on **Windows** with PowerShell.

The main entry point is `nova.ps1`. All task scripts are thin wrappers over
`nova.ps1` and the shared `core/cli.py`; they forward arguments and the exit
code without duplicating logic.

## Main commands

```powershell
.\scripts\windows\nova.ps1 env
.\scripts\windows\nova.ps1 check
.\scripts\windows\nova.ps1 test
.\scripts\windows\nova.ps1 format
.\scripts\windows\nova.ps1 build
.\scripts\windows\nova.ps1 boot-test --all
.\scripts\windows\nova.ps1 vm
.\scripts\windows\nova.ps1 verify
.\scripts\windows\nova.ps1 clean --preview
```

## Task scripts

| Script | Task |
| --- | --- |
| `Build-NOVA.ps1` | Build the candidate ISO |
| `Check-Environment.ps1` | Check host tools and files |
| `Check-Workspace.ps1` | Check the host and freestanding workspaces |
| `Clean.ps1` | Remove disposable staging and legacy logs/reports |
| `Format.ps1` | Check or apply Rust formatting |
| `Report-Toolchains.ps1` | Report host toolchains and required-tool status |
| `Run-NOVA-VM.ps1` | Open the graphical QEMU virtual machine |
| `Test-NOVA.ps1` | Boot a candidate ISO entry in QEMU |
| `Test.ps1` | Run the workspace tests |
| `Verify-Project.ps1` | Verify the repository structure and references |

Put new Windows scripts in this folder.

[Back to top](#windows-scripts)
