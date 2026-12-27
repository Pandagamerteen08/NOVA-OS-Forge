//! Trusted ring-3 local accounts and authentication service.
//!
//! Handles granted by the kernel:
//! - `0x0001_0001` storage send/call endpoint
//! - `0x0001_0002` receive endpoint
//! - `0x0001_0003` identity-authority capability (non-transferable)
//!
//! Persists only Argon2id PHC verifiers and account metadata in
//! `/system/accounts.bin`. Plaintext passwords are never logged, persisted or
//! returned. Fresh salts come from `SYS_RANDOM` (real CPU entropy); if that
//! source is unavailable, account creation and password changes fail closed.
//! A corrupt snapshot leaves the service alive but rejects authentication and
//! mutation until an administrator recovers it.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;

use core::alloc::{GlobalAlloc, Layout};
use core::mem::size_of;
use core::panic::PanicInfo;
use core::ptr;

use common::{
    Aligned, MAX_IPC, close_handle, copy_text, exit_process, find_writable_volume, identity_bind,
    identity_revoke, identity_verify, ipc_receive_identity_poll, ipc_reply_bytes, log_number,
    log_text, parse_text, random_bytes, read_struct, storage_read_file, storage_remove,
    storage_write_file_atomic, uptime_seconds,
};
use nova_accounts::authority::{AccountOperation, BoundSession, CallerFacts, authorize};
use nova_accounts::{
    AccountError, AccountId, AccountStore, MAX_ACCOUNT_SNAPSHOT_BYTES, Role, SessionController,
    SignInError, deserialize_account_store, serialize_account_store,
};
use nova_syscall::{
    CallerIdentity, MAX_TRANSFER_HANDLES, PRINCIPAL_KIND_SYSTEM, PRINCIPAL_ROLE_ADMINISTRATOR,
    PRINCIPAL_ROLE_STANDARD, STATUS_BUSY, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_IO, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK,
    STATUS_PERMISSION, STATUS_STALE_IDENTITY, STATUS_STATE, STATUS_TIMEOUT,
};

// ============================================================
// Bounded free-list allocator for Argon2id (only dynamic consumer)
// ============================================================

const HEAP_BYTES: usize = 26 * 1024 * 1024;
const BLOCK_HEADER: usize = 16;
const MIN_BLOCK: usize = 32;

#[repr(align(4096))]
struct ServiceHeap([u8; HEAP_BYTES]);

static mut SERVICE_HEAP: ServiceHeap = ServiceHeap([0; HEAP_BYTES]);
static mut FREE_LIST: *mut FreeBlock = ptr::null_mut();
static mut HEAP_READY: bool = false;

#[repr(C)]
struct FreeBlock {
    size: usize,
    next: *mut FreeBlock,
}

struct ServiceAllocator;

impl ServiceAllocator {
    /// Initializes one free block spanning the static heap.
    ///
    /// # Safety
    /// Single-threaded initialization before any service work.
    unsafe fn ensure_heap() {
        if unsafe { HEAP_READY } {
            return;
        }
        let base = unsafe { core::ptr::addr_of_mut!(SERVICE_HEAP.0).cast::<u8>() };
        let block = base.cast::<FreeBlock>();
        // Safety: heap is aligned and large enough for its header.
        unsafe {
            (*block).size = HEAP_BYTES;
            (*block).next = ptr::null_mut();
            FREE_LIST = block;
            HEAP_READY = true;
        }
    }

    /// Allocates a 16-byte-aligned block of at least `size` bytes.
    ///
    /// # Safety
    /// Called only by the GlobalAlloc implementation with a non-zero size.
    unsafe fn allocate_16(size: usize) -> *mut u8 {
        unsafe {
            Self::ensure_heap();
        }
        let Some(need) = size
            .max(1)
            .checked_add(15)
            .map(|value| value & !15)
            .and_then(|value| value.checked_add(BLOCK_HEADER))
        else {
            return ptr::null_mut();
        };
        // Safety: single-threaded service; free list links only live blocks.
        unsafe {
            let mut previous: *mut FreeBlock = ptr::null_mut();
            let mut current = FREE_LIST;
            let mut chosen: *mut FreeBlock = ptr::null_mut();
            while !current.is_null() {
                if (*current).size >= need {
                    chosen = current;
                    break;
                }
                previous = current;
                current = (*current).next;
            }
            if chosen.is_null() {
                return ptr::null_mut();
            }
            let block_size = (*chosen).size;
            let next = (*chosen).next;
            if block_size >= need + MIN_BLOCK {
                let remainder_addr = (chosen as usize).wrapping_add(need);
                let remainder = remainder_addr as *mut FreeBlock;
                (*remainder).size = block_size - need;
                (*remainder).next = next;
                if previous.is_null() {
                    FREE_LIST = remainder;
                } else {
                    (*previous).next = remainder;
                }
                (*chosen).size = need;
            } else if previous.is_null() {
                FREE_LIST = next;
            } else {
                (*previous).next = next;
            }
            (*chosen).next = ptr::null_mut();
            (chosen.cast::<u8>()).add(BLOCK_HEADER)
        }
    }

