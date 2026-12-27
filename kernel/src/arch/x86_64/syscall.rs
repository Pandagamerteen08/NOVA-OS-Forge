//! Kernel syscall entry through the `int 0x80` gate.
//!
//! The entry stub builds the same 22-word register frame as an interrupt gate
//! and passes it to the Rust handler. Normal calls restore every register and
//! return with `iretq`. `SYS_EXIT`, `SYS_YIELD` and a blocking `SYS_WAIT`
//! abandon the syscall stack after saving the user frame and resume through the
//! concurrent user scheduler instead.
//!
//! The gate is an interrupt gate, so `IF` is clear during the handler. A timer
//! interrupt cannot preempt a running syscall.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_syscall::{
    ABI_RECORD_VERSION, AssetInfoRequest, AssetInfoResponse, AssetReadRequest, AssetReadResponse,
    AudioInfoRequest, AudioInfoResponse, AudioWriteRequest, AudioWriteResponse, BlockFlushRequest,
    BlockFlushResponse, BlockInfoRequest, BlockInfoResponse, BlockReadRequest, BlockReadResponse,
    BlockWriteRequest, BlockWriteResponse, DeviceListRequest, DeviceListResponse, ERROR_ARGUMENT,
    ERROR_FAULT, ERROR_INVALID, ERROR_PERMISSION, ERROR_STATE, EndpointCreateRequest,
    EndpointCreateResponse, HandleCloseRequest, HandleCloseResponse, HandleInfoRequest,
    HandleInfoResponse, IdentityBindRequest, IdentityBindResponse, IdentityInfoRequest,
    IdentityInfoResponse, IdentityVerifyRequest, IdentityVerifyResponse, InputPollRequest,
    InputPollResponse, InputStatusRequest, InputStatusResponse, IpcCallRequest, IpcCallResponse,
    IpcCancelRequest, IpcCancelResponse, IpcReceiveIdentityResponse, IpcReceiveRequest,
    IpcReceiveResponse, IpcReplyRequest, IpcReplyResponse, IpcSendRequest, IpcSendResponse,
    KEY_EVENT_BYTES, MAX_SPAWN_IMAGE_BYTES, MAX_WRITE_BYTES, MEMORY_FLAG_FRAMES, MEMORY_FLAG_HEAP,
    MEMORY_INFO_BYTES, NetInfoRequest, NetInfoResponse, NetRxRequest, NetRxResponse, NetTxRequest,
    NetTxResponse, NexeSpawnRequest, NexeSpawnResponse, PROCESS_INFO_BYTES, PROCESS_SNAPSHOT_BYTES,
    PowerRequest, PowerResponse, RandomRequest, RandomResponse, ResponseHeader,
    STATUS_INVALID_ARGUMENT, SURFACE_INFO_BYTES, SURFACE_PRESENT_BYTES, SYS_ASSET_INFO,
    SYS_ASSET_READ, SYS_AUDIO_INFO, SYS_AUDIO_WRITE, SYS_BLOCK_FLUSH, SYS_BLOCK_INFO,
    SYS_BLOCK_READ, SYS_BLOCK_WRITE, SYS_DEVICE_LIST, SYS_ENDPOINT_CREATE, SYS_EXIT, SYS_GETPID,
    SYS_GETPPID, SYS_HANDLE_CLOSE, SYS_HANDLE_INFO, SYS_IDENTITY_BIND, SYS_IDENTITY_INFO,
    SYS_IDENTITY_VERIFY, SYS_INPUT_POLL, SYS_INPUT_STATUS, SYS_IPC_CALL, SYS_IPC_CANCEL,
    SYS_IPC_RECEIVE, SYS_IPC_RECEIVE_IDENTITY, SYS_IPC_REPLY, SYS_IPC_SEND, SYS_KEY_READ,
    SYS_MEMORY_INFO, SYS_NET_INFO, SYS_NET_RX, SYS_NET_TX, SYS_NEXE_SPAWN, SYS_POWER,
    SYS_PROCESS_INFO, SYS_RANDOM, SYS_SERVICE_START, SYS_SHARED_SURFACE_CREATE,
    SYS_SHARED_SURFACE_INFO, SYS_SHARED_SURFACE_MAP, SYS_SHARED_SURFACE_UNMAP, SYS_SPAWN,
    SYS_SURFACE_INFO, SYS_SURFACE_PRESENT, SYS_SYSTEM_INFO, SYS_UPTIME_INFO, SYS_WAIT,
    SYS_WAIT_TRY, SYS_WRITE, SYS_YIELD, SYSTEM_INFO_BYTES, ServiceStartRequest,
    ServiceStartResponse, SharedSurfaceCreateRequest, SharedSurfaceCreateResponse,
    SharedSurfaceInfoRequest, SharedSurfaceInfoResponse, SharedSurfaceMapRequest,
    SharedSurfaceMapResponse, SharedSurfaceUnmapRequest, SharedSurfaceUnmapResponse,
    UPTIME_INFO_BYTES, WaitTryRequest, WaitTryResponse, dispatch, is_error, is_valid_exit_status,
};

use super::idt;

/// Vector used by the software syscall gate.
pub const SYSCALL_VECTOR: u8 = 0x80;

/// ABI version reported in the read-only system-information record.
const INFO_ABI_VERSION: u32 = 0x0410;

/// OS release string reported by `SYS_SYSTEM_INFO`.
const OS_RELEASE: &str = "0.1";

