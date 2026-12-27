//! Trusted ring-3 service manager and service registry.
//!
//! Handles granted by the kernel:
//! - `0x0001_0001` ServiceControl (`SERVICE_START` right)
//! - `0x0001_0002` storage send/call transferable endpoint
//! - `0x0001_0003` receive endpoint for registry requests
//!
//! Service definitions, the dependency graph and the bounded lifecycle and
//! retry/backoff policy come from the host-tested `nova-service-manager`
//! policy crate. The approved boot order (logging, device-manager, settings,
//! accounts, package, audio, network, update, recovery) is checked against
//! the validated graph at startup, and a service starts only after its
//! declared dependencies are ready. Display is started on demand by the
//! first registry request and is never restarted automatically.
//!
//! The registry protocol is unchanged: `RegistryRequest`/`RegistryReply`
//! 24-byte little-endian records with opcodes GET_SERVICE, STOP_SERVICE,
//! STATUS and LIST. Client endpoint handles are transferred in both
//! directions; large pixels never travel through the registry.

#![no_std]
#![no_main]

#[path = "common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    Aligned, CONTROL_TIMEOUT_TICKS, MAX_IPC, close_handle, exit_process, ipc_call_raw,
    ipc_receive_identity_poll, ipc_reply_bytes, ipc_send_oneway, log_number, log_text, read_struct,
    service_start, uptime_millis, wait_try, yield_now,
};
use nova_service_manager::handles::{
    close_received_handles, close_undispatched, received_handle_count,
};
use nova_service_manager::{
    AttemptOutcome, FailureReason, LifecycleState, RUNTIME_BOOT_ORDER, RUNTIME_ON_DEMAND_SERVICES,
    ServiceId, ServiceRuntime, TickOutcome, runtime_service_graph,
};
use nova_syscall::{
    ABI_RECORD_VERSION, CallerIdentity, MAX_TRANSFER_HANDLES, RIGHT_CALL, RIGHT_SEND,
    RIGHT_TRANSFER,
    SERVICE_ID_ACCOUNTS, SERVICE_ID_AUDIO, SERVICE_ID_DEVICE_MANAGER, SERVICE_ID_DISPLAY,
    SERVICE_ID_LOGGING, SERVICE_ID_NETWORK, SERVICE_ID_PACKAGE, SERVICE_ID_RECOVERY,
    SERVICE_ID_SERVICE_MANAGER, SERVICE_ID_SETTINGS, SERVICE_ID_STORAGE, SERVICE_ID_UPDATE,
    STATUS_BUSY, STATUS_INVALID_ARGUMENT, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED,
    STATUS_OK, STATUS_PEER_DEAD, STATUS_PERMISSION, STATUS_STATE, STATUS_TIMEOUT,
};

const CONTROL_HANDLE: u64 = 0x0001_0001;
const STORAGE_HANDLE: u64 = 0x0001_0002;
const ENDPOINT_HANDLE: u64 = 0x0001_0003;

const REGISTRY_MAGIC: u32 = 0x4156_4F4E;
const REGISTRY_VERSION: u32 = 1;
const OP_GET_SERVICE: u32 = 1;
const OP_STOP_SERVICE: u32 = 2;
const OP_STATUS: u32 = 3;
const OP_LIST: u32 = 4;

const STATE_NOT_STARTED: u8 = 0;
const STATE_READY: u8 = 2;
const STATE_FAILED: u8 = 3;
const STATE_STOPPED: u8 = 4;

const MAX_SERVICES: usize = 10;
const BOOT_SERVICE_COUNT: usize = 9;

#[repr(C)]
#[derive(Clone, Copy)]
struct RegistryRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    arg: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RegistryReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
}

/// One managed ring-3 service. The first `BOOT_SERVICE_COUNT` entries are the
/// approved cold-boot order; the remaining entry is the on-demand display.
struct ServiceSpec {
    id: u32,
    name: &'static str,
    crate_id: &'static str,
    requires: &'static [&'static str],
    lazy: bool,
    needs_storage: bool,
}

