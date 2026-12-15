# NOVA OS Architecture Diagram

This page is the editable Mermaid version of the architecture diagram. The
interactive version is on [GitDiagram](https://gitdiagram.com/pandagamerteen08/nova-os-forge?utm_source=readme&utm_medium=badge).

The diagram is a system map, not a call graph. Solid arrows show the main boot
and runtime path. Dotted arrows show supporting relationships. The storage path
is read-only and reaches FAT root and subdirectory enumeration with short and
long filenames, resolves absolute paths with early-stop lookup, and streams
regular file contents through `FileReader`, and exposes a validated read-only
FAT mount boundary with bounded generation-checked handles. Mounting exists
only through that bounded layer (and only in the block-test path with a
disposable disk); it does not provide a general VFS or write storage.

## GitDiagram freshness

GitDiagram stores a cached diagram. Its public documentation states that the
diagram shows the repository as it was when it was made and that **Regenerate**
in the page menu draws a fresh one. It has no GitHub App, webhook, API or other
supported automatic refresh after commits. Its MCP server is read-only.

After each engineering commit:

1. Open the GitDiagram page for this repository.
2. Check the repository name and the generated date.
3. Regenerate only when the source structure changed and the diagram is stale.
4. Verify the main components and their file links after regeneration.

Do not regenerate a diagram that is already current. Do not add an external
service, token, self-hosted instance or credential without owner approval.

## Hosted diagram state

The hosted diagram was regenerated through the page's **Regenerate** action on
2026-12-15. GitDiagram shows its own date (`Dec 14, 2026`) in its time zone.
The regenerated diagram is version 2, names 17 parts and includes "Disk and
partitions" and "FAT filesystem" (`fat.rs`). It does not show the FAT table and
chain or the directory code as separate parts. It is a coarse AI overview that
reads a sample of files, not a substitute for this page. The hosted version
predates the file-content reading, path-resolution, mount, PS/2 keyboard,
logging and concurrent user-preemption milestones. The editable Mermaid source
below is the detailed map and is updated with each milestone.

## Theme behavior

GitHub renders Mermaid with the reader's active theme. This source sets no fixed
background, fill or text colors. Light, dark and high-contrast modes use
GitHub's own colors.

```mermaid
%% GitHub supplies the theme. Do not add fixed fill or text colors.
flowchart TD

subgraph group_boot["Boot and Platform"]
  node_kernel_entry["Kernel Entry<br/>[main.rs]"]
  node_serial["Serial Diagnostics<br/>[serial.rs]"]
  node_logging["Kernel Logging Sink<br/>[logging.rs]"]
  node_acpi["ACPI Discovery<br/>[madt.rs]"]
end

subgraph group_memory["Memory and CPU"]
  node_memory_validation["Memory Validation<br/>[lib.rs]"]
  node_frame_allocator["Frame Allocation<br/>[frame.rs]"]
  node_page_tables["Owned Page Tables<br/>[table.rs]"]
  node_cpu_platform["x86 Platform<br/>[mod.rs]"]
end

subgraph group_execution["Interrupts and Execution"]
  node_interrupts["Interrupt Routing<br/>[lib.rs]"]
  node_scheduler["Preemptive Scheduler<br/>[lib.rs]"]
  node_processes["Process Management<br/>[lib.rs]"]
  node_elf_loader["ELF64 Loading<br/>[lib.rs]"]
  node_syscalls["Syscall Entry<br/>[lib.rs]"]
  node_user_sched["Concurrent User Preemption<br/>[user_sched.rs]"]
end

subgraph group_devices["Devices and Display"]
  node_pci["PCI Enumeration<br/>[pci.rs]"]
  node_edu_driver["EDU Device Driver<br/>[edu.rs]"]
  node_keyboard["PS/2 Keyboard<br/>[keyboard.rs]"]
  node_graphics["Framebuffer Graphics<br/>[lib.rs]"]
end

subgraph group_storage["Read-only Storage"]
  node_ata["Read-only ATA<br/>[ata.rs]"]
  node_gpt["GPT Validation<br/>[gpt.rs]"]
  node_partition["Bounded Partition<br/>[partition.rs]"]
  node_fat["FAT Metadata<br/>[fat.rs]"]
  node_fat_table["FAT Table and Chains<br/>[fat.rs]"]
  node_fat_directories["FAT Directories and Long Names<br/>[directory.rs]"]
  node_fat_paths["FAT Path Resolution<br/>[path.rs]"]
  node_fat_files["FAT File Reading<br/>[file.rs]"]
  node_fat_mount["Read-only FAT Mount<br/>[mount.rs]"]
  node_block_disk[("Block Device")]
end

node_bootloader(("UEFI / Limine"))

node_bootloader -->|"boots"| node_kernel_entry
node_kernel_entry -->|"initializes"| node_serial
node_kernel_entry -->|"initializes"| node_logging
node_kernel_entry -.->|"runs"| node_user_sched
node_kernel_entry -->|"initializes"| node_cpu_platform
node_kernel_entry -.->|"validates"| node_memory_validation
node_kernel_entry -.->|"discovers"| node_acpi
node_kernel_entry -->|"initializes"| node_interrupts
node_kernel_entry -->|"starts"| node_scheduler
node_kernel_entry -->|"starts"| node_processes
node_memory_validation -.->|"informs"| node_frame_allocator
node_frame_allocator -.->|"backs"| node_page_tables
node_page_tables -.->|"isolates"| node_processes
node_processes -.->|"loads"| node_elf_loader
node_processes -.->|"uses"| node_syscalls
node_interrupts -.->|"preempts"| node_scheduler
node_interrupts -.->|"preempts"| node_user_sched
node_kernel_entry -.->|"enumerates"| node_pci
node_kernel_entry -->|"registers"| node_edu_driver
node_kernel_entry -->|"tests IRQ1"| node_keyboard
node_kernel_entry -.->|"presents"| node_graphics
node_ata -->|"reads"| node_block_disk
node_ata -->|"provides blocks"| node_gpt
node_gpt -->|"bounds"| node_partition
node_partition -->|"provides view"| node_fat
node_fat -->|"supplies entries"| node_fat_table
node_fat_table -->|"enumerates"| node_fat_directories
node_fat_directories -->|"resolves"| node_fat_paths
node_fat_paths -->|"opens entries"| node_fat_files
node_fat_files -->|"streams via handles"| node_fat_mount

click node_kernel_entry "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/main.rs"
click node_serial "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/serial.rs"
click node_logging "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/logging.rs"
click node_acpi "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/acpi/src/madt.rs"
click node_memory_validation "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/memory/src/lib.rs"
click node_frame_allocator "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/memory/src/frame.rs"
click node_page_tables "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/memory/src/paging/table.rs"
click node_cpu_platform "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/arch/x86_64/mod.rs"
click node_interrupts "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/irq/src/lib.rs"
click node_scheduler "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/sched/src/lib.rs"
click node_processes "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/process/src/lib.rs"
click node_elf_loader "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/elf/src/lib.rs"
click node_syscalls "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/syscall/src/lib.rs"
click node_user_sched "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/user_sched.rs"
click node_pci "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/drivers/src/pci.rs"
click node_edu_driver "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/drivers/edu.rs"
click node_keyboard "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/drivers/keyboard.rs"
click node_graphics "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/graphics/src/lib.rs"
click node_ata "https://github.com/pandagamerteen08/nova-os-forge/blob/main/kernel/src/drivers/ata.rs"
click node_gpt "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/storage/src/gpt.rs"
click node_partition "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/storage/src/partition.rs"
click node_fat "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/storage/src/fat.rs"
click node_fat_table "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/filesystem/src/fat.rs"
click node_fat_directories "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/filesystem/src/fat/directory.rs"
click node_fat_paths "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/filesystem/src/fat/path.rs"
click node_fat_files "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/filesystem/src/fat/file.rs"
click node_fat_mount "https://github.com/pandagamerteen08/nova-os-forge/blob/main/crates/filesystem/src/fat/mount.rs"
```

[Back to top](#nova-os-architecture-diagram)
