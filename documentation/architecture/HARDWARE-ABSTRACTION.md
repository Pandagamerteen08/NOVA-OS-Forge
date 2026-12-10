# Hardware Abstraction and Portability

**Moved.** The HAL boundary, the device capability states, and the driver model
now live in
[`../MASTER-ARCHITECTURE-AND-ROADMAP.md`](../MASTER-ARCHITECTURE-AND-ROADMAP.md),
section 8, "Hardware, drivers and the graphics boundary".

Two rules from this file are worth stating here because they are easy to
forget:

1. The HAL defines narrow interfaces for CPU identification, memory,
   interrupts, timers, atomics, device discovery, DMA mapping, power and reset,
   and firmware information. It is not a place for shared policy.
2. A device is reported only as detected, recognized, initialized, functional
   or validated. A directory, a header file, or a placeholder driver never
   upgrades a device to "supported".

Why the move: this file overlapped `architecture/DESIGN-PRINCIPLES.md` and the
architecture document. Keeping one canonical statement avoids the two drifting
apart.

Git history keeps the full earlier text.
