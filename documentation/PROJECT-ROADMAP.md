# NOVA OS Development Roadmap (superseded)

**Superseded.** The architecture direction and phase table live in
[`MASTER-ARCHITECTURE-AND-ROADMAP.md`](MASTER-ARCHITECTURE-AND-ROADMAP.md),
section 10. The detailed subsystem milestones, dependencies, tests and exit
criteria live in [`../ROADMAP.md`](../ROADMAP.md).

This file is kept as a short historical pointer. It is not a second roadmap and
must not be treated as the current plan.

Historic content from this file that is worth keeping:

- The roadmap was written as a sequence of engineering milestones, not dates.
- It placed graphics entirely after memory, interrupts and storage.
- It used "NOVA Explorer", "NOVA Task Monitor" and "NOVA Taskbar" as settled
  application names.

Current corrections:

- Graphics did not wait for storage. The firmware framebuffer path shipped
  directly after first boot, because it was the smallest useful step. The
  master document records the real order.
- Application names are working examples, not final names.
- Paging milestones are now split. K3.1 paging foundations are complete, and
  K3.2 read-only page-table walking and translation is implemented. K3.3 is
  page-table ownership, allocation, mapping and unmapping; K3.3-A to K3.3-F
  are complete and NOVA runs on its own page tables and reports page faults.
  K3.4 is kernel virtual address-space policy, protection boundaries and the
  heap.

Git history keeps the full earlier text.