/// Page size reported by `SYS_MEMORY_INFO`, in bytes.
const INFO_PAGE_SIZE_BYTES: u64 = 4096;

/// Frame index of the saved first argument (`rdi`).
const FRAME_ARG_A: usize = 9;

/// Frame index of the saved second argument (`rsi`).
const FRAME_ARG_B: usize = 10;

/// Frame index of the saved third argument (`rdx`).
const FRAME_ARG_C: usize = 11;

/// Frame index of the saved fourth argument (`r10`).
const FRAME_ARG_D: usize = 5;

/// Frame index of the saved return register (`rax`).
const FRAME_RESULT: usize = 14;

/// Frame index of the saved instruction pointer (`rip`).
const FRAME_RIP: usize = 17;

/// Frame index of the saved code segment selector (`cs`).
const FRAME_CS: usize = 18;

/// Bounded copy buffer for one `SYS_SPAWN` image. The syscall runs with
/// interrupts disabled on one processor, so this static buffer has one owner.
static mut SPAWN_IMAGE: [u8; MAX_SPAWN_IMAGE_BYTES as usize] = [0; MAX_SPAWN_IMAGE_BYTES as usize];

/// Bounded copy buffer for one presented surface rectangle.
static mut PRESENT_PIXELS: [u32; crate::display_service::MAX_PRESENT_PIXELS] =
    [0; crate::display_service::MAX_PRESENT_PIXELS];

/// Number of syscalls that reached the kernel handler.
pub static SYSCALL_CALLS: AtomicU64 = AtomicU64::new(0);

/// Number of unknown syscall numbers.
pub static SYSCALL_ERRORS: AtomicU64 = AtomicU64::new(0);

/// Last result returned to a caller.
pub static SYSCALL_LAST_RESULT: AtomicU64 = AtomicU64::new(0);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_syscall_stub
    nova_syscall_stub:
        // A ring-3 caller can set DF with `std`. Clear it before entering
        // Rust so compiler-generated string operations run forward. The
        // saved RFLAGS on the interrupt frame still restore the user's DF.
        cld

        // Build the normal 22-word interrupt frame. The CPU has already
        // pushed RIP, CS, RFLAGS (and RSP, SS for a ring-3 caller). Push the
        // normalized vector/error pair and every general register below it.
        push 0
        push 0x80
        push rax
        push rbx
        push rcx
        push rdx
        push rsi
        push rdi
        push rbp
        push r8
        push r9
        push r10
        push r11
        push r12
        push r13
        push r14
        push r15

        // rbx is saved in the frame. Use it to recover the frame pointer after
        // the Rust handler returns.
        mov rbx, rsp
        mov rdi, rsp
        and rsp, -16
        call nova_syscall_handler
        mov rsp, rbx

        pop r15
        pop r14
        pop r13
        pop r12
        pop r11
        pop r10
        pop r9
        pop r8
        pop rbp
        pop rdi
        pop rsi
        pop rdx
        pop rcx
        pop rbx
        pop rax

        // Drop the normalized vector/error pair and return to the caller.
        add rsp, 16
        iretq
"#
);

unsafe extern "C" {
    fn nova_syscall_stub();
}

/// Installs the syscall gate.
///
/// The permanent IDT must be active and maskable interrupts must be disabled.
pub fn initialize() -> Result<(), &'static str> {
    let stub = stub_address();

    // Safety: the IDT is active and the caller keeps interrupts disabled.
    unsafe {
        idt::install_user_interrupt_gate(SYSCALL_VECTOR, stub, 0)?;
    }

    let gate = idt::gate(SYSCALL_VECTOR as usize);

    // DPL 3 lets ring-3 code execute `int 0x80`.
    if !gate.is_present() || gate.handler() != stub || gate.attributes() & 0x60 != 0x60 {
        return Err("the syscall gate did not install");
    }

    Ok(())
}

/// Returns the syscall stub address.
pub fn stub_address() -> u64 {
    nova_syscall_stub as *const () as u64
}

/// Runs one syscall from kernel code.
///
/// The gate must be installed by [`initialize`].
///
/// # Safety
///
/// The syscall gate must be installed and the caller must accept that the
/// caller-saved registers `rax`, `rdi`, `rsi`, `rdx`, `rcx`, `r8`, `r9`, `r10`
/// and `r11` may change and that the handler may modify memory. Callee-saved
/// registers `rbx`, `rbp` and `r12` through `r15` are preserved by the stub.
pub unsafe fn invoke(number: u64, a: u64, b: u64, c: u64) -> u64 {
    let result: u64;

    // Safety: the syscall gate is installed. The stub and the SysV C handler
    // clobber every caller-saved register; all of them are declared here so
    // the compiler cannot keep a live value in one across the call.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            inlateout("rdi") a => _,
            inlateout("rsi") b => _,
            inlateout("rdx") c => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r10") _,
            lateout("r11") _,
        );
    }

    result
}