const SERVICE_SPECS: [ServiceSpec; MAX_SERVICES] = [
    ServiceSpec {
        id: SERVICE_ID_LOGGING,
        name: "logging",
        crate_id: "org.nova.logging",
        requires: &[],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_DEVICE_MANAGER,
        name: "device-manager",
        crate_id: "org.nova.device-manager",
        requires: &[],
        lazy: false,
        needs_storage: false,
    },
    ServiceSpec {
        id: SERVICE_ID_SETTINGS,
        name: "settings",
        crate_id: "org.nova.settings",
        requires: &[],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_ACCOUNTS,
        name: "accounts",
        crate_id: "org.nova.accounts",
        requires: &[],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_PACKAGE,
        name: "package",
        crate_id: "org.nova.packages",
        requires: &[],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_AUDIO,
        name: "audio",
        crate_id: "org.nova.audio",
        requires: &["org.nova.device-manager"],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_NETWORK,
        name: "network",
        crate_id: "org.nova.network",
        requires: &["org.nova.device-manager"],
        lazy: false,
        needs_storage: false,
    },
    ServiceSpec {
        id: SERVICE_ID_UPDATE,
        name: "update",
        crate_id: "org.nova.update",
        requires: &[],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_RECOVERY,
        name: "recovery",
        crate_id: "org.nova.recovery",
        requires: &[],
        lazy: false,
        needs_storage: true,
    },
    ServiceSpec {
        id: SERVICE_ID_DISPLAY,
        name: "display",
        crate_id: "org.nova.display",
        requires: &[],
        lazy: true,
        needs_storage: false,
    },
];

#[derive(Clone, Copy)]
struct ServiceSlot {
    id: u32,
    service: ServiceId,
    pid: u64,
    endpoint: u64,
    state: u8,
    managed: bool,
    lazy: bool,
    expects_stop: bool,
    pending_start: bool,
    runtime: ServiceRuntime,
}

const EMPTY_SLOT: ServiceSlot = ServiceSlot {
    id: 0,
    service: ServiceId::empty(),
    pid: 0,
    endpoint: 0,
    state: STATE_NOT_STARTED,
    managed: false,
    lazy: false,
    expects_stop: false,
    pending_start: false,
    runtime: ServiceRuntime::new(ServiceId::empty()),
};

static mut SLOTS: [ServiceSlot; MAX_SERVICES] = [EMPTY_SLOT; MAX_SERVICES];
static mut BOOT_CURSOR: usize = 0;
static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);

#[derive(Clone, Copy, Eq, PartialEq)]
enum DependencyState {
    Ready,
    Waiting,
    Blocked,
}

fn slots() -> &'static mut [ServiceSlot; MAX_SERVICES] {
    // Safety: the service is single-threaded; all access is serialized in the
    // event loop and startup path.
    unsafe { &mut *core::ptr::addr_of_mut!(SLOTS) }
}

fn boot_cursor() -> &'static mut usize {
    // Safety: the service is single-threaded; the cursor is only advanced from
    // the boot and event-loop paths.
    unsafe { &mut *core::ptr::addr_of_mut!(BOOT_CURSOR) }
}

fn slot_index(service_id: u32) -> Option<usize> {
    SERVICE_SPECS.iter().position(|spec| spec.id == service_id)
}

fn spec_index_for_crate_id(crate_id: &str) -> Option<usize> {
    SERVICE_SPECS
        .iter()
        .position(|spec| spec.crate_id == crate_id)
}

fn log_service_started(name: &str, pid: u64) {
    log_text("[SVC-MGR] started ");
    log_text(name);
    log_text(" PID ");
    log_number("", pid, "\n");
}

fn log_service_failure(name: &str, status: i32) {
    log_text("[SVC-MGR] optional ");
    log_text(name);
    log_text(" failed start status ");
    log_number("", status as u64, "\n");
}

fn log_service_exit(name: &str, code: u64) {
    log_text("[SVC-MGR] optional ");
    log_text(name);
    log_text(" exited status ");
    log_number("", code, "\n");
}

