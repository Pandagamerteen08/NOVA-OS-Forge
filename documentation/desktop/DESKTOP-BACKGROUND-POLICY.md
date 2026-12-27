# NOVA OS Desktop Background-Process Policy and Architecture

**Status:** Owner-approved policy direction (2026-12-21); design only. No
desktop shell, top bar or dock exists. The desktop shell stays out of the
pre-desktop milestone. All detail questions Q-018 to Q-025 are resolved by
D-128 to D-135.
**Last updated:** 2026-12-21

This document records the owner's desktop background-process requirement,
defines the terms, sets the architectural rules for the future desktop, audits
the current pre-desktop services against the policy, and lists the owner
questions that remain. It does not implement any desktop component.

## 1. Owner policy

The only persistent desktop-facing background application or component is the
top bar, also called the dock.

This does not stop essential operating-system services. Kernel functions and
necessary services such as storage, security, input, display, account and
session management and IPC continue to operate. The distinction is:

- Essential OS services may remain active.
- The top bar or dock is the only continuously running desktop UI component.
- Other desktop applications launch when requested.
- Applications close and release resources when no longer needed.
- No unnecessary background applications start automatically.
- No unnecessary indexing, telemetry, advertising, tracking or profiling
  services run.
- No unnecessary startup applications or resident utilities run.
- Optional services should be demand-started where that is safe and practical.

The owner restated this requirement on 2026-12-21; it is recorded as D-121 in
the decision register. The desktop shell, top bar, dock, launcher, panels,
workspaces and final layout remain unimplemented and outside the current
milestone.

## 2. Terms

| Term | Meaning |
| --- | --- |
| Essential OS service | A ring-3 trusted service required for the platform or session to function: supervisor, service manager, storage, security and accounts, settings, device manager, input and display/compositor/window management, session management. It may run continuously. It is not a desktop UI application. |
| Optional system service | A ring-3 service that adds capability but is not required for the neutral session: for example network, audio, package, update, recovery or runtime logging. It may run when its job needs it and may stop or sleep when idle under D-132 (Q-022). |
| Desktop-facing UI component | A component that draws persistent desktop chrome. Under this policy only the top bar or dock has that role. |
| Session application | A ring-3 program with windows that a user launches and closes. It exits when its last window closes unless it has an authorized background role. |
| Background task | Work that continues without a visible application window, such as a download or file copy. It needs a declared, user-visible role, a supervisor and a stop control. |
| Startup entry | An application or task registered to start with the session. System services are not startup entries. H-04 and P-04 require a Settings-managed list with no silent autostart; D-131 sets the defaults and request flow. |
| On-demand view | A launcher, menu, popover, notification list, workspace overview or panel that opens only when requested and exits when dismissed. It is not persistent background UI. |
| Idle stop | Stopping or sleeping an optional service after a declared idle condition, with a safe restart path. |

## 3. Architectural rules

1. **One persistent desktop UI client.** The top bar or dock is a single
   ring-3 client of the compositor and window manager. It owns no application
   logic, no file access and no privileged device access beyond its declared
   capabilities.
2. **Apps are processes.** Each application is a separate ring-3 process with
   its own declared permissions. It never runs inside the top bar, the session
   manager or the compositor.
3. **Views open on demand and close when dismissed.** The launcher, start menu,
   notification list, quick settings and any workspace overview are transient
   views. They close when dismissed and release their surfaces and memory.
   Panels and widgets are not persistent resident processes.
4. **No automatic user applications.** No third-party or optional application
   starts with the session unless the user explicitly authorized it in the
   startup list. Per D-131 (Q-021), the list starts empty; an application can
   only open a Settings request and never adds itself; the user sees its
   permissions, resource impact and start reason; Safe mode ignores the list.
   Built-in utilities are not started automatically except the top bar itself;
   Terminal remains behind its explicit shortcut.
5. **No hidden background work.** A background task exists only if a signed
   package declares a background role, the user has granted it, and a visible
   indicator exists. No app can create an undeclared background process.
6. **Trusted services own long-running work.** System downloads, update
   staging, package installation, file copies the user requested, and device
   work belong to trusted services, not to UI applications (D-129, Q-019).
   Closing a settings or update window does not kill the trusted update
   service.