/// Receives one syscall frame from assembly.
///
/// The frame pointer points at the saved `r15` word. The handler writes the
/// normal return value into the saved `rax` slot. Exit, yield and a blocking
/// wait never return through this path.
#[unsafe(no_mangle)]
pub extern "C" fn nova_syscall_handler(frame: *mut u64) -> u64 {
    if frame.is_null() {
        return ERROR_STATE;
    }

    if let Err(reason) = crate::user_sched::sanitize_syscall_frame(frame) {
        // Safety: the frame is the live ring-3 frame; its saved RIP is read
        // only for the fault record before the task is terminated.
        let instruction_pointer = unsafe { *frame.add(FRAME_RIP) };

        unsafe {
            crate::serial::write_string("[SYSCALL] Rejected user frame: ");
            crate::serial::write_line(reason);
        }

        // Contain the rejected frame in both the sequential and concurrent
        // user paths. The syscall gate runs with interrupts disabled, so this
        // abandons the syscall stack and returns through the saved kernel
        // context instead of halting the whole kernel.
        crate::sched::user_fault(13, 0, instruction_pointer, 0);
    }

    // Safety: the assembly stub built a valid 22-word frame for a ring-3
    // caller, or a valid 20-word frame for a ring-0 caller. Normal calls only
    // read the saved general registers at indices below 17.
    let (number, a, b, c, d) = unsafe {
        (
            *frame.add(FRAME_RESULT),
            *frame.add(FRAME_ARG_A),
            *frame.add(FRAME_ARG_B),
            *frame.add(FRAME_ARG_C),
            *frame.add(FRAME_ARG_D),
        )
    };

    // Safety: sanitize_syscall_frame above accepted this frame. CS is present
    // in both the 20-word ring-0 and 22-word ring-3 frames.
    let from_user = unsafe { *frame.add(FRAME_CS) & 3 == 3 };

    SYSCALL_CALLS.fetch_add(1, Ordering::SeqCst);

    let result = match number {
        // Process calls require a ring-3 caller. Kernel-mode `int 0x80` calls
        // are limited to the pure ABI checks.
        SYS_EXIT if !from_user => ERROR_STATE,
        // A status in the error range would make SYS_WAIT's success result
        // indistinguishable from an error. Reject it as an invalid argument.
        SYS_EXIT if !is_valid_exit_status(a) => ERROR_ARGUMENT,
        SYS_EXIT => crate::sched::user_exit(a),
        SYS_GETPID if from_user => getpid(),
        SYS_GETPPID if from_user => getppid(),
        SYS_WRITE if from_user => write_user(a, b),
        SYS_YIELD if from_user => {
            if crate::user_sched::active() {
                crate::user_sched::yield_current(frame);
            } else {
                ERROR_STATE
            }
        }
        SYS_SPAWN if from_user => spawn_child(a, b),
        SYS_WAIT if from_user => wait_child(a, frame),
        SYS_SURFACE_INFO if from_user => surface_info_user(a, b),
        SYS_SURFACE_PRESENT if from_user => surface_present_user(a, b),
        SYS_KEY_READ if from_user => read_key_user(a, b, frame),
        SYS_SYSTEM_INFO if from_user => system_info_user(a, b),
        SYS_MEMORY_INFO if from_user => memory_info_user(a, b),
        SYS_PROCESS_INFO if from_user => process_info_user(a, b),
        SYS_UPTIME_INFO if from_user => uptime_info_user(a, b),
        SYS_HANDLE_CLOSE
        | SYS_HANDLE_INFO
        | SYS_ENDPOINT_CREATE
        | SYS_IPC_SEND
        | SYS_IPC_RECEIVE
        | SYS_IPC_RECEIVE_IDENTITY
        | SYS_IDENTITY_BIND
        | SYS_IDENTITY_INFO
        | SYS_IDENTITY_VERIFY
        | SYS_IPC_REPLY
        | SYS_IPC_CANCEL
        | SYS_BLOCK_INFO
        | SYS_BLOCK_READ
        | SYS_SERVICE_START
        | SYS_IPC_CALL
        | SYS_INPUT_POLL
        | SYS_INPUT_STATUS
        | SYS_SHARED_SURFACE_CREATE
        | SYS_SHARED_SURFACE_INFO
        | SYS_SHARED_SURFACE_MAP
        | SYS_SHARED_SURFACE_UNMAP
        | SYS_BLOCK_WRITE
        | SYS_BLOCK_FLUSH
        | SYS_POWER
        | SYS_NEXE_SPAWN
        | SYS_AUDIO_INFO
        | SYS_AUDIO_WRITE
        | SYS_NET_INFO
        | SYS_NET_TX
        | SYS_NET_RX
        | SYS_DEVICE_LIST
        | SYS_WAIT_TRY
        | SYS_ASSET_INFO
        | SYS_ASSET_READ
        | SYS_RANDOM
            if from_user =>
        {
            extended_user_call(number, frame, a, b, c, d)
        }
        SYS_GETPID
        | SYS_GETPPID
        | SYS_WRITE
        | SYS_YIELD
        | SYS_SPAWN
        | SYS_WAIT
        | SYS_SURFACE_INFO
        | SYS_SURFACE_PRESENT
        | SYS_KEY_READ
        | SYS_SYSTEM_INFO
        | SYS_MEMORY_INFO
        | SYS_PROCESS_INFO
        | SYS_UPTIME_INFO
        | SYS_HANDLE_CLOSE
        | SYS_HANDLE_INFO
        | SYS_ENDPOINT_CREATE
        | SYS_IPC_SEND
        | SYS_IPC_RECEIVE
        | SYS_IPC_RECEIVE_IDENTITY
        | SYS_IDENTITY_BIND
        | SYS_IDENTITY_INFO
        | SYS_IDENTITY_VERIFY
        | SYS_IPC_REPLY
        | SYS_IPC_CANCEL
        | SYS_BLOCK_INFO
        | SYS_BLOCK_READ
        | SYS_SERVICE_START
        | SYS_IPC_CALL
        | SYS_INPUT_POLL
        | SYS_INPUT_STATUS
        | SYS_SHARED_SURFACE_CREATE
        | SYS_SHARED_SURFACE_INFO
        | SYS_SHARED_SURFACE_MAP
        | SYS_SHARED_SURFACE_UNMAP
        | SYS_BLOCK_WRITE
        | SYS_BLOCK_FLUSH
        | SYS_POWER
        | SYS_NEXE_SPAWN
        | SYS_AUDIO_INFO
        | SYS_AUDIO_WRITE
        | SYS_NET_INFO
        | SYS_NET_TX
        | SYS_NET_RX
        | SYS_DEVICE_LIST
        | SYS_WAIT_TRY
        | SYS_ASSET_INFO
        | SYS_ASSET_READ
        | SYS_RANDOM => ERROR_STATE,
        _ => dispatch(number, a, b, c),
    };

    SYSCALL_LAST_RESULT.store(result, Ordering::SeqCst);

    if is_error(result) {
        let errors = SYSCALL_ERRORS.fetch_add(1, Ordering::SeqCst) + 1;

        if result == ERROR_INVALID && errors == 1 {
            unsafe {
                crate::serial::write_string("[SYSCALL] Unknown syscall number: ");
                crate::write_number(number);
                crate::serial::write_line("");
            }
        }
    }

    // Safety: the frame is live on the kernel stack until assembly restores it.
    unsafe {
        *frame.add(FRAME_RESULT) = result;
    }

    result
}