fn log_restart_scheduled(name: &str, restarts: u8, backoff_ms: u64) {
    log_text("[SVC-MGR] restart scheduled ");
    log_text(name);
    log_text(" restart ");
    log_number("", u64::from(restarts), "/3 backoff ms ");
    log_number("", backoff_ms, "\n");
}

fn log_terminal_failure(name: &str) {
    log_text("[SVC-MGR] optional ");
    log_text(name);
    log_text(" failed: restart budget exhausted\n");
}

fn log_dependency_blocked(name: &str) {
    log_text("[SVC-MGR] dependency failed; not starting ");
    log_text(name);
    log_text("\n");
}

/// Validates the policy graph and initializes every slot from the policy
/// crate. The approved boot order must be a topological order of the graph.
fn initialize() -> bool {
    let mut policy_ok = SERVICE_SPECS.len() == RUNTIME_BOOT_ORDER.len() + RUNTIME_ON_DEMAND_SERVICES.len()
        && BOOT_SERVICE_COUNT == RUNTIME_BOOT_ORDER.len();
    for (index, id) in RUNTIME_BOOT_ORDER.iter().enumerate() {
        if SERVICE_SPECS.get(index).is_none_or(|spec| spec.crate_id != *id || spec.lazy) {
            policy_ok = false;
        }
    }
    for (offset, id) in RUNTIME_ON_DEMAND_SERVICES.iter().enumerate() {
        let index = RUNTIME_BOOT_ORDER.len() + offset;
        if SERVICE_SPECS
            .get(index)
            .is_none_or(|spec| spec.crate_id != *id || !spec.lazy)
        {
            policy_ok = false;
        }
    }
    let Ok(graph) = runtime_service_graph() else {
        return false;
    };
    if !policy_ok || graph.validate().is_err() {
        return false;
    }
    for (index, spec) in SERVICE_SPECS.iter().enumerate() {
        let Ok(service) = ServiceId::parse(spec.crate_id) else {
            return false;
        };
        let Some(definition) = graph.get(&service) else {
            return false;
        };
        for dependency in spec.requires {
            let Some(dependency_index) = spec_index_for_crate_id(dependency) else {
                return false;
            };
            if dependency_index >= index {
                return false;
            }
            if !definition
                .requires
                .iter()
                .any(|item| item.as_str() == *dependency)
            {
                return false;
            }
        }
        if definition.requires.len() != spec.requires.len() {
            return false;
        }
    }
    let list = slots();
    for (index, spec) in SERVICE_SPECS.iter().enumerate() {
        let Ok(service) = ServiceId::parse(spec.crate_id) else {
            return false;
        };
        list[index] = ServiceSlot {
            id: spec.id,
            service,
            pid: 0,
            endpoint: 0,
            state: STATE_NOT_STARTED,
            managed: true,
            lazy: spec.lazy,
            expects_stop: false,
            pending_start: false,
            runtime: ServiceRuntime::new(service),
        };
    }
    log_text("[SVC-MGR] policy graph validated services=");
    log_number("", SERVICE_SPECS.len() as u64, " boot=");
    log_number("", BOOT_SERVICE_COUNT as u64, "\n");
    true
}

fn note_restart(index: usize, now: u64, outcome: Result<AttemptOutcome, ()>) {
    let spec = &SERVICE_SPECS[index];
    let slot = &mut slots()[index];
    slot.state = STATE_FAILED;
    match outcome {
        Ok(AttemptOutcome::RetryStarted) => {
            slot.pending_start = true;
        }
        Ok(AttemptOutcome::BackoffScheduled) => {
            slot.pending_start = false;
            let delay = slot
                .runtime
                .backoff_until_ms()
                .unwrap_or(now)
                .saturating_sub(now);
            log_restart_scheduled(spec.name, slot.runtime.restarts(), delay);
        }
        Ok(AttemptOutcome::Failed) | Err(()) => {
            slot.pending_start = false;
            log_terminal_failure(spec.name);
        }
    }
}

