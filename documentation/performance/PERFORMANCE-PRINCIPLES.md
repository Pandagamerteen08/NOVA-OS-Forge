# NOVA OS Performance Principles

## Resource goals

The system should remain usable on modest hardware while scaling to capable
desktop and workstation systems. Exact minimum requirements must be established
through measurement rather than guessed in advance.

## CPU

- Avoid busy loops.
- Prefer interrupt-driven or event-driven work.
- Measure scheduling and context-switch costs.
- Avoid unnecessary service startup.
- Use architecture-specific optimizations only after feature detection.

## Memory

- Track physical and virtual memory separately.
- Avoid unbounded caches.
- Provide memory pressure information.
- Make allocation failures explicit.
- Test fragmentation and low-memory conditions.

## Storage

- Avoid repeated full-disk scans by default.
- Bound logs and caches.
- Avoid duplicate update payloads.
- Make indexing optional and configurable.
- Use efficient sequential I/O where appropriate.
- Report storage consumption transparently.

## Graphics

- Make animation and blur optional.
- Avoid unnecessary redraws.
- Use damage tracking where practical.
- Provide a software or basic display fallback where feasible.

## Measurement

Performance decisions require repeatable benchmarks, hardware details,
compiler settings, and workload descriptions. Do not publish unsupported
performance claims.
