//! Trusted ring-3 service manager and service registry.
//!
//! Handles granted by the kernel:
//! - `0x0001_0001` ServiceControl (`SERVICE_START` right)
//! - `0x0001_0002` storage send/call transferable endpoint
//! - `0x0001_0003` receive endpoint for registry requests
//!
//! The service starts the approved optional services in a bounded order and
//! serves the registry protocol documented in the Wave 2 integration spec:
//! `RegistryRequest`/`RegistryReply` 24-byte little-endian records with
//! opcodes GET_SERVICE, STOP_SERVICE, STATUS and LIST. Client endpoint
//! handles are transferred in both directions; large pixels never travel
//! through the registry.

#![no_std]
#![no_main]

#[path = "common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    Aligned, CONTROL_TIMEOUT_TICKS, MAX_IPC, close_handle, exit_process, ipc_call_raw,
    ipc_receive_poll, ipc_reply_bytes, ipc_send_oneway, log_number, log_text, read_struct,
    service_start, wait_try, yield_now,
};
use nova_syscall::{
    ABI_RECORD_VERSION, MAX_TRANSFER_HANDLES, RIGHT_CALL, RIGHT_SEND, RIGHT_TRANSFER,
    SERVICE_ID_ACCOUNTS, SERVICE_ID_AUDIO, SERVICE_ID_DEVICE_MANAGER, SERVICE_ID_DISPLAY,
    SERVICE_ID_LOGGING, SERVICE_ID_NETWORK, SERVICE_ID_PACKAGE, SERVICE_ID_RECOVERY,
    SERVICE_ID_SERVICE_MANAGER, SERVICE_ID_SETTINGS, SERVICE_ID_STORAGE, SERVICE_ID_UPDATE,
    STATUS_BUSY, STATUS_INVALID_ARGUMENT, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED,
    STATUS_OK, STATUS_PEER_DEAD, STATUS_STATE, STATUS_TIMEOUT,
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

#[derive(Clone, Copy)]
struct ServiceSlot {
    id: u32,
    name: &'static str,
    pid: u64,
    endpoint: u64,
    state: u8,
    managed: bool,
}

static mut SLOTS: [ServiceSlot; MAX_SERVICES] = [
    ServiceSlot {
        id: SERVICE_ID_DISPLAY,
        name: "display",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_DEVICE_MANAGER,
        name: "device-manager",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_SETTINGS,
        name: "settings",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_ACCOUNTS,
        name: "accounts",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_PACKAGE,
        name: "package",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_AUDIO,
        name: "audio",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_NETWORK,
        name: "network",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_LOGGING,
        name: "logging",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_UPDATE,
        name: "update",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
    ServiceSlot {
        id: SERVICE_ID_RECOVERY,
        name: "recovery",
        pid: 0,
        endpoint: 0,
        state: STATE_NOT_STARTED,
        managed: true,
    },
];

static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);

const STARTUP_ORDER: [u32; 9] = [
    SERVICE_ID_LOGGING,
    SERVICE_ID_DEVICE_MANAGER,
    SERVICE_ID_SETTINGS,
    SERVICE_ID_ACCOUNTS,
    SERVICE_ID_PACKAGE,
    SERVICE_ID_AUDIO,
    SERVICE_ID_NETWORK,
    SERVICE_ID_UPDATE,
    SERVICE_ID_RECOVERY,
];

fn slots() -> &'static mut [ServiceSlot; MAX_SERVICES] {
    // Safety: the service is single-threaded; all access is serialized in the
    // event loop and startup path.
    unsafe { &mut *core::ptr::addr_of_mut!(SLOTS) }
}