/// Starts a boot service process. Spawn success marks the service ready: the
/// kernel has created the process and its receive endpoint, and liveness is
/// then tracked through non-blocking child waits.
fn spawn_boot_attempt(index: usize, now: u64) -> bool {
    let spec = &SERVICE_SPECS[index];
    let arg_handle = if spec.needs_storage {
        STORAGE_HANDLE
    } else {
        0
    };
    match service_start(CONTROL_HANDLE, spec.id, arg_handle) {
        Ok((pid, endpoint)) => {
            let slot = &mut slots()[index];
            slot.pid = pid;
            slot.endpoint = endpoint;
            slot.expects_stop = false;
            slot.pending_start = false;
            if slot.runtime.mark_ready(now).is_err() {
                log_text("[SVC-MGR] lifecycle error: start state rejected\n");
            }
            slot.state = STATE_READY;
            log_service_started(spec.name, pid);
            true
        }
        Err(status) => {
            log_service_failure(spec.name, status);
            let outcome = slots()[index]
                .runtime
                .fail_start_attempt(now, FailureReason::StartFailed)
                .map_err(|_| ());
            note_restart(index, now, outcome);
            false
        }
    }
}

fn dependency_state(index: usize) -> DependencyState {
    let mut state = DependencyState::Ready;
    for dependency in SERVICE_SPECS[index].requires {
        let Some(dependency_index) = spec_index_for_crate_id(dependency) else {
            return DependencyState::Blocked;
        };
        let runtime_state = slots()[dependency_index].runtime.state();
        if matches!(
            runtime_state,
            LifecycleState::Failed | LifecycleState::Stopped
        ) {
            return DependencyState::Blocked;
        }
        if runtime_state != LifecycleState::Ready {
            state = DependencyState::Waiting;
        }
    }
    state
}

/// Starts boot services in the approved order, one after another, as soon as
/// each service's declared dependencies are ready.
fn boot_tick(now: u64) {
    loop {
        let cursor = *boot_cursor();
        if cursor >= BOOT_SERVICE_COUNT {
            return;
        }
        if slots()[cursor].runtime.state() != LifecycleState::Stopped {
            *boot_cursor() = cursor + 1;
            continue;
        }
        match dependency_state(cursor) {
            DependencyState::Blocked => {
                let slot = &mut slots()[cursor];
                let _ = slot.runtime.fail_without_start(FailureReason::StartFailed);
                slot.state = STATE_FAILED;
                log_dependency_blocked(SERVICE_SPECS[cursor].name);
                *boot_cursor() = cursor + 1;
                continue;
            }
            DependencyState::Waiting => return,
            DependencyState::Ready => {}
        }
        if slots()[cursor].runtime.begin_start(now).is_err() {
            let slot = &mut slots()[cursor];
            let _ = slot.runtime.fail_without_start(FailureReason::StartFailed);
            slot.state = STATE_FAILED;
            *boot_cursor() = cursor + 1;
            continue;
        }
        spawn_boot_attempt(cursor, now);
        *boot_cursor() = cursor + 1;
    }
}

/// Handles one exited child. Boot services follow the bounded restart/backoff
/// policy; display is demand-driven and is never restarted automatically.
fn poll_slot(index: usize, now: u64) {
    let (pid, endpoint, expects_stop, lazy, name) = {
        let slot = &slots()[index];
        (
            slot.pid,
            slot.endpoint,
            slot.expects_stop,
            slot.lazy,
            SERVICE_SPECS[index].name,
        )
    };
    if pid == 0 {
        return;
    }
    let (reaped, code) = match wait_try(pid) {
        Ok((0, _)) => return,
        Ok((1, code)) => (true, code),
        Ok((2, _)) | Ok(_) => (false, 0),
        Err(_) => return,
    };
    let slot = &mut slots()[index];
    slot.pid = 0;
    slot.endpoint = 0;
    slot.pending_start = false;
    close_handle(endpoint);
    if reaped {
        log_service_exit(name, code);
    }
    if expects_stop || (reaped && code == 0) {
        let _ = slot.runtime.request_stop();
        let _ = slot.runtime.mark_stopped();
        slot.expects_stop = false;
        slot.state = STATE_STOPPED;
        return;
    }
    if lazy {
        let _ = slot.runtime.request_stop();
        let _ = slot.runtime.mark_stopped();
        slot.expects_stop = false;
        slot.state = STATE_FAILED;
        log_text("[SVC-MGR] display exited unexpectedly; not restarting automatically\n");
        return;
    }
    let outcome = match slot.runtime.state() {
        LifecycleState::Ready => slot.runtime.on_crash(now),
        LifecycleState::Starting => slot.runtime.fail_start_attempt(now, FailureReason::Crashed),
        _ => return,
    };
    note_restart(index, now, outcome.map_err(|_| ()));
}

