# NOVA OS Development Roadmap

**Superseded.** The roadmap now lives in
[`MASTER-ARCHITECTURE-AND-ROADMAP.md`](MASTER-ARCHITECTURE-AND-ROADMAP.md),
section 11, together with the architecture it depends on.

The move exists because the roadmap alone could not state which phases were
done. The master document carries a status for each phase, so a reader cannot
mistake a plan for work already completed.

Historic content from this file that is worth keeping:

- The roadmap was written as a sequence of engineering milestones, not dates.
- It placed graphics entirely after memory, interrupts, and storage.
- It used "NOVA Explorer", "NOVA Task Monitor", and "NOVA Taskbar" as settled
  application names.

Current corrections:

- Graphics did not wait for storage. The firmware framebuffer path shipped
  directly after first boot, because it was the smallest useful step. The
  master document records the real order.
- Application names are working examples, not final names.

Git history keeps the full earlier text.
