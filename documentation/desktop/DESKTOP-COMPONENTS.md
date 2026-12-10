# NOVA OS Desktop Components

**Status note.** Official applications use independent names. A mandatory
"NOVA" prefix is not used, and final names are not settled. The names in this
document are working examples. The operating model and the desktop layer are
described in
[`../MASTER-ARCHITECTURE-AND-ROADMAP.md`](../MASTER-ARCHITECTURE-AND-ROADMAP.md).

No desktop shell, window manager, or compositor exists. Nothing here is
implemented.

## File manager (working name: NOVA Explorer)

A native file manager planned to provide:

- Multiple tabs and panes.
- Navigation history and bookmarks.
- File and folder search.
- Metadata and properties.
- Preview handlers.
- Copy, move, rename, delete, and safe conflict handling.
- Sorting, filtering, and grouping.
- Keyboard shortcuts and accessibility.
- Storage capacity and usage reporting.

Storage reporting must show decimal TB/GB and binary TiB/GiB with explicit
labels. It must distinguish device capacity from formatted usable space.

## System monitor (working name: NOVA Task Monitor)

A native process and resource monitor planned to provide:

- Process list and hierarchy.
- CPU and per-core utilization.
- Memory use and pressure.
- Disk throughput and activity.
- Network throughput.
- GPU information when drivers expose reliable metrics.
- Startup applications and services.
- Process details and permissions.
- Performance history.
- Configurable refresh rate.

Process termination and privileged operations must enforce permissions.

## Taskbar (working name: NOVA Taskbar)

A native configurable taskbar planned to support:

- Position and alignment.
- Width, height, and thickness.
- Icon size and spacing.
- Transparency, colors, and themes.
- Auto-hide.
- Multiple displays.
- Clock and date.
- System tray.
- Application grouping.
- Window previews.
- Notifications.
- Optional animations.
- Touch-friendly behavior.
- Per-display configuration.
- Low-resource mode.

## Efficiency requirements

Use shared system metric services where possible. Avoid each desktop component
independently polling the same hardware. Prefer event subscriptions and
configurable refresh rates. Keep optional visual effects and background
services controllable.