/// Advances bounded lifecycle timers: start-attempt timeouts, backoff delays,
/// stable-run restart counter resets and retries within the same start cycle.
fn lifecycle_tick(now: u64) {
    for index in 0..BOOT_SERVICE_COUNT {
        let state = slots()[index].runtime.state();
        if matches!(
            state,
            LifecycleState::Stopped | LifecycleState::Failed | LifecycleState::Stopping
        ) {
            continue;
        }
        match slots()[index].runtime.tick(now) {
            Ok(TickOutcome::RetryStarted) => {
                slots()[index].pending_start = true;
            }
            Ok(TickOutcome::BackoffElapsed) => {
                spawn_boot_attempt(index, now);
            }
            Ok(TickOutcome::BackoffScheduled) => {
                let slot = &mut slots()[index];
                slot.pending_start = false;
                slot.state = STATE_FAILED;
                let delay = slot
                    .runtime
                    .backoff_until_ms()
                    .unwrap_or(now)
                    .saturating_sub(now);
                log_restart_scheduled(
                    SERVICE_SPECS[index].name,
                    slot.runtime.restarts(),
                    delay,
                );
            }
            Ok(TickOutcome::Failed) => {
                let slot = &mut slots()[index];
                slot.pending_start = false;
                slot.state = STATE_FAILED;
                log_terminal_failure(SERVICE_SPECS[index].name);
            }
            Ok(TickOutcome::StableRunReset) | Ok(TickOutcome::None) | Err(_) => {}
        }
        if slots()[index].pending_start && slots()[index].runtime.state() == LifecycleState::Starting
        {
            spawn_boot_attempt(index, now);
        }
    }
}

/// Starts one on-demand service (display). Failures are reported but never
/// converted into an automatic restart; the next registry request may retry.
fn start_lazy_service(index: usize, now: u64) -> bool {
    let spec = &SERVICE_SPECS[index];
    if slots()[index].runtime.begin_start(now).is_err() {
        return false;
    }
    match service_start(CONTROL_HANDLE, spec.id, 0) {
        Ok((pid, endpoint)) => {
            let slot = &mut slots()[index];
            slot.pid = pid;
            slot.endpoint = endpoint;
            slot.expects_stop = false;
            slot.pending_start = false;
            if slot.runtime.mark_ready(now).is_err() {
                log_text("[SVC-MGR] lifecycle error: start state rejected\n");
            }
            slot.state = STATE_READY;
            log_service_started(spec.name, pid);
            true
        }
        Err(status) => {
            let slot = &mut slots()[index];
            let _ = slot.runtime.fail_without_start(FailureReason::StartFailed);
            slot.state = STATE_FAILED;
            log_service_failure(spec.name, status);
            false
        }
    }
}

/// Returns `(pid, endpoint, state)` and lazily starts display when requested.
fn resolve_service(service_id: u32, allow_start: bool, now: u64) -> (u64, u64, u8) {
    let Some(index) = slot_index(service_id) else {
        return (0, 0, STATE_FAILED);
    };
    poll_slot(index, now);
    let (pid, endpoint, state) = {
        let slot = &slots()[index];
        (slot.pid, slot.endpoint, slot.state)
    };
    if pid != 0 && state == STATE_READY && endpoint != 0 {
        return (pid, endpoint, state);
    }
    if allow_start
        && SERVICE_SPECS[index].lazy
        && pid == 0
        && matches!(state, STATE_NOT_STARTED | STATE_STOPPED | STATE_FAILED)
    {
        if start_lazy_service(index, now) {
            let slot = &slots()[index];
            return (slot.pid, slot.endpoint, slot.state);
        }
        return (0, 0, STATE_FAILED);
    }
    (pid, endpoint, state)
}