    /// Returns one block to the sorted free list and coalesces neighbors.
    ///
    /// # Safety
    /// `payload` must have been returned by `allocate_16` and not freed.
    unsafe fn free_16(payload: *mut u8) {
        if payload.is_null() {
            return;
        }
        // Safety: payload is at least BLOCK_HEADER bytes past the block start.
        unsafe {
            let block = payload.sub(BLOCK_HEADER).cast::<FreeBlock>();
            let block_addr = block as usize;
            let block_size = (*block).size;
            // Zero the payload before returning it to the allocator so secret
            // derivation buffers are not left readable in free blocks.
            let payload_len = block_size.saturating_sub(BLOCK_HEADER);
            ptr::write_bytes(payload, 0, payload_len);

            let mut previous: *mut FreeBlock = ptr::null_mut();
            let mut current = FREE_LIST;
            while !current.is_null() && (current as usize) < block_addr {
                previous = current;
                current = (*current).next;
            }
            (*block).next = current;
            if previous.is_null() {
                FREE_LIST = block;
            } else {
                (*previous).next = block;
            }
            if !current.is_null()
                && (block as usize).saturating_add((*block).size) == current as usize
            {
                (*block).size = (*block).size.saturating_add((*current).size);
                (*block).next = (*current).next;
            }
            if !previous.is_null()
                && (previous as usize).saturating_add((*previous).size) == block as usize
            {
                (*previous).size = (*previous).size.saturating_add((*block).size);
                (*previous).next = (*block).next;
            }
        }
    }
}

unsafe impl GlobalAlloc for ServiceAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let size = layout.size().max(1);
        let align = layout.align();
        if align <= 16 {
            return unsafe { Self::allocate_16(size) };
        }
        let Some(total) = size
            .checked_add(align)
            .and_then(|value| value.checked_add(BLOCK_HEADER))
        else {
            return ptr::null_mut();
        };
        let raw = unsafe { Self::allocate_16(total) };
        if raw.is_null() {
            return ptr::null_mut();
        }
        let raw_addr = raw as usize;
        let aligned = (raw_addr + BLOCK_HEADER + align - 1) & !(align - 1);
        // Safety: over-allocation reserves at least BLOCK_HEADER bytes before
        // the aligned return pointer to store the original block pointer.
        unsafe {
            (aligned.wrapping_sub(BLOCK_HEADER) as *mut *mut u8).write_unaligned(raw);
        }
        aligned as *mut u8
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ptr.is_null() {
            return;
        }
        if layout.align() > 16 {
            // Safety: matches the over-aligned allocation path in `alloc`.
            let raw = unsafe { ptr.sub(BLOCK_HEADER).cast::<*mut u8>().read_unaligned() };
            unsafe { Self::free_16(raw) };
        } else {
            unsafe { Self::free_16(ptr) };
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { self.alloc(layout) };
        if !pointer.is_null() {
            unsafe { ptr::write_bytes(pointer, 0, layout.size()) };
        }
        pointer
    }
}

#[global_allocator]
static ALLOCATOR: ServiceAllocator = ServiceAllocator;

// ============================================================
// Accounts service protocol
// ============================================================

const STORAGE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;
const IDENTITY_AUTHORITY_HANDLE: u64 = 0x0001_0003;

const MAGIC: u32 = 0x4143_4354; // "ACCT" little-endian text bytes
const VERSION: u32 = 1;

const OP_STATUS: u32 = 1;
const OP_CREATE_OWNER: u32 = 2;
const OP_SIGN_IN: u32 = 3;
const OP_LIST: u32 = 4;
const OP_CHANGE_PASSWORD: u32 = 5;
const OP_LOCK: u32 = 6;
const OP_UNLOCK: u32 = 7;
const OP_SIGN_OUT: u32 = 8;

const ACCOUNTS_PATH: &str = "/system/accounts.bin";

#[repr(C)]
#[derive(Clone, Copy)]
struct AccountRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    field_a: [u8; 32],
    field_a_len: u32,
    field_b: [u8; 256],
    field_b_len: u32,
    field_c: [u8; 64],
    field_c_len: u32,
    account_id: u32,
    role: u32,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AccountReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    role: u32,
    account_id: u32,
    text: [u8; 448],
    text_len: u32,
    reserved: u32,
}

static mut STORE: Option<AccountStore> = None;
static mut SESSION: SessionController = SessionController::new();
static mut STORAGE_ENDPOINT: u64 = STORAGE_HANDLE;
static mut STORE_VOLUME: u32 = 0;
static mut STORAGE_AVAILABLE: bool = false;
static mut STORE_VALID: bool = false;
static mut RNG_AVAILABLE: bool = false;
static mut SIGN_IN_COUNTER: u32 = 0;

/// Caller process currently bound to the single active account session.
#[derive(Clone, Copy)]
struct BoundCaller {
    pid: u64,
    instance: u64,
    role: u32,
    account_id: u32,
    uid: u32,
    gid: u32,
    session_id: u32,
    generation: u64,
}

static mut BOUND_CALLER: Option<BoundCaller> = None;
static mut LOAD_BUFFER: Aligned<MAX_ACCOUNT_SNAPSHOT_BYTES> =
    Aligned([0; MAX_ACCOUNT_SNAPSHOT_BYTES]);
