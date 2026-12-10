# CPU Architecture Port Plan

**Moved.** Port acceptance criteria and the list of candidate architectures now
live in
[`../MASTER-ARCHITECTURE-AND-ROADMAP.md`](../MASTER-ARCHITECTURE-AND-ROADMAP.md),
section 8, "Architecture ports".

The short boundary rules stay in [`../../architecture/README.md`](../../architecture/README.md).

Why the move: this file, `architecture/README.md`, and
`architecture/DESIGN-PRINCIPLES.md` all described portability. Three
descriptions drift apart. One canonical statement is easier to keep true.

What did not change: x86-64 is the only target, and every other architecture is
a future port with no implementation and no compatibility claim. A port is not
supported until it boots, manages memory, handles exceptions and timers,
schedules, discovers its devices, passes its tests, and has a recovery path.

Git history keeps the full earlier text, including the per-architecture notes.