7. **Windows outlive the shell.** The compositor and window manager own
   windows. If the top bar crashes, application windows survive and the
   session manager restarts the bar with bounded backoff (D-134, Q-024).
8. **The top bar does not own notifications logic.** The notification service
   owns policy, permissions, Do Not Disturb and delivery. Per D-128 (Q-018),
   the top bar presents banners and status indicators on its behalf and no
   separate persistent presenter exists.
9. **Visible background activity.** Any active background role is visible to
   the user and can be inspected and stopped in System Monitor (D-135, Q-025).
10. **Idle behavior is declared.** Every optional service declares its start
    trigger, idle condition and stop or sleep behavior. Essential services do
    not idle-stop. Per D-132 (Q-022), each optional service declares its start
    trigger and idle condition and is changed only after tests.
11. **No unnecessary data collection.** No indexing, telemetry, advertising,
    tracking or profiling daemon exists by default. Any optional local
    diagnostics are off by default per D-102 and J-02. No background service
    starts only to measure usage.
12. **Failure containment.** A crash of the top bar, launcher or an application
    must not kill the compositor, session manager or essential services.
    Restart policy is bounded and visible; repeated failure falls back to a
    recoverable state.

## 4. Target desktop component model

```text
+--------------------------------------------------------------+
| top bar / dock (ONLY persistent desktop UI process)          |
| clock, status, launcher button, notification button,         |
| background-activity indicator, quick settings, menus        |
+--------------------------------------------------------------+
| transient views opened on demand: launcher, menus, popovers, |
| notification list, workspace overview (exit when dismissed)  |
+--------------------------------------------------------------+
| session applications (started on request; exit on close or   |
| declared, user-authorized background role)                   |
+--------------------------------------------------------------+
| trusted services: session manager, service manager, display/ |
| compositor/window manager, notification service, storage,    |
| security/accounts, settings, input, update, package, audio,  |
| network, device manager, recovery                           |
+--------------------------------------------------------------+
| kernel mechanisms: memory, processes, IPC, capabilities,     |
| display/input/block/audio/network device access, power       |
+--------------------------------------------------------------+
```

Ownership rules:

- **Session manager** starts the top bar, owns application launch and close
  requests, the per-user startup list, background-role grants, session logout
  and shutdown sequencing. It does not draw UI.
- **Display service (compositor and window manager)** owns surfaces, windows,
  focus, z-order, input routing, damage tracking and the cursor. The top bar
  and every application are clients.
- **Notification service** owns notifications, permission checks, Do Not
  Disturb and delivery policy. The top bar presents banners and the status
  indicator; a notification list opens on demand and is not resident.
- **Service manager** owns system service manifests, dependencies, readiness,
  health, quotas, restart backoff and on-demand start. It can stop optional
  services after idle conditions.
- **Top bar / dock** owns only chrome: clock, status indicators, launcher
  affordance, notification button, quick settings or menus and the background
  activity indicator. Any menu or popover it opens is a temporary view.
- **Applications** own documents, windows and their own unsaved state. They
  cannot draw persistent desktop chrome or register hidden background work.
- **System Monitor** shows processes, services, background roles and resource
  use. It is launched on request and is not resident.

## 5. Top bar and dock lifecycle

- The top bar starts once per user session after the compositor, session
  manager and settings are ready. It is the only persistent desktop-facing UI
  process.
- It is a normal ring-3 process with declared capabilities: display client,
  input focus, settings read, session control requests and notification
  delivery. It gets no block-device handle, no raw input handle and no global
  admin rights.
- Clicking the launcher or a status area opens a transient view. The view
  closes on dismiss, Escape, focus loss where appropriate, or after its action
  completes. No transient view is a resident process after it closes.
- The top bar is single-instance. A second launch request focuses or reports
  the existing bar; it never creates a second bar.
- Crash handling: the session manager restarts the top bar with bounded
  backoff and does not restart the compositor or applications. If restart
  fails repeatedly, the session keeps windows and keyboard shortcuts usable and
  offers a visible recovery path; it does not loop forever (Q-024).
- Logout or shutdown asks the top bar to exit cleanly and releases its surface
  and handles. The compositor remains up until the session ends.

## 6. Applications, background tasks and downloads

### 6.1 Normal application lifecycle

- Default single-instance per user; a second request raises the existing
  window unless the signed manifest declares multi-instance.
- The application process exits when its last window closes and no authorized
  background task is active. Its handles, surfaces and memory are released.