static mut SAVE_BUFFER: Aligned<MAX_ACCOUNT_SNAPSHOT_BYTES> =
    Aligned([0; MAX_ACCOUNT_SNAPSHOT_BYTES]);
static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);

fn store_ref() -> &'static mut AccountStore {
    // Safety: initialized before the service loop; single-threaded access.
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(STORE);
        match slot {
            Some(store) => store,
            None => exit_process(90),
        }
    }
}

fn session_ref() -> &'static mut SessionController {
    // Safety: single-threaded service; the static is initialized with const new.
    unsafe { &mut *core::ptr::addr_of_mut!(SESSION) }
}

fn bound_caller() -> Option<BoundCaller> {
    // Safety: single-threaded service; the static holds a Copy record.
    unsafe { *core::ptr::addr_of!(BOUND_CALLER) }
}

fn set_bound_caller(binding: Option<BoundCaller>) {
    // Safety: single-threaded service; no aliases exist across the loop.
    unsafe {
        *core::ptr::addr_of_mut!(BOUND_CALLER) = binding;
    }
}

fn caller_facts(caller: &CallerIdentity) -> CallerFacts {
    CallerFacts::new(
        caller.validate().is_ok(),
        caller.sender_pid,
        caller.sender_instance,
        caller.principal_kind as u8,
        caller.role,
        caller.account_id,
        caller.uid,
        caller.gid,
        caller.session_id,
        caller.session_generation,
    )
}

fn bound_session(binding: BoundCaller) -> BoundSession {
    BoundSession {
        pid: binding.pid,
        instance: binding.instance,
        role: binding.role,
        account_id: binding.account_id,
        uid: binding.uid,
        gid: binding.gid,
        session_id: binding.session_id,
        session_generation: binding.generation,
    }
}

fn cleanup_stale_binding() {
    let Some(binding) = bound_caller() else {
        return;
    };
    if identity_verify(binding.pid, binding.instance).ok() != Some(false) {
        return;
    }
    session_ref().clear();
    set_bound_caller(None);
    log_text("[ACCOUNTS] stale bound session cleared\n");
}

fn next_session_id() -> u32 {
    // Safety: single-threaded service.
    unsafe {
        SIGN_IN_COUNTER = SIGN_IN_COUNTER.wrapping_add(1);
        if SIGN_IN_COUNTER == 0 {
            SIGN_IN_COUNTER = 1;
        }
        SIGN_IN_COUNTER
    }
}

fn principal_role(role: Role) -> u32 {
    match role {
        Role::Owner | Role::Admin => PRINCIPAL_ROLE_ADMINISTRATOR,
        Role::Standard | Role::Guest => PRINCIPAL_ROLE_STANDARD,
    }
}

fn init_store(store: AccountStore, valid: bool) {
    // Safety: single-threaded startup; no aliases exist yet.
    unsafe {
        core::ptr::write(core::ptr::addr_of_mut!(STORE), Some(store));
        STORE_VALID = valid;
    }
}

fn load_accounts() {
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let Some(volume) = find_writable_volume(endpoint) else {
        log_text("[ACCOUNTS] storage unavailable; authentication fails closed\n");
        unsafe {
            STORAGE_AVAILABLE = false;
        }
        init_store(AccountStore::new(), false);
        return;
    };
    unsafe {
        STORE_VOLUME = volume;
        STORAGE_AVAILABLE = true;
    }
    log_number("[ACCOUNTS] using storage volume ", u64::from(volume), "\n");
    let load_result = {
        let slice = unsafe {
            core::slice::from_raw_parts_mut(
                core::ptr::addr_of_mut!(LOAD_BUFFER.0).cast::<u8>(),
                MAX_ACCOUNT_SNAPSHOT_BYTES,
            )
        };
        storage_read_file(endpoint, volume, ACCOUNTS_PATH, slice)
    };
    match load_result {
        Ok(0) => {
            init_store(AccountStore::new(), true);
            log_text("[ACCOUNTS] no accounts snapshot; empty store ready\n");
        }
        Ok(length) if length <= MAX_ACCOUNT_SNAPSHOT_BYTES => {
            let bytes = unsafe {
                core::slice::from_raw_parts(core::ptr::addr_of!(LOAD_BUFFER.0).cast::<u8>(), length)
            };
            match deserialize_account_store(bytes) {
                Ok(store) => {
                    let count = store.account_count();
                    init_store(store, true);
                    log_number("[ACCOUNTS] loaded accounts count ", count as u64, "\n");
                }
                Err(_) => {
                    log_text("[ACCOUNTS] corrupt snapshot; failing closed\n");
                    init_store(AccountStore::new(), false);
                }
            }
        }
        Ok(_) => {
            log_text("[ACCOUNTS] snapshot too large; failing closed\n");
            init_store(AccountStore::new(), false);
        }
        Err(status) if status == STATUS_NOT_FOUND => {
            init_store(AccountStore::new(), true);
            log_text("[ACCOUNTS] no accounts snapshot; empty store ready\n");
        }
        Err(status) => {
            log_number(
                "[ACCOUNTS] snapshot read failed status ",
                status as u64,
                "; failing closed\n",
            );
            init_store(AccountStore::new(), false);
        }
    }
}