/// Handles one versioned four-argument capability, IPC or service syscall.
///
/// The request and response lengths must exactly match the selected ABI
/// record. The complete request is copied from user memory before any kernel
/// action, and the complete response range is validated writable before any
/// side effect. A malformed record header writes a versioned error response
/// with `STATUS_INVALID_ARGUMENT`; a failed pointer or length check returns the
/// matching legacy `ERROR_*` value and changes no state.
fn extended_user_call(
    number: u64,
    frame: *mut u64,
    req_ptr: u64,
    req_len: u64,
    resp_ptr: u64,
    resp_len: u64,
) -> u64 {
    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        return ERROR_STATE;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    match number {
        SYS_HANDLE_CLOSE => with_record::<HandleCloseRequest, HandleCloseResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_handle_close(pid, request, response),
        ),
        SYS_HANDLE_INFO => with_record::<HandleInfoRequest, HandleInfoResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_handle_info(pid, request, response),
        ),
        SYS_ENDPOINT_CREATE => with_record::<EndpointCreateRequest, EndpointCreateResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_endpoint_create(pid, request, response),
        ),
        SYS_IPC_SEND => with_record::<IpcSendRequest, IpcSendResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_send(pid, frame, request, response),
        ),
        SYS_IPC_CALL => with_record::<IpcCallRequest, IpcCallResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_call(pid, frame, request, response),
        ),
        SYS_IPC_RECEIVE => with_record::<IpcReceiveRequest, IpcReceiveResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_receive(pid, frame, request, response),
        ),
        SYS_IPC_RECEIVE_IDENTITY => {
            with_record::<IpcReceiveRequest, IpcReceiveIdentityResponse, _>(
                space,
                req_ptr,
                req_len,
                resp_ptr,
                resp_len,
                |request, response| {
                    crate::ipc::syscall_receive_identity(pid, frame, request, response)
                },
            )
        }
        SYS_IDENTITY_BIND => with_record::<IdentityBindRequest, IdentityBindResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::principal::syscall_identity_bind(pid, request, response),
        ),
        SYS_IDENTITY_INFO => with_record::<IdentityInfoRequest, IdentityInfoResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::principal::syscall_identity_info(pid, request, response),
        ),
        SYS_IDENTITY_VERIFY => with_record::<IdentityVerifyRequest, IdentityVerifyResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::principal::syscall_identity_verify(pid, request, response),
        ),
        SYS_IPC_REPLY => with_record::<IpcReplyRequest, IpcReplyResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_reply(pid, request, response),
        ),
        SYS_IPC_CANCEL => with_record::<IpcCancelRequest, IpcCancelResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::ipc::syscall_cancel(pid, request, response),
        ),
        SYS_BLOCK_INFO => with_record::<BlockInfoRequest, BlockInfoResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_block_info(pid, request, response),
        ),
        SYS_BLOCK_READ => with_record::<BlockReadRequest, BlockReadResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_block_read(pid, request, response),
        ),
        SYS_SERVICE_START => with_record::<ServiceStartRequest, ServiceStartResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_service_start(pid, request, response),
        ),
        SYS_INPUT_POLL => with_record::<InputPollRequest, InputPollResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_input_poll(pid, request, response),
        ),
        SYS_INPUT_STATUS => with_record::<InputStatusRequest, InputStatusResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_input_status(pid, request, response),
        ),
        SYS_SHARED_SURFACE_CREATE => {
            with_record::<SharedSurfaceCreateRequest, SharedSurfaceCreateResponse, _>(
                space,
                req_ptr,
                req_len,
                resp_ptr,
                resp_len,
                |request, response| crate::shared_surface::syscall_create(pid, request, response),
            )
        }
        SYS_SHARED_SURFACE_INFO => {
            with_record::<SharedSurfaceInfoRequest, SharedSurfaceInfoResponse, _>(
                space,
                req_ptr,
                req_len,
                resp_ptr,
                resp_len,
                |request, response| crate::shared_surface::syscall_info(pid, request, response),
            )
        }
        SYS_SHARED_SURFACE_MAP => {
            with_record::<SharedSurfaceMapRequest, SharedSurfaceMapResponse, _>(
                space,
                req_ptr,
                req_len,
                resp_ptr,
                resp_len,
                |request, response| crate::shared_surface::syscall_map(pid, request, response),
            )
        }
        SYS_SHARED_SURFACE_UNMAP => {
            with_record::<SharedSurfaceUnmapRequest, SharedSurfaceUnmapResponse, _>(
                space,
                req_ptr,
                req_len,
                resp_ptr,
                resp_len,
                |request, response| crate::shared_surface::syscall_unmap(pid, request, response),
            )
        }
        SYS_BLOCK_WRITE => with_record::<BlockWriteRequest, BlockWriteResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_block_write(pid, request, response),
        ),
        SYS_BLOCK_FLUSH => with_record::<BlockFlushRequest, BlockFlushResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::service::syscall_block_flush(pid, request, response),
        ),
        SYS_POWER => with_record::<PowerRequest, PowerResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::power::syscall_power(pid, request, response),
        ),
        SYS_NEXE_SPAWN => with_record::<NexeSpawnRequest, NexeSpawnResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::nexe::syscall_nexe_spawn(pid, request, response),
        ),
        SYS_AUDIO_INFO => with_record::<AudioInfoRequest, AudioInfoResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_audio_info(pid, request, response),
        ),
        SYS_AUDIO_WRITE => with_record::<AudioWriteRequest, AudioWriteResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_audio_write(pid, request, response),
        ),
        SYS_NET_INFO => with_record::<NetInfoRequest, NetInfoResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_net_info(pid, request, response),
        ),
        SYS_NET_TX => with_record::<NetTxRequest, NetTxResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_net_tx(pid, request, response),
        ),
        SYS_NET_RX => with_record::<NetRxRequest, NetRxResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_net_rx(pid, request, response),
        ),
        SYS_DEVICE_LIST => with_record::<DeviceListRequest, DeviceListResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_device_list(pid, request, response),
        ),
        SYS_WAIT_TRY => with_record::<WaitTryRequest, WaitTryResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_wait_try(pid, request, response),
        ),
        SYS_ASSET_INFO => with_record::<AssetInfoRequest, AssetInfoResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_asset_info(pid, request, response),
        ),
        SYS_ASSET_READ => with_record::<AssetReadRequest, AssetReadResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_asset_read(pid, request, response),
        ),
        SYS_RANDOM => with_record::<RandomRequest, RandomResponse, _>(
            space,
            req_ptr,
            req_len,
            resp_ptr,
            resp_len,
            |request, response| crate::hardware::syscall_random(pid, request, response),
        ),
        _ => ERROR_INVALID,
    }
}