- Applications may request additional windows; they do not request persistent
  chrome or startup registration without the user path below.
- Built-in pre-desktop utilities follow the same model when the desktop
  exists. Terminal stays behind its explicit shortcut; Files, Settings, System
  Monitor, Package Manager and Help run only when opened.

### 6.2 Background tasks

- Per D-130 (Q-020), one background role is one declared permission in the
  signed package manifest, denied by default and shown at install and first
  use. The user grants it explicitly per application; the grant is revocable,
  can be inspected, covers only the declared tasks, auto-stops when that work
  ends and is revoked if an update adds a new role.
- A visible indicator exists whenever a background task runs. The user can
  open System Monitor, see what it is doing and stop it.
- Background tasks have declared resource budgets, a stop path and a clean
  shutdown protocol. They exit when their work finishes or idle limits expire.
- An application without an authorized background role cannot keep running
  after its last window closes.
- P-04 permits a declared background role only with explicit permission and
  autostart; D-130 sets the grant scope, limits and re-consent rule.

### 6.3 Downloads and long jobs

- Update and package downloads belong to the trusted update or package
  service, not to the window that started them. Closing the update or package
  window does not cancel a system download that the user approved unless the
  user chooses Cancel.
- Progress and completion are visible through the top bar indicator and
  notifications. The service respects metered or offline settings, user
  approval, power state and privacy rules from Q-01 and J-02.
- Per D-129 (Q-019), approved trusted update/package services may continue a
  system download after their window closes; ordinary applications stop at
  window close unless the user grants a declared background-download role.

## 7. Idle services, close behavior and restart policy

### 7.1 Idle services

- Every optional service declares a start trigger (boot, IPC request, device
  event, user session, schedule) and an idle condition (no clients, no open
  handles, no pending work, no device state that must persist).
- Safe candidates for demand start or idle stop include audio (start on first
  output or Settings preview, stop when idle only if the device reopens
  reliably), package (start on Package Manager, install or update action),
  network (start on user request, update check or network-dependent action),
  update (start on check, schedule or user action), recovery (start when the
  recovery marker exists or recovery is requested) and other optional helpers.
- Essential services never idle-stop: supervisor, service manager, storage,
  security and accounts, settings, device manager, input routing, compositor
  and window manager, session manager.
- Stopping a service must invalidate its handles cleanly, release surfaces and
  memory, and restart within bounded time when triggered again. Boot must not
  wait for an optional service unless it is declared a dependency.
- Per D-132 (Q-022), optional services demand-start and stop after a
  configurable idle period (for example 5 to 10 minutes) when no clients,
  handles, jobs or device state need them, with tested restart. Settings may
  show state and adjust the delay. Current behavior is unchanged until each
  service passes its tests; the current boot list is audited in section 9.

### 7.2 Closing with unsaved work

- Applications track whether they have unsaved changes. On a close request the
  compositor/session manager sends a close request; the application shows a
  Save, Discard and Cancel choice when work is unsaved.
- The operating system does not silently discard unsaved work on window close,
  logout, restart or shutdown. Logout and shutdown wait for a bounded time,
  show the pending application and wait for the user's choice.
- An application that does not answer within the bounded wait is reported as
  not responding. Forced close requires an explicit user confirmation and the
  user is told that unsaved work may be lost. A crash is reported and is not
  treated as a normal close.
- Applications that save automatically may close without a prompt only if the
  save has completed and was confirmed. Per D-133 (Q-023), the OS supplies a
  Save / Discard / Cancel fallback prompt when needed; after a fixed bounded
  wait (for example 5 seconds), an unresponsive app may be force-closed only
  after explicit confirmation with a lost-work warning; Cancel aborts the
  close or logout.

### 7.3 Restart behavior

- Per D-134 (Q-024), top bar or dock restart is owned by the session manager
  with bounded backoff (for example up to three attempts in a short window) and
  visible state. Application windows, applications and the compositor stay
  alive. Repeated failure shows a visible recovery state and never loops.
- Application crash: the compositor removes its windows and grabs, releases
  surfaces and focuses the next window. The session manager may offer a
  restart, but an app is never restarted automatically in a loop.
- Optional service crash: the service manager uses its bounded restart policy
  and quotas; handles are invalidated and clients see a clear failure. A crash
  loop ends in a failed state, not endless restarts.