fn persist_store() -> bool {
    if !unsafe { STORAGE_AVAILABLE } || !unsafe { STORE_VALID } {
        return false;
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let store = store_ref();
    let buffer = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(SAVE_BUFFER.0).cast::<u8>(),
            MAX_ACCOUNT_SNAPSHOT_BYTES,
        )
    };
    let Ok(length) = serialize_account_store(store, buffer) else {
        log_text("[ACCOUNTS] snapshot encode failed\n");
        return false;
    };
    match storage_write_file_atomic(endpoint, volume, ACCOUNTS_PATH, &buffer[..length]) {
        Ok(()) => {
            log_number("[ACCOUNTS] persisted bytes ", length as u64, "\n");
            true
        }
        Err(status) => {
            log_number("[ACCOUNTS] persist failed status ", status as u64, "\n");
            false
        }
    }
}

fn now_seconds() -> u64 {
    uptime_seconds().unwrap_or(0)
}

fn role_code(role: Role) -> u32 {
    match role {
        Role::Owner => 1,
        Role::Admin => 2,
        Role::Standard => 3,
        Role::Guest => 4,
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Admin => "admin",
        Role::Standard => "standard",
        Role::Guest => "guest",
    }
}

fn account_error_status(error: AccountError) -> i32 {
    match error {
        AccountError::PermissionDenied
        | AccountError::LastOwner
        | AccountError::SelfModificationNotAllowed
        | AccountError::InvalidRecoveryKey
        | AccountError::PasswordPolicy(_) => STATUS_PERMISSION,
        AccountError::AccountNotFound => STATUS_NOT_FOUND,
        AccountError::StoreFull | AccountError::ElevationExpired => STATUS_BUSY,
        AccountError::MalformedHash | AccountError::HashFailure | AccountError::InvalidParams => {
            STATUS_IO
        }
        _ => STATUS_INVALID_ARGUMENT,
    }
}

fn account_error_text(error: AccountError) -> &'static str {
    match error {
        AccountError::InvalidUsername => "invalid username",
        AccountError::DuplicateUsername => "username already exists",
        AccountError::AccountNotFound => "account not found",
        AccountError::StoreFull => "account store full",
        AccountError::PermissionDenied => "permission denied",
        AccountError::LastOwner => "cannot modify last owner",
        AccountError::PasswordPolicy(policy) => policy.description(),
        AccountError::InvalidSalt | AccountError::InvalidParams => "credential parameters rejected",
        AccountError::HashFailure | AccountError::MalformedHash => "credential processing failed",
        _ => "request rejected",
    }
}

fn send_reply(
    reply_handle: u64,
    request: &AccountRequest,
    status: i32,
    value: u32,
    role: u32,
    account_id: u32,
    text: &str,
) -> bool {
    let mut reply = AccountReply {
        magic: MAGIC,
        version: VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        value,
        role,
        account_id,
        text: [0; 448],
        text_len: 0,
        reserved: 0,
    };
    reply.text_len = copy_text(text, &mut reply.text);
    ipc_reply_bytes(
        reply_handle,
        &reply as *const AccountReply as *const u8,
        size_of::<AccountReply>() as u32,
    )
}

fn require_database(reply_handle: u64, request: &AccountRequest) -> bool {
    let storage = unsafe { STORAGE_AVAILABLE };
    let valid = unsafe { STORE_VALID };
    if valid {
        return true;
    }
    let (status, text) = if !storage {
        (STATUS_NO_DEVICE, "account storage unavailable")
    } else {
        (STATUS_IO, "account store failed integrity check")
    };
    send_reply(reply_handle, request, status, 0, 0, 0, text);
    false
}

fn fresh_salt(out: &mut [u8; 16]) -> Result<(), i32> {
    if !unsafe { RNG_AVAILABLE } {
        return Err(STATUS_NOT_SUPPORTED);
    }
    random_bytes(out)
}

fn handle_create_owner(
    reply_handle: u64,
    request: &AccountRequest,
    caller: &CallerIdentity,
) -> bool {
    if !authorize(
        AccountOperation::CreateOwner,
        caller_facts(caller),
        None,
        false,
    ) {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "system caller required",
        );
    }
    if !require_database(reply_handle, request) {
        return false;
    }
    if !unsafe { RNG_AVAILABLE } {
        return send_reply(
            reply_handle,
            request,
            STATUS_NOT_SUPPORTED,
            0,
            0,
            0,
            "random source unavailable",
        );
    }
    let Some(username) = parse_text(&request.field_a, request.field_a_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_INVALID_ARGUMENT,
            0,
            0,
            0,
            "invalid username",
        );
    };
    let Some(password) = parse_text(&request.field_b, request.field_b_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_INVALID_ARGUMENT,
            0,
            0,
            0,
            "invalid password",
        );
    };
    let mut salt = [0u8; 16];
    if fresh_salt(&mut salt).is_err() {
        return send_reply(
            reply_handle,
            request,
            STATUS_NOT_SUPPORTED,
            0,
            0,
            0,
            "random source unavailable",
        );
    }
    let now = now_seconds();
    let store = store_ref();
    match store.bootstrap_owner(username, password, &salt, now) {
        Ok(id) => {
            let persisted = persist_store();
            log_number("[ACCOUNTS] owner created id ", id.raw() as u64, "\n");
            send_reply(
                reply_handle,
                request,
                if persisted { STATUS_OK } else { STATUS_IO },
                0,
                role_code(Role::Owner),
                id.raw(),
                if persisted {
                    "owner created"
                } else {
                    "owner created in memory; persistence failed"
                },
            )
        }
        Err(error) => {
            log_text("[ACCOUNTS] owner creation rejected\n");
            send_reply(
                reply_handle,
                request,
                account_error_status(error),
                0,
                0,
                0,
                account_error_text(error),
            )
        }
    }
}