/// Copies, validates and dispatches one fixed request/response record.
fn with_record<Req: Copy, Resp: Copy, F>(
    space: &crate::arch::x86_64::process::AddressSpace,
    req_ptr: u64,
    req_len: u64,
    resp_ptr: u64,
    resp_len: u64,
    handler: F,
) -> u64
where
    F: FnOnce(&Req, u64) -> u64,
{
    let req_size = core::mem::size_of::<Req>();
    let resp_size = core::mem::size_of::<Resp>();

    if req_len != req_size as u64 || resp_len != resp_size as u64 {
        return ERROR_ARGUMENT;
    }

    // Safety: every ABI request record is `repr(C)` plain integer and array
    // data with no references. Zeroed bytes are a valid placeholder before the
    // complete user copy overwrites every byte.
    let mut request = unsafe { core::mem::MaybeUninit::<Req>::zeroed().assume_init() };
    // Safety: the local request value is live and its byte view is exactly
    // `req_size` bytes.
    let request_bytes = unsafe {
        core::slice::from_raw_parts_mut((&mut request as *mut Req).cast::<u8>(), req_size)
    };

    if space.copy_from_user(req_ptr, request_bytes).is_err() {
        return ERROR_FAULT;
    }

    let version = read_u32(request_bytes, 0);
    let length = read_u32(request_bytes, 4);

    if space
        .validate_user_range(resp_ptr, resp_size as u64, true)
        .is_err()
    {
        return ERROR_FAULT;
    }

    if version != ABI_RECORD_VERSION || length != req_size as u32 {
        // Safety: the response record is `repr(C)` plain data. Zeroing it
        // initializes any padding before the two header words are written.
        let mut response = unsafe { core::mem::MaybeUninit::<Resp>::zeroed().assume_init() };
        // Safety: the local response value is live and its byte view is
        // exactly `resp_size` bytes, at least the eight-byte header.
        let response_bytes = unsafe {
            core::slice::from_raw_parts_mut((&mut response as *mut Resp).cast::<u8>(), resp_size)
        };
        let header = ResponseHeader::new(STATUS_INVALID_ARGUMENT);
        let _ = header;
        write_u32(response_bytes, 0, ABI_RECORD_VERSION);
        write_u32(response_bytes, 4, STATUS_INVALID_ARGUMENT as u32);

        return if space.copy_to_user(resp_ptr, response_bytes).is_ok() {
            0
        } else {
            ERROR_FAULT
        };
    }

    handler(&request, resp_ptr)
}