- Essential service or compositor failure: the approved recovery behavior in
  D-106, H-03, H-05 and B-11 applies. The top bar never restarts the compositor
  and the compositor never takes over the top bar's process.

## 8. Background visibility and resource use

- The top bar shows a visible activity indicator when any user application
  holds an authorized background role or a trusted service is doing a user
  approved long job. Clicking it opens System Monitor or the relevant job
  view; it does not open a hidden control center.
- System Monitor lists processes and services with CPU, memory, I/O, declared
  permissions, start reason (boot service, user launch, startup entry,
  background task), idle state and a Stop action where safe.
- Service and background quotas from H-03 are visible. Resource accounting is
  provided by shared metric services so the top bar, System Monitor and
  Settings do not poll hardware separately.
- No hidden network, telemetry or indexing activity exists. Any permissioned
  activity is visible with last use and can be revoked.
- Per D-135 (Q-025), the top bar shows a small activity indicator while a
  declared background task or user-approved long job runs. Clicking it opens
  System Monitor with full details and Stop where safe.

## 9. Current pre-desktop audit

The current system has no desktop shell, taskbar, dock, launcher or persistent
user application. The neutral session is a single interactive landing screen,
not a background desktop component. The following trusted ring-3 services
exist today. None of them is a desktop-facing UI application, and this policy
does not stop services the OS needs.

| Component | Current start | Class | Policy note |
| --- | --- | --- | --- |
| Supervisor | Kernel start | Essential bootstrap | Stays. Starts startup overlay, storage, service manager, setup/session. |
| Storage service | Supervisor start | Essential | Stays; owns filesystem mounts and handles. |
| Startup overlay | Supervisor start, exits after bring-up | Session transition UI | Not persistent; it exits into setup or session. |
| Service manager | Supervisor start | Essential | Stays; owns service lifecycle and future idle policy. |
| Startup, first-run setup, installer | On demand / setup state | Session transition / utility | Run only when needed, exit when done. |
| Session service / neutral session | Supervisor start | Essential pre-desktop session | Not a desktop shell; future top bar replaces persistent chrome only after approval. |
| Display, compositor and window manager | Service manager on demand (`lazy`) | Essential when a UI is shown | Already demand-started and not auto-restarted after failure; stays. |
| Settings, accounts, device manager | Service manager boot list | Essential platform | Stay; accounts/security gating is not yet enforced at login. |
| Runtime logging | Service manager boot list | Optional system service | Keep while it is needed for boot diagnostics and Settings verbosity; review on-demand start under D-132. |
| Audio | Service manager boot list | Optional system service | Candidate for demand start and idle stop under D-132 after tests; startup chime is off by default. |
| Network | Service manager boot list | Optional system service | Currently runs a boot self-test; candidate for demand start when network configuration or update needs it, subject to D-132 and Q-01. |
| Package | Service manager boot list | Optional system service | Candidate for demand start on Package Manager, install or update actions. |
| Update | Service manager boot list | Optional system service | Owns update staging, A/B boot-entry switching and rollback. Visible background downloads belong here (D-129). Candidate for trigger or idle policy. |
| Recovery | Service manager boot list | Optional system service | Consumes `/system/recovery/request` on normal boot; candidate to start only when the marker or a request exists. |
| Applications (Terminal, Files, Settings, System Monitor, Package Manager, Help, test app) | User request only | Session applications | Already launched only on request; must exit on close and never auto-start under this policy. |

Audit result: no desktop-facing background application exists today. The
current service manager boot list starts nine services, of which audio,
network, package, update, recovery and runtime logging are optional candidates
for demand start or idle stop under D-132. Changing that list needs measured
boot and test evidence; it is not part of this assessment.

## 10. Owner questions

All desktop detail questions Q-018 to Q-025 are resolved by D-128 to D-135.
The full question text, options and consequences remain in
[ARCHITECTURE-EXPANSION-ASSESSMENT.md](../development/ARCHITECTURE-EXPANSION-ASSESSMENT.md)
section 7.2. The open-question table in
[NOVA-OS-PROJECT-DECISIONS.md](../development/NOVA-OS-PROJECT-DECISIONS.md)
tracks status only; do not duplicate the question wording here.

[Back to top](#nova-os-desktop-background-process-policy-and-architecture)