fn handle_sign_in(reply_handle: u64, request: &AccountRequest, caller: &CallerIdentity) -> bool {
    let existing_binding = bound_caller().map(bound_session);
    if caller.principal_kind == PRINCIPAL_KIND_SYSTEM
        || !authorize(
            AccountOperation::SignIn,
            caller_facts(caller),
            existing_binding,
            false,
        )
    {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "caller cannot bind a user session",
        );
    }
    if let Some(existing) = bound_caller()
        && (caller.sender_pid != existing.pid || caller.sender_instance != existing.instance)
    {
        return send_reply(
            reply_handle,
            request,
            STATUS_BUSY,
            0,
            0,
            0,
            "another session is active",
        );
    }
    if !require_database(reply_handle, request) {
        return false;
    }
    let Some(username) = parse_text(&request.field_a, request.field_a_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "invalid credentials",
        );
    };
    let Some(password) = parse_text(&request.field_b, request.field_b_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "invalid credentials",
        );
    };
    let now = now_seconds();
    let store = store_ref();
    let session = session_ref();
    let previous_session = session.current();
    match session.sign_in(store, username, password, now) {
        Ok(identity) => {
            let role = principal_role(identity.role);
            let session_id = next_session_id();
            let account = identity.account.raw();
            let generation = match identity_bind(
                IDENTITY_AUTHORITY_HANDLE,
                caller.sender_pid,
                caller.sender_instance,
                role,
                account,
                account,
                account,
                session_id,
            ) {
                Ok(generation) => {
                    log_number("[ACCOUNTS] principal bound uid ", u64::from(account), "\n");
                    log_number("[ACCOUNTS] principal session ", generation, "\n");
                    generation
                }
                Err(status) => {
                    session.restore(previous_session);
                    log_number(
                        "[ACCOUNTS] principal bind rejected status ",
                        u64::from(status as u32),
                        "\n",
                    );
                    return send_reply(
                        reply_handle,
                        request,
                        STATUS_PERMISSION,
                        0,
                        0,
                        0,
                        "principal bind rejected",
                    );
                }
            };
            set_bound_caller(Some(BoundCaller {
                pid: caller.sender_pid,
                instance: caller.sender_instance,
                role,
                account_id: account,
                uid: account,
                gid: account,
                session_id,
                generation,
            }));
            let persisted = persist_store();
            if !persisted {
                log_text("[ACCOUNTS] warning: sign-in state not persisted\n");
            }
            log_number(
                "[ACCOUNTS] sign-in succeeded account ",
                identity.account.raw() as u64,
                "\n",
            );
            send_reply(
                reply_handle,
                request,
                STATUS_OK,
                0,
                role_code(identity.role),
                identity.account.raw(),
                if persisted {
                    "signed in"
                } else {
                    "signed in; persistence failed"
                },
            )
        }
        Err(SignInError::LockedOut {
            retry_after_seconds,
        }) => {
            log_text("[ACCOUNTS] sign-in rejected: locked out\n");
            send_reply(
                reply_handle,
                request,
                STATUS_BUSY,
                retry_after_seconds.min(u64::from(u32::MAX)) as u32,
                0,
                0,
                "account temporarily locked",
            )
        }
        Err(SignInError::InvalidCredentials { delay_ms }) => {
            log_text("[ACCOUNTS] sign-in rejected\n");
            send_reply(
                reply_handle,
                request,
                STATUS_PERMISSION,
                delay_ms.min(u64::from(u32::MAX)) as u32,
                0,
                0,
                "invalid credentials",
            )
        }
        Err(_) => {
            log_text("[ACCOUNTS] sign-in rejected\n");
            send_reply(
                reply_handle,
                request,
                STATUS_PERMISSION,
                0,
                0,
                0,
                "invalid credentials",
            )
        }
    }
}