fn send_registry_reply(
    reply_handle: u64,
    request: &RegistryRequest,
    status: i32,
    value: u32,
) -> bool {
    let reply = RegistryReply {
        magic: REGISTRY_MAGIC,
        version: REGISTRY_VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        value,
    };
    ipc_reply_bytes(
        reply_handle,
        &reply as *const RegistryReply as *const u8,
        size_of::<RegistryReply>() as u32,
    )
}

fn handle_get_service(
    reply_handle: u64,
    request: &RegistryRequest,
    temp_endpoint: u64,
    now: u64,
) -> bool {
    let (endpoint, state) = if request.arg == SERVICE_ID_STORAGE {
        (STORAGE_HANDLE, STATE_READY)
    } else {
        let (_, endpoint, state) = resolve_service(request.arg, true, now);
        (endpoint, state)
    };
    if endpoint != 0 && state == STATE_READY {
        let reply = RegistryReply {
            magic: REGISTRY_MAGIC,
            version: REGISTRY_VERSION,
            opcode: request.opcode,
            sequence: request.sequence,
            status: STATUS_OK,
            value: state as u32,
        };
        // Reply wakes the caller, then deliver the endpoint handle through
        // the caller-provided temporary endpoint.
        if !ipc_reply_bytes(
            reply_handle,
            &reply as *const RegistryReply as *const u8,
            size_of::<RegistryReply>() as u32,
        ) {
            return false;
        }
        let payload = [0u8; 8];
        let result = ipc_send_oneway(
            temp_endpoint,
            payload.as_ptr(),
            payload.len() as u32,
            endpoint,
            RIGHT_SEND | RIGHT_CALL | RIGHT_TRANSFER,
            CONTROL_TIMEOUT_TICKS,
        );
        if result.is_err() {
            log_text("[SVC-MGR] registry handle delivery failed\n");
            return false;
        }
        true
    } else {
        let reply = RegistryReply {
            magic: REGISTRY_MAGIC,
            version: REGISTRY_VERSION,
            opcode: request.opcode,
            sequence: request.sequence,
            status: STATUS_NO_DEVICE,
            value: state as u32,
        };
        ipc_reply_bytes(
            reply_handle,
            &reply as *const RegistryReply as *const u8,
            size_of::<RegistryReply>() as u32,
        )
    }
}

fn handle_stop_service(reply_handle: u64, request: &RegistryRequest, now: u64) -> bool {
    if request.arg != SERVICE_ID_DISPLAY {
        return send_registry_reply(reply_handle, request, STATUS_NOT_SUPPORTED, 0);
    }
    let Some(index) = slot_index(SERVICE_ID_DISPLAY) else {
        return send_registry_reply(reply_handle, request, STATUS_NOT_FOUND, 0);
    };
    poll_slot(index, now);
    let (pid, endpoint) = {
        let list = slots();
        (list[index].pid, list[index].endpoint)
    };
    if pid == 0 {
        let slot = &mut slots()[index];
        let _ = slot.runtime.request_stop();
        let _ = slot.runtime.mark_stopped();
        slot.expects_stop = false;
        slot.state = STATE_STOPPED;
        return send_registry_reply(reply_handle, request, STATUS_OK, STATE_STOPPED as u32);
    }
    slots()[index].expects_stop = true;

    // Wire shutdown control (24-byte display wire header, opcode 0x7FFF).
    let mut shutdown = [0u8; 24];
    shutdown[0..4].copy_from_slice(&0x4156_4F4Eu32.to_le_bytes());
    shutdown[4..6].copy_from_slice(&1u16.to_le_bytes());
    shutdown[6..8].copy_from_slice(&0x7FFFu16.to_le_bytes());
    let mut reply_buffer = [0u8; 64];
    let called = ipc_call_raw(
        endpoint,
        shutdown.as_ptr(),
        shutdown.len() as u32,
        reply_buffer.as_mut_ptr(),
        reply_buffer.len() as u32,
        CONTROL_TIMEOUT_TICKS,
    );
    if let Err(status) = called {
        if status != STATUS_PEER_DEAD && status != STATUS_TIMEOUT {
            log_number(
                "[SVC-MGR] display shutdown call status ",
                status as u64,
                "\n",
            );
        }
    }

    let mut exited = false;
    let mut spins = 0usize;
    while spins < 4000 {
        match wait_try(pid) {
            Ok((1, code)) => {
                log_service_exit("display", code);
                exited = true;
                break;
            }
            Ok((0, _)) => {
                yield_now();
                spins += 1;
            }
            Ok((2, _)) => {
                exited = true;
                break;
            }
            Ok(_) => {
                yield_now();
                spins += 1;
            }
            Err(_) => {
                yield_now();
                spins += 1;
            }
        }
    }
    let slot = &mut slots()[index];
    if exited {
        close_handle(endpoint);
        slot.pid = 0;
        slot.endpoint = 0;
        slot.expects_stop = false;
        slot.pending_start = false;
        let _ = slot.runtime.request_stop();
        let _ = slot.runtime.mark_stopped();
        slot.state = STATE_STOPPED;
        log_text("[SVC-MGR] display stopped\n");
        send_registry_reply(reply_handle, request, STATUS_OK, STATE_STOPPED as u32)
    } else {
        slot.state = STATE_FAILED;
        log_text("[SVC-MGR] display stop timeout\n");
        // Keep truthfully reporting BUSY; the caller must not assume stopped.
        send_registry_reply(reply_handle, request, STATUS_BUSY, STATE_FAILED as u32)
    }
}