/// Returns true when PID names the running process record.
fn is_running_process(pid: u64) -> bool {
    pid != 0 && crate::process::state(pid) == crate::process::ProcessState::Running
}

/// Returns the calling process identifier.
fn getpid() -> u64 {
    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        ERROR_STATE
    } else {
        pid
    }
}

/// Returns the calling process's parent identifier.
///
/// A root process returns zero. A live child returns its exact parent PID.
/// If the parent has finished, is missing, or the caller has no observable
/// parent record, the call returns zero. A missing or stale caller process
/// record returns `ERROR_STATE` instead of exposing a stale identifier.
fn getppid() -> u64 {
    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        return ERROR_STATE;
    }

    let Some(parent) = crate::process::parent_pid(pid) else {
        return 0;
    };

    if parent == 0 {
        return 0;
    }

    match crate::process::state(parent) {
        crate::process::ProcessState::Exited | crate::process::ProcessState::Faulted => 0,
        state if state.is_live() => parent,
        _ => 0,
    }
}

/// Copies one validated user buffer to the serial console.
///
/// The pointer is never dereferenced directly. The active process page tables
/// must map every byte as user readable.
fn write_user(address: u64, length: u64) -> u64 {
    if length == 0 || length > MAX_WRITE_BYTES {
        return ERROR_ARGUMENT;
    }

    if !is_running_process(crate::process::active_pid()) {
        return ERROR_STATE;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    let mut buffer = [0u8; MAX_WRITE_BYTES as usize];
    let bytes = &mut buffer[..length as usize];

    if space.copy_from_user(address, bytes).is_err() {
        return ERROR_FAULT;
    }

    for byte in bytes {
        // Safety: COM1 is initialized before the syscall gate is installed.
        unsafe {
            crate::serial::write_byte(*byte);
        }
    }

    length
}

/// Copies and loads one user-supplied ELF64 image as a child process.
fn spawn_child(address: u64, length: u64) -> u64 {
    if !crate::user_sched::active() {
        return ERROR_STATE;
    }

    if length == 0 || length > MAX_SPAWN_IMAGE_BYTES {
        return ERROR_ARGUMENT;
    }

    let parent_pid = crate::process::active_pid();

    if !is_running_process(parent_pid) {
        return ERROR_STATE;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    let length = length as usize;

    // Safety: the syscall runs on one processor with interrupts disabled. The
    // static buffer is used only for this one synchronous load.
    let image = unsafe { &mut *core::ptr::addr_of_mut!(SPAWN_IMAGE) };
    let bytes = &mut image[..length];

    if space.copy_from_user(address, bytes).is_err() {
        return ERROR_FAULT;
    }

    match crate::user_sched::spawn(bytes, parent_pid) {
        Ok(pid) => pid,
        Err(error) => spawn_error_result(error),
    }
}

/// Maps one spawn failure to the syscall error classes.
///
/// Invalid ELF images are argument errors. Table, task, address-space and
/// verification failures are state errors, not caller argument errors.
fn spawn_error_result(error: crate::user_sched::SpawnError) -> u64 {
    use crate::arch::x86_64::loader::LoadError;
    use crate::process::CreateError;
    use crate::user_sched::SpawnError;

    match error {
        SpawnError::Inactive | SpawnError::TaskFull | SpawnError::Register => ERROR_STATE,
        SpawnError::Process(CreateError::Load(
            LoadError::Elf(_)
            | LoadError::ImageTooLarge
            | LoadError::StackOverlap
            | LoadError::EntryNotMapped
            | LoadError::EntryWritable
            | LoadError::EntryNotExecutable,
        )) => ERROR_ARGUMENT,
        SpawnError::Process(_) => ERROR_STATE,
    }
}

/// Copies the bounded display geometry to the owning process.
fn surface_info_user(address: u64, length: u64) -> u64 {
    if length != SURFACE_INFO_BYTES {
        return ERROR_ARGUMENT;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };
    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        return ERROR_STATE;
    }

    if space
        .validate_user_range(address, SURFACE_INFO_BYTES, true)
        .is_err()
    {
        return ERROR_FAULT;
    }

    let info = match crate::display_service::info(pid) {
        Ok(info) => info,
        Err(error) => return error,
    };

    let mut bytes = [0u8; SURFACE_INFO_BYTES as usize];
    write_u32(&mut bytes, 0, info.width);
    write_u32(&mut bytes, 4, info.height);
    write_u32(&mut bytes, 8, info.format);
    write_u32(&mut bytes, 12, info.bytes_per_pixel);
    write_u32(&mut bytes, 16, info.max_present_pixels);

    if space.copy_to_user(address, &bytes).is_err() {
        return ERROR_FAULT;
    }

    0
}

/// Presents one validated rectangle of user pixels on the owning surface.
fn surface_present_user(address: u64, length: u64) -> u64 {
    if length != SURFACE_PRESENT_BYTES {
        return ERROR_ARGUMENT;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };
    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        return ERROR_STATE;
    }

    let mut descriptor = [0u8; SURFACE_PRESENT_BYTES as usize];

    if space.copy_from_user(address, &mut descriptor).is_err() {
        return ERROR_FAULT;
    }

    let x = read_u32(&descriptor, 0);
    let y = read_u32(&descriptor, 4);
    let width = read_u32(&descriptor, 8);
    let height = read_u32(&descriptor, 12);
    let pixels = read_u64(&descriptor, 16);
    let flags = read_u32(&descriptor, 24);
    let reserved = read_u32(&descriptor, 28);

    if flags != 0 || reserved != 0 {
        return ERROR_ARGUMENT;
    }

    let count = match crate::display_service::validate_rect(x, y, width, height) {
        Ok(count) => count,
        Err(error) => return error,
    };
    let byte_count = match count
        .checked_mul(4)
        .and_then(|bytes| u64::try_from(bytes).ok())
    {
        Some(bytes) => bytes,
        None => return ERROR_ARGUMENT,
    };

    // Validate the complete pixel range before the ownership check, so a
    // malformed or hostile buffer is rejected as a fault and never copied.
    if space
        .validate_user_range(pixels, byte_count, false)
        .is_err()
    {
        return ERROR_FAULT;
    }

    if let Err(error) = crate::display_service::require_owner(pid) {
        return error;
    }

    // Safety: the syscall runs with interrupts disabled on one processor, so
    // the static buffer has one owner. The byte view covers exactly `count`
    // initialized u32 pixels.
    let buffer = unsafe { &mut *core::ptr::addr_of_mut!(PRESENT_PIXELS) };
    let bytes =
        unsafe { core::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), count * 4) };

    if space.copy_from_user(pixels, bytes).is_err() {
        return ERROR_FAULT;
    }

    match crate::display_service::present(pid, x, y, width, height, &buffer[..count]) {
        Ok(()) => 0,
        Err(error) => error,
    }
}