fn handle_change_password(
    reply_handle: u64,
    request: &AccountRequest,
    caller: &CallerIdentity,
) -> bool {
    if !require_database(reply_handle, request) {
        return false;
    }
    let Some(binding) = bound_caller() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    if !authorize(
        AccountOperation::ChangePassword,
        caller_facts(caller),
        Some(bound_session(binding)),
        false,
    ) {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    }
    if !unsafe { RNG_AVAILABLE } {
        return send_reply(
            reply_handle,
            request,
            STATUS_NOT_SUPPORTED,
            0,
            0,
            0,
            "random source unavailable",
        );
    }
    let Some(new_password) = parse_text(&request.field_b, request.field_b_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_INVALID_ARGUMENT,
            0,
            0,
            0,
            "invalid password",
        );
    };
    let store = store_ref();
    let session = session_ref();
    let Some(identity) = session.current() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    if identity.account.raw() != binding.account_id || identity.is_locked() {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    }
    let target = if request.account_id == 0 {
        identity.account
    } else {
        match AccountId::new(request.account_id) {
            Some(id) => id,
            None => {
                return send_reply(
                    reply_handle,
                    request,
                    STATUS_INVALID_ARGUMENT,
                    0,
                    0,
                    0,
                    "invalid account",
                );
            }
        }
    };
    let mut salt = [0u8; 16];
    if fresh_salt(&mut salt).is_err() {
        return send_reply(
            reply_handle,
            request,
            STATUS_NOT_SUPPORTED,
            0,
            0,
            0,
            "random source unavailable",
        );
    }
    let now = now_seconds();
    match store.change_password(identity.account, target, new_password, &salt, now) {
        Ok(()) => {
            let persisted = persist_store();
            log_text("[ACCOUNTS] password changed\n");
            send_reply(
                reply_handle,
                request,
                if persisted { STATUS_OK } else { STATUS_IO },
                target.raw(),
                0,
                target.raw(),
                if persisted {
                    "password changed"
                } else {
                    "password changed in memory; persistence failed"
                },
            )
        }
        Err(error) => {
            log_text("[ACCOUNTS] password change rejected\n");
            send_reply(
                reply_handle,
                request,
                account_error_status(error),
                0,
                0,
                0,
                account_error_text(error),
            )
        }
    }
}

fn build_account_list(store: &AccountStore, out: &mut [u8; 448]) -> (usize, usize) {
    let count = store.account_count();
    let mut length = 0usize;
    let mut index = 0usize;
    while index < count && index < 16 {
        let Some(info) = store.account_at(index) else {
            break;
        };
        let mut line = [0u8; 96];
        let len = format_account_into(&info, &mut line);
        if length + len > out.len() {
            break;
        }
        out[length..length + len].copy_from_slice(&line[..len]);
        length += len;
        index += 1;
    }
    (length, count)
}

fn handle_list(reply_handle: u64, request: &AccountRequest, caller: &CallerIdentity) -> bool {
    let binding = bound_caller().map(bound_session);
    if !authorize(AccountOperation::List, caller_facts(caller), binding, false) {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    }
    if !unsafe { STORE_VALID } {
        return send_reply(reply_handle, request, STATUS_OK, 0, 0, 0, "");
    }
    let store = store_ref();
    let mut buffer = [0u8; 448];
    let (length, count) = build_account_list(store, &mut buffer);
    let text = core::str::from_utf8(&buffer[..length]).unwrap_or("");
    send_reply(reply_handle, request, STATUS_OK, count as u32, 0, 0, text)
}

fn format_account_into(info: &nova_accounts::AccountInfo, out: &mut [u8; 96]) -> usize {
    let username = info.username.as_str().as_bytes();
    let role = role_name(info.role).as_bytes();
    let enabled: &[u8] = if info.enabled {
        b"enabled"
    } else {
        b"disabled"
    };
    let locked: &[u8] = if info.locked_until != 0 {
        b"locked"
    } else {
        b"unlocked"
    };
    let mut length = 0usize;
    let mut append = |bytes: &[u8]| {
        if length + bytes.len() <= out.len() {
            out[length..length + bytes.len()].copy_from_slice(bytes);
            length += bytes.len();
        }
    };
    append(username);
    append(b":");
    append(role);
    append(b":");
    append(enabled);
    append(b":");
    append(locked);
    append(b"\n");
    length
}

fn handle_lock(reply_handle: u64, request: &AccountRequest, caller: &CallerIdentity) -> bool {
    let Some(binding) = bound_caller() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    if !authorize(
        AccountOperation::Lock,
        caller_facts(caller),
        Some(bound_session(binding)),
        false,
    ) {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    }
    let session = session_ref();
    let Some(current) = session.current() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    if current.is_locked() {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "session already locked",
        );
    }
    if let Err(status) = identity_revoke(
        IDENTITY_AUTHORITY_HANDLE,
        caller.sender_pid,
        caller.sender_instance,
    ) {
        log_number(
            "[ACCOUNTS] lock revoke rejected status ",
            u64::from(status as u32),
            "\n",
        );
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "principal revoke rejected",
        );
    }
    let locked = session.lock();
    if !locked {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    }
    log_number(
        "[ACCOUNTS] principal revoked on lock generation ",
        binding.generation,
        "\n",
    );
    send_reply(reply_handle, request, STATUS_OK, 1, 0, 0, "locked")
}