/// Built-in unauthenticated applications may resolve only these services.
///
/// Storage, accounts, update, recovery, audio, network, device-manager and
/// service-manager itself require a trusted System service caller through the
/// registry. Storage still enforces its own authenticated grants for apps.
fn app_registry_service_allowed(service_id: u32) -> bool {
    matches!(
        service_id,
        SERVICE_ID_DISPLAY
            | SERVICE_ID_LOGGING
            | SERVICE_ID_SETTINGS
            | SERVICE_ID_PACKAGE
            | SERVICE_ID_STORAGE
    )
}

/// Handles one registry request and closes every received transferred handle.
///
/// All request validation and dispatch runs in `dispatch_registry_request`;
/// this outer path always closes the received handles afterwards, including
/// malformed-request early returns and any extra transferred handles beyond
/// the single temporary endpoint argument, so none stays installed until the
/// service exits.
fn handle_registry_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
    caller: &CallerIdentity,
    now: u64,
) {
    let received = received_handle_count(handle_count, MAX_TRANSFER_HANDLES);
    let temp_endpoint = if received >= 1 {
        installed_handles[0]
    } else {
        0
    };
    dispatch_registry_request(reply_handle, payload_len, temp_endpoint, caller, now);
    let _ = close_received_handles(&installed_handles, received, close_handle);
}