/// Reads one ordered keyboard event for the owning process, blocking when none
/// is queued.
fn read_key_user(address: u64, length: u64, frame: *mut u64) -> u64 {
    if length != KEY_EVENT_BYTES {
        return ERROR_ARGUMENT;
    }

    if !crate::user_sched::active() {
        return ERROR_STATE;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };
    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        return ERROR_STATE;
    }

    if space
        .validate_user_range(address, KEY_EVENT_BYTES, true)
        .is_err()
    {
        return ERROR_FAULT;
    }

    if crate::drivers::keyboard::input_owner() != pid {
        return ERROR_PERMISSION;
    }

    if let Some(event) = crate::drivers::keyboard::peek_service_event_for(pid) {
        let mut bytes = [0u8; KEY_EVENT_BYTES as usize];
        write_u16(&mut bytes, 0, event.code);
        bytes[2] = if event.pressed { 1 } else { 0 };
        bytes[3] = event.modifiers;

        if space.copy_to_user(address, &bytes).is_err() {
            return ERROR_FAULT;
        }

        if crate::drivers::keyboard::pop_service_event_for(pid).is_none() {
            return ERROR_STATE;
        }

        return KEY_EVENT_BYTES;
    }

    crate::user_sched::input_wait(frame, pid, address)
}

/// Validates the common output-buffer contract for the read-only info calls.
///
/// Order: exact byte count, active ring-3 caller in the running state, live
/// address space, then a complete writable user range. The record content is
/// collected only after this succeeds.
fn validate_info_target(address: u64, length: u64, expected: u64) -> Result<(), u64> {
    if length != expected {
        return Err(ERROR_ARGUMENT);
    }

    let pid = crate::process::active_pid();

    if !is_running_process(pid) {
        return Err(ERROR_STATE);
    }

    let Some(space) = crate::process::active_space() else {
        return Err(ERROR_STATE);
    };

    if space.validate_user_range(address, expected, true).is_err() {
        return Err(ERROR_FAULT);
    }

    Ok(())
}

/// Writes a NUL-padded ASCII identity field into a fixed-size record slot.
fn write_fixed_ascii(bytes: &mut [u8], offset: usize, width: usize, value: &str) {
    let field = &mut bytes[offset..offset + width];
    let source = value.as_bytes();
    let length = source.len().min(width.saturating_sub(1));
    field[..length].copy_from_slice(&source[..length]);
}