fn handle_unlock(reply_handle: u64, request: &AccountRequest, caller: &CallerIdentity) -> bool {
    if !require_database(reply_handle, request) {
        return false;
    }
    let Some(binding) = bound_caller() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    let session = session_ref();
    let session_locked = session
        .current()
        .is_some_and(|identity| identity.is_locked());
    if !authorize(
        AccountOperation::Unlock,
        caller_facts(caller),
        Some(bound_session(binding)),
        session_locked,
    ) {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            if session_locked {
                "not signed in"
            } else {
                "session not locked"
            },
        );
    }
    let Some(current) = session.current() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    if !current.is_locked() {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "session not locked",
        );
    }
    let Some(username) = parse_text(&request.field_a, request.field_a_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "invalid credentials",
        );
    };
    let Some(password) = parse_text(&request.field_b, request.field_b_len) else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "invalid credentials",
        );
    };
    let now = now_seconds();
    let store = store_ref();
    let session = session_ref();
    let previous_session = session.current();
    match session.unlock_with_password(store, username, password, now) {
        Ok(identity) => {
            let role = principal_role(identity.role);
            let account = identity.account.raw();
            let session_id = next_session_id();
            let generation = match identity_bind(
                IDENTITY_AUTHORITY_HANDLE,
                caller.sender_pid,
                caller.sender_instance,
                role,
                account,
                account,
                account,
                session_id,
            ) {
                Ok(generation) => generation,
                Err(status) => {
                    session.restore(previous_session);
                    log_number(
                        "[ACCOUNTS] unlock bind rejected status ",
                        u64::from(status as u32),
                        "\n",
                    );
                    return send_reply(
                        reply_handle,
                        request,
                        STATUS_PERMISSION,
                        0,
                        0,
                        0,
                        "principal bind rejected",
                    );
                }
            };
            set_bound_caller(Some(BoundCaller {
                pid: caller.sender_pid,
                instance: caller.sender_instance,
                role,
                account_id: account,
                uid: account,
                gid: account,
                session_id,
                generation,
            }));
            let _ = persist_store();
            log_number(
                "[ACCOUNTS] principal rebound on unlock generation ",
                generation,
                "\n",
            );
            send_reply(
                reply_handle,
                request,
                STATUS_OK,
                0,
                role_code(identity.role),
                account,
                "unlocked",
            )
        }
        Err(SignInError::LockedOut {
            retry_after_seconds,
        }) => send_reply(
            reply_handle,
            request,
            STATUS_BUSY,
            retry_after_seconds.min(u64::from(u32::MAX)) as u32,
            0,
            0,
            "account temporarily locked",
        ),
        Err(SignInError::InvalidCredentials { delay_ms }) => send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            delay_ms.min(u64::from(u32::MAX)) as u32,
            0,
            0,
            "invalid credentials",
        ),
        Err(_) => send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "invalid credentials",
        ),
    }
}

fn wipe_guest_home(username: &str) {
    if !unsafe { STORAGE_AVAILABLE } {
        return;
    }
    let mut path = [0u8; 128];
    let prefix = b"/users/";
    let name = username.as_bytes();
    if prefix.len() + name.len() > path.len() {
        return;
    }
    path[..prefix.len()].copy_from_slice(prefix);
    path[prefix.len()..prefix.len() + name.len()].copy_from_slice(name);
    let Ok(path_str) = core::str::from_utf8(&path[..prefix.len() + name.len()]) else {
        return;
    };
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    match storage_remove(endpoint, volume, path_str, true) {
        Ok(()) => log_text("[ACCOUNTS] guest home wiped\n"),
        Err(STATUS_NOT_FOUND) => log_text("[ACCOUNTS] guest home absent; nothing to wipe\n"),
        Err(status) => log_number("[ACCOUNTS] guest wipe failed status ", status as u64, "\n"),
    }
}

fn handle_sign_out(reply_handle: u64, request: &AccountRequest, caller: &CallerIdentity) -> bool {
    let Some(binding) = bound_caller() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    let session = session_ref();
    let Some(current) = session.current() else {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    };
    let locked = current.is_locked();
    if !authorize(
        AccountOperation::SignOut,
        caller_facts(caller),
        Some(bound_session(binding)),
        locked,
    ) {
        return send_reply(
            reply_handle,
            request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "not signed in",
        );
    }
    match identity_revoke(
        IDENTITY_AUTHORITY_HANDLE,
        caller.sender_pid,
        caller.sender_instance,
    ) {
        Ok(()) => {}
        Err(STATUS_STALE_IDENTITY) if locked => {}
        Err(status) => {
            log_number(
                "[ACCOUNTS] sign-out revoke rejected status ",
                u64::from(status as u32),
                "\n",
            );
            return send_reply(
                reply_handle,
                request,
                STATUS_PERMISSION,
                0,
                0,
                0,
                "principal revoke rejected",
            );
        }
    }
    set_bound_caller(None);
    let now = now_seconds();
    let store = store_ref();
    match session.sign_out(store, now) {
        Ok(plan) => {
            let _ = persist_store();
            if let Some(plan) = plan {
                if plan.wipe_home {
                    wipe_guest_home(plan.username.as_str());
                }
                if plan.wipe_temp {
                    let endpoint = unsafe { STORAGE_ENDPOINT };
                    let volume = unsafe { STORE_VOLUME };
                    let _ = storage_remove(endpoint, volume, "/temp/guest", true);
                }
                log_text("[ACCOUNTS] guest signed out; wipe plan applied\n");
            } else {
                log_text("[ACCOUNTS] signed out\n");
            }
            log_number(
                "[ACCOUNTS] principal revoked on sign-out generation ",
                binding.generation,
                "\n",
            );
            send_reply(reply_handle, request, STATUS_OK, 0, 0, 0, "signed out")
        }
        Err(error) => send_reply(
            reply_handle,
            request,
            account_error_status(error),
            0,
            0,
            0,
            account_error_text(error),
        ),
    }
}