fn slot_index(service_id: u32) -> Option<usize> {
    slots().iter().position(|slot| slot.id == service_id)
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

fn start_slot(index: usize, arg_handle: u64) -> bool {
    let (name, service_id) = {
        let list = slots();
        (list[index].name, list[index].id)
    };
    let (pid, endpoint) = match service_start(CONTROL_HANDLE, service_id, arg_handle) {
        Ok(pair) => pair,
        Err(status) => {
            let list = slots();
            list[index].pid = 0;
            list[index].endpoint = 0;
            list[index].state = STATE_FAILED;
            log_service_failure(name, status);
            return false;
        }
    };
    let list = slots();
    list[index].pid = pid;
    list[index].endpoint = endpoint;
    list[index].state = STATE_READY;
    log_service_started(name, pid);
    true
}

fn poll_slot(index: usize) {
    let (pid, name, state) = {
        let list = slots();
        (list[index].pid, list[index].name, list[index].state)
    };
    if pid == 0 || state == STATE_STOPPED {
        return;
    }
    match wait_try(pid) {
        Ok((0, _)) => {}
        Ok((1, code)) => {
            let list = slots();
            let endpoint = list[index].endpoint;
            list[index].pid = 0;
            list[index].endpoint = 0;
            if list[index].state != STATE_STOPPED {
                list[index].state = if code == 0 {
                    STATE_STOPPED
                } else {
                    STATE_FAILED
                };
            }
            close_handle(endpoint);
            log_service_exit(name, code);
        }
        Ok((2, _)) | Ok((_, _)) => {
            let list = slots();
            let endpoint = list[index].endpoint;
            list[index].pid = 0;
            list[index].endpoint = 0;
            if list[index].state != STATE_STOPPED {
                list[index].state = STATE_FAILED;
            }
            close_handle(endpoint);
        }
        Err(_) => {}
    }
}

fn poll_all_children() {
    let mut index = 0usize;
    while index < MAX_SERVICES {
        poll_slot(index);
        index += 1;
    }
}

fn start_initial_services() {
    let mut index = 0usize;
    while index < STARTUP_ORDER.len() {
        let service_id = STARTUP_ORDER[index];
        if let Some(slot) = slot_index(service_id) {
            if slots()[slot].pid == 0 && slots()[slot].state == STATE_NOT_STARTED {
                let arg_handle = match service_id {
                    SERVICE_ID_SETTINGS | SERVICE_ID_ACCOUNTS | SERVICE_ID_PACKAGE
                    | SERVICE_ID_AUDIO | SERVICE_ID_LOGGING | SERVICE_ID_UPDATE
                    | SERVICE_ID_RECOVERY => STORAGE_HANDLE,
                    _ => 0,
                };
                let _ = start_slot(slot, arg_handle);
            }
        }
        index += 1;
    }
}

/// Returns `(pid, endpoint, state)` and lazily starts display when requested.
fn resolve_service(service_id: u32, allow_start: bool) -> (u64, u64, u8) {
    let Some(index) = slot_index(service_id) else {
        return (0, 0, STATE_FAILED);
    };
    poll_slot(index);
    let (pid, endpoint, state) = {
        let list = slots();
        (list[index].pid, list[index].endpoint, list[index].state)
    };
    if pid != 0 && state == STATE_READY && endpoint != 0 {
        return (pid, endpoint, state);
    }
    if allow_start
        && service_id == SERVICE_ID_DISPLAY
        && pid == 0
        && (state == STATE_NOT_STARTED || state == STATE_STOPPED || state == STATE_FAILED)
    {
        if start_slot(index, 0) {
            poll_slot(index);
            let list = slots();
            return (list[index].pid, list[index].endpoint, list[index].state);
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

fn handle_get_service(reply_handle: u64, request: &RegistryRequest, temp_endpoint: u64) -> bool {
    let (endpoint, state) = if request.arg == SERVICE_ID_STORAGE {
        (STORAGE_HANDLE, STATE_READY)
    } else {
        let (_, endpoint, state) = resolve_service(request.arg, true);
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

fn handle_stop_service(reply_handle: u64, request: &RegistryRequest) -> bool {
    if request.arg != SERVICE_ID_DISPLAY {
        return send_registry_reply(reply_handle, request, STATUS_NOT_SUPPORTED, 0);
    }
    let Some(index) = slot_index(SERVICE_ID_DISPLAY) else {
        return send_registry_reply(reply_handle, request, STATUS_NOT_FOUND, 0);
    };
    poll_slot(index);
    let (pid, endpoint) = {
        let list = slots();
        (list[index].pid, list[index].endpoint)
    };
    if pid == 0 {
        let list = slots();
        list[index].state = STATE_STOPPED;
        return send_registry_reply(reply_handle, request, STATUS_OK, STATE_STOPPED as u32);
    }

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
    let list = slots();
    if exited {
        close_handle(endpoint);
        list[index].pid = 0;
        list[index].endpoint = 0;
        list[index].state = STATE_STOPPED;
        log_text("[SVC-MGR] display stopped\n");
        send_registry_reply(reply_handle, request, STATUS_OK, STATE_STOPPED as u32)
    } else {
        list[index].state = STATE_FAILED;
        log_text("[SVC-MGR] display stop timeout\n");
        // Keep truthfully reporting BUSY; the caller must not assume stopped.
        let _ = (pid, endpoint);
        send_registry_reply(reply_handle, request, STATUS_BUSY, STATE_FAILED as u32)
    }
}

fn handle_registry_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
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
    let temp_endpoint = if handle_count >= 1 {
        installed_handles[0]
    } else {
        0
    };
    match request.opcode {
        OP_GET_SERVICE => {
            if temp_endpoint == 0 {
                let _ = send_registry_reply(reply_handle, &request, STATUS_INVALID_ARGUMENT, 0);
            } else {
                let _ = handle_get_service(reply_handle, &request, temp_endpoint);
            }
        }
        OP_STOP_SERVICE => {
            let _ = handle_stop_service(reply_handle, &request);
        }
        OP_STATUS => {
            let state = if request.arg == SERVICE_ID_STORAGE {
                STATE_READY
            } else {
                resolve_service(request.arg, false).2
            };
            let _ = send_registry_reply(reply_handle, &request, STATUS_OK, state as u32);
        }
        OP_LIST => {
            let count = slots()
                .iter()
                .filter(|slot| slot.managed && slot.state == STATE_READY)
                .count() as u32
                + 1;
            let _ = send_registry_reply(reply_handle, &request, STATUS_OK, count);
        }
        _ => {
            let _ = send_registry_reply(reply_handle, &request, STATUS_NOT_SUPPORTED, 0);
        }
    }
    if temp_endpoint != 0 {
        close_handle(temp_endpoint);
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[SVC-MGR] FAILED: panic\n");
    exit_process(1)
}

fn event_loop() -> ! {
    loop {
        poll_all_children();
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() };
        match ipc_receive_poll(ENDPOINT_HANDLE, buffer_ptr, MAX_IPC as u32, 1) {
            Ok(response) => {
                if response.reply_handle == 0 {
                    continue;
                }
                let payload_len = response.payload_len as usize;
                if payload_len > MAX_IPC {
                    continue;
                }
                handle_registry_request(
                    response.reply_handle,
                    payload_len,
                    response.handle_count,
                    response.installed_handles,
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
    start_initial_services();
    log_text("[SVC-MGR] ready\n");
    event_loop()
}