/// Copies the read-only system identity record to any active ring-3 caller.
///
/// Bootloader and firmware fields are compiled NOVA identity strings; the
/// kernel does not query firmware at runtime for this record.
fn system_info_user(address: u64, length: u64) -> u64 {
    if let Err(error) = validate_info_target(address, length, SYSTEM_INFO_BYTES) {
        return error;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    let mut bytes = [0u8; SYSTEM_INFO_BYTES as usize];
    write_u32(&mut bytes, 0, INFO_ABI_VERSION);
    write_fixed_ascii(&mut bytes, 8, 32, nova_kernel::KERNEL_NAME);
    write_fixed_ascii(&mut bytes, 40, 16, OS_RELEASE);
    write_fixed_ascii(&mut bytes, 56, 16, nova_kernel::KERNEL_VERSION);
    write_fixed_ascii(&mut bytes, 72, 16, "x86-64");
    write_fixed_ascii(&mut bytes, 88, 32, nova_kernel::KERNEL_STAGE);
    write_fixed_ascii(&mut bytes, 120, 16, "Limine");
    write_fixed_ascii(&mut bytes, 136, 16, "UEFI");

    if space.copy_to_user(address, &bytes).is_err() {
        return ERROR_FAULT;
    }

    0
}

/// Copies aggregate memory statistics to any active ring-3 caller.
///
/// Only counts are exposed. Physical addresses, bitmap contents and region
/// metadata remain kernel-private. An uninitialized heap clears its flag and
/// reports zeros instead of failing the whole call.
fn memory_info_user(address: u64, length: u64) -> u64 {
    if let Err(error) = validate_info_target(address, length, MEMORY_INFO_BYTES) {
        return error;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };
    let Some(frames) = crate::process::frame_stats() else {
        return ERROR_STATE;
    };

    let Some(total_bytes) = frames.total_frames.checked_mul(INFO_PAGE_SIZE_BYTES) else {
        return ERROR_STATE;
    };
    let Some(allocated_bytes) = frames.allocated_frames.checked_mul(INFO_PAGE_SIZE_BYTES) else {
        return ERROR_STATE;
    };
    let Some(available_bytes) = frames.available_frames.checked_mul(INFO_PAGE_SIZE_BYTES) else {
        return ERROR_STATE;
    };

    let heap = crate::heap::stats();
    let mut flags = MEMORY_FLAG_FRAMES;

    if heap.is_some() {
        flags |= MEMORY_FLAG_HEAP;
    }

    let mut bytes = [0u8; MEMORY_INFO_BYTES as usize];
    write_u32(&mut bytes, 0, flags);
    write_u64(&mut bytes, 8, frames.total_frames);
    write_u64(&mut bytes, 16, frames.allocated_frames);
    write_u64(&mut bytes, 24, frames.available_frames);
    write_u64(&mut bytes, 32, frames.region_count);
    write_u64(&mut bytes, 40, INFO_PAGE_SIZE_BYTES);
    write_u64(&mut bytes, 48, total_bytes);
    write_u64(&mut bytes, 56, allocated_bytes);
    write_u64(&mut bytes, 64, available_bytes);

    if let Some(heap) = heap {
        write_u64(&mut bytes, 72, heap.total_bytes);
        write_u64(&mut bytes, 80, heap.used_bytes);
        write_u64(&mut bytes, 88, heap.free_bytes);
    }

    if space.copy_to_user(address, &bytes).is_err() {
        return ERROR_FAULT;
    }

    0
}

/// Copies a bounded snapshot of live process records to any active ring-3
/// caller. Only safe lifecycle fields are exposed.
fn process_info_user(address: u64, length: u64) -> u64 {
    if let Err(error) = validate_info_target(address, length, PROCESS_SNAPSHOT_BYTES) {
        return error;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };
    let snapshot = crate::process::process_snapshot();
    let mut bytes = [0u8; PROCESS_SNAPSHOT_BYTES as usize];

    write_u32(&mut bytes, 0, snapshot.count);
    write_u32(&mut bytes, 4, snapshot.capacity);

    for (index, record) in snapshot.records.iter().enumerate() {
        let offset = 16 + index * PROCESS_INFO_BYTES as usize;
        write_u64(&mut bytes, offset, record.pid);
        write_u64(&mut bytes, offset + 8, record.parent_pid);
        write_u64(&mut bytes, offset + 16, record.exit_code);
        write_u64(&mut bytes, offset + 24, record.fault_vector);
        write_u32(&mut bytes, offset + 32, record.state);
        write_u32(&mut bytes, offset + 36, record.task_id);
    }

    if space.copy_to_user(address, &bytes).is_err() {
        return ERROR_FAULT;
    }

    0
}

/// Copies the measured uptime record to any active ring-3 caller. When the
/// time source is unavailable the record has `available = 0` and zero values.
fn uptime_info_user(address: u64, length: u64) -> u64 {
    if let Err(error) = validate_info_target(address, length, UPTIME_INFO_BYTES) {
        return error;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };
    let mut bytes = [0u8; UPTIME_INFO_BYTES as usize];

    if let Some(sample) = crate::arch::x86_64::interrupts::uptime() {
        write_u32(&mut bytes, 0, 1);
        write_u64(&mut bytes, 8, sample.seconds);
        write_u32(&mut bytes, 16, sample.subsecond_millis);
        write_u64(&mut bytes, 24, sample.tsc_hz);
    }

    if space.copy_to_user(address, &bytes).is_err() {
        return ERROR_FAULT;
    }

    0
}

/// Writes a little-endian u16 into a record buffer.
fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    let raw = value.to_le_bytes();
    bytes[offset] = raw[0];
    bytes[offset + 1] = raw[1];
}

/// Writes a little-endian u32 into a record buffer.
fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    let raw = value.to_le_bytes();
    bytes[offset..offset + 4].copy_from_slice(&raw);
}

/// Writes a little-endian u64 into a record buffer.
fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    let raw = value.to_le_bytes();
    bytes[offset..offset + 8].copy_from_slice(&raw);
}

/// Reads a little-endian u32 from a record buffer.
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Reads a little-endian u64 from a record buffer.
fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

/// Waits for and reaps one child process.
fn wait_child(pid: u64, frame: *mut u64) -> u64 {
    if !crate::user_sched::active() {
        return ERROR_STATE;
    }

    match crate::user_sched::wait_current(pid, frame) {
        Ok(status) if is_valid_exit_status(status) => status,
        Ok(_) => ERROR_STATE,
        Err(crate::user_sched::WaitError::Reap) => ERROR_STATE,
        Err(error) => error.result(),
    }
}