fn handle_status(reply_handle: u64, request: &AccountRequest) -> bool {
    let storage = unsafe { STORAGE_AVAILABLE };
    let valid = unsafe { STORE_VALID };
    let rng = unsafe { RNG_AVAILABLE };
    let (owner_exists, count, signed_in, locked) = if valid {
        let store = store_ref();
        let session = session_ref();
        let owner = store.account_by_username("owner").is_some()
            || (0..store.account_count()).any(|index| {
                store
                    .account_at(index)
                    .is_some_and(|info| info.role == Role::Owner)
            });
        (
            owner,
            store.account_count(),
            session.is_signed_in(),
            session
                .current()
                .is_some_and(|identity| identity.is_locked()),
        )
    } else {
        (false, 0, false, false)
    };
    let mut flags = 0u32;
    if owner_exists {
        flags |= 1 << 0;
    }
    if storage {
        flags |= 1 << 1;
    }
    if valid {
        flags |= 1 << 2;
    }
    if rng {
        flags |= 1 << 3;
    }
    if signed_in {
        flags |= 1 << 4;
    }
    if locked {
        flags |= 1 << 5;
    }
    let text = if valid && rng && storage {
        "accounts ready"
    } else if !storage {
        "storage unavailable"
    } else if !valid {
        "store failed integrity check"
    } else {
        "random source unavailable"
    };
    send_reply(
        reply_handle,
        request,
        STATUS_OK,
        flags,
        0,
        count as u32,
        text,
    )
}

fn handle_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
    caller: &CallerIdentity,
) {
    for handle in installed_handles.iter().take(handle_count as usize) {
        close_handle(*handle);
    }
    if payload_len != size_of::<AccountRequest>() {
        let bad = AccountRequest {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
            field_a: [0; 32],
            field_a_len: 0,
            field_b: [0; 256],
            field_b_len: 0,
            field_c: [0; 64],
            field_c_len: 0,
            account_id: 0,
            role: 0,
            flags: 0,
            reserved: 0,
        };
        let _ = send_reply(
            reply_handle,
            &bad,
            STATUS_INVALID_ARGUMENT,
            0,
            0,
            0,
            "malformed request",
        );
        return;
    }
    let buffer = unsafe { &*core::ptr::addr_of!(REQUEST_BUFFER.0) };
    let Some(request) = read_struct::<AccountRequest>(&buffer[..payload_len]) else {
        return;
    };
    if request.magic != MAGIC || request.version != VERSION {
        let _ = send_reply(
            reply_handle,
            &request,
            STATUS_INVALID_ARGUMENT,
            0,
            0,
            0,
            "malformed request",
        );
        return;
    }
    if caller.validate().is_err() {
        let _ = send_reply(
            reply_handle,
            &request,
            STATUS_PERMISSION,
            0,
            0,
            0,
            "invalid caller identity",
        );
        return;
    }
    cleanup_stale_binding();
    let _ = request.field_c;
    match request.opcode {
        OP_STATUS => {
            let _ = handle_status(reply_handle, &request);
        }
        OP_CREATE_OWNER => {
            let _ = handle_create_owner(reply_handle, &request, caller);
        }
        OP_SIGN_IN => {
            let _ = handle_sign_in(reply_handle, &request, caller);
        }
        OP_LIST => {
            let _ = handle_list(reply_handle, &request, caller);
        }
        OP_CHANGE_PASSWORD => {
            let _ = handle_change_password(reply_handle, &request, caller);
        }
        OP_LOCK => {
            let _ = handle_lock(reply_handle, &request, caller);
        }
        OP_UNLOCK => {
            let _ = handle_unlock(reply_handle, &request, caller);
        }
        OP_SIGN_OUT => {
            let _ = handle_sign_out(reply_handle, &request, caller);
        }
        _ => {
            let _ = send_reply(
                reply_handle,
                &request,
                STATUS_NOT_SUPPORTED,
                0,
                0,
                0,
                "unsupported operation",
            );
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[ACCOUNTS] FAILED: panic\n");
    exit_process(1)
}

fn event_loop() -> ! {
    loop {
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() };
        match ipc_receive_identity_poll(ENDPOINT_HANDLE, buffer_ptr, MAX_IPC as u32, 1) {
            Ok(response) => {
                if response.response.reply_handle == 0 {
                    continue;
                }
                let payload_len = response.response.payload_len as usize;
                if payload_len > MAX_IPC {
                    continue;
                }
                handle_request(
                    response.response.reply_handle,
                    payload_len,
                    response.response.handle_count,
                    response.response.installed_handles,
                    &response.identity,
                );
            }
            Err(STATUS_TIMEOUT) | Err(STATUS_CANCELED) | Err(STATUS_FAULT) | Err(STATUS_STATE) => {
                continue;
            }
            Err(_) => {
                common::yield_now();
            }
        }
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[ACCOUNTS] starting\n");
    let mut probe = [0u8; 16];
    let rng_ok = random_bytes(&mut probe).is_ok();
    unsafe {
        RNG_AVAILABLE = rng_ok;
    }
    if rng_ok {
        log_text("[ACCOUNTS] random source ready\n");
    } else {
        log_text("[ACCOUNTS] random source unavailable; account creation fails closed\n");
    }
    load_accounts();
    log_text("[ACCOUNTS] ready\n");
    event_loop()
}