fn dispatch_registry_request(
    reply_handle: u64,
    payload_len: usize,
    temp_endpoint: u64,
    caller: &CallerIdentity,
    now: u64,
) {
    if payload_len != size_of::<RegistryRequest>() {
        let bad = RegistryRequest {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
            arg: 0,
            flags: 0,
        };
        let _ = send_registry_reply(reply_handle, &bad, STATUS_INVALID_ARGUMENT, 0);
        return;
    }
    // Safety: the kernel copied payload_len bytes into the aligned static
    // receive buffer and length was checked above.
    let buffer = unsafe { &*core::ptr::addr_of!(REQUEST_BUFFER.0) };
    let Some(request) = read_struct::<RegistryRequest>(&buffer[..payload_len]) else {
        return;
    };
    if request.magic != REGISTRY_MAGIC || request.version != REGISTRY_VERSION || request.flags != 0
    {
        let _ = send_registry_reply(reply_handle, &request, STATUS_INVALID_ARGUMENT, 0);
        return;
    }
    if caller.validate().is_err() {
        let _ = send_registry_reply(reply_handle, &request, STATUS_PERMISSION, 0);
        return;
    }
    let system_caller = caller.is_system_service();
    match request.opcode {
        OP_GET_SERVICE => {
            if temp_endpoint == 0 {
                let _ = send_registry_reply(reply_handle, &request, STATUS_INVALID_ARGUMENT, 0);
            } else if !system_caller && !app_registry_service_allowed(request.arg) {
                let _ = send_registry_reply(reply_handle, &request, STATUS_PERMISSION, 0);
            } else {
                let _ = handle_get_service(reply_handle, &request, temp_endpoint, now);
            }
        }
        OP_STOP_SERVICE => {
            if system_caller {
                let _ = handle_stop_service(reply_handle, &request, now);
            } else {
                let _ = send_registry_reply(reply_handle, &request, STATUS_PERMISSION, 0);
            }
        }
        OP_STATUS => {
            if !system_caller && !app_registry_service_allowed(request.arg) {
                let _ = send_registry_reply(reply_handle, &request, STATUS_PERMISSION, 0);
            } else {
                let state = if request.arg == SERVICE_ID_STORAGE {
                    STATE_READY
                } else {
                    resolve_service(request.arg, false, now).2
                };
                let _ = send_registry_reply(reply_handle, &request, STATUS_OK, state as u32);
            }
        }
        OP_LIST => {
            if system_caller {
                let count = slots()
                    .iter()
                    .filter(|slot| slot.managed && slot.state == STATE_READY)
                    .count() as u32
                    + 1;
                let _ = send_registry_reply(reply_handle, &request, STATUS_OK, count);
            } else {
                let _ = send_registry_reply(reply_handle, &request, STATUS_PERMISSION, 0);
            }
        }
        _ => {
            let _ = send_registry_reply(reply_handle, &request, STATUS_NOT_SUPPORTED, 0);
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[SVC-MGR] FAILED: panic\n");
    exit_process(1)
}

fn current_time_ms(fallback_ms: &mut u64) -> u64 {
    match uptime_millis() {
        Some(ms) => ms,
        None => {
            *fallback_ms = (*fallback_ms).saturating_add(10);
            *fallback_ms
        }
    }
}

fn event_loop() -> ! {
    let mut fallback_ms = 0u64;
    loop {
        let now = current_time_ms(&mut fallback_ms);
        for index in 0..MAX_SERVICES {
            poll_slot(index, now);
        }
        lifecycle_tick(now);
        boot_tick(now);
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() };
        match ipc_receive_identity_poll(ENDPOINT_HANDLE, buffer_ptr, MAX_IPC as u32, 1) {
            Ok(response) => {
                if response.response.reply_handle == 0 {
                    let _ = close_undispatched(
                        None,
                        &response.response.installed_handles,
                        response.response.handle_count,
                        close_handle,
                    );
                    continue;
                }
                let payload_len = response.response.payload_len as usize;
                if payload_len > MAX_IPC {
                    let _ = close_undispatched(
                        Some(response.response.reply_handle),
                        &response.response.installed_handles,
                        response.response.handle_count,
                        close_handle,
                    );
                    continue;
                }
                let now = current_time_ms(&mut fallback_ms);
                handle_registry_request(
                    response.response.reply_handle,
                    payload_len,
                    response.response.handle_count,
                    response.response.installed_handles,
                    &response.identity,
                    now,
                );
            }
            Err(STATUS_TIMEOUT) => continue,
            Err(status) => {
                if status == STATUS_PEER_DEAD || status == STATUS_STATE {
                    yield_now();
                } else {
                    log_number("[SVC-MGR] receive status ", status as u64, "\n");
                    yield_now();
                }
            }
        }
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[SVC-MGR] starting\n");
    log_number(
        "[SVC-MGR] control boundaries checked version ",
        ABI_RECORD_VERSION as u64,
        "\n",
    );
    let _ = SERVICE_ID_SERVICE_MANAGER;
    let mut fallback_ms = 0u64;
    let now = current_time_ms(&mut fallback_ms);
    if !initialize() {
        log_text("[SVC-MGR] FAILED: service graph validation failed\n");
        exit_process(1);
    }
    boot_tick(now);
    log_text("[SVC-MGR] ready\n");
    event_loop()
}
