//! Synchronous copy-through IPC, one-shot replies, and object lifetime.
//!
//! Option A is a rendezvous model. Each endpoint holds at most one pending
//! sender and one pending receiver. A message is copied directly from the
//! sender address space into the receiver address space after both full user
//! ranges have been validated; there is no persistent kernel payload buffer.
//! One-shot reply objects connect one call to one reply handle in the receiver
//! table. Closing, cancellation, timeout, peer death and process teardown all
//! consume the matching pending state exactly once.

use core::mem::size_of;

use nova_security::principal::delivery_identity;
use nova_security::{Capability, Handle, ObjectType, Rights, delivery_transfer as transfer_policy};
use nova_syscall::{
    CallerIdentity, ERROR_FAULT, HandleCloseRequest, HandleCloseResponse, HandleInfoRequest,
    HandleInfoResponse, HandleTransfer, IpcCallRequest, IpcCallResponse, IpcCancelRequest,
    IpcCancelResponse, IpcReceiveIdentityResponse, IpcReceiveRequest, IpcReceiveResponse,
    IpcReplyRequest, IpcReplyResponse, IpcSendRequest, IpcSendResponse, MAX_IPC_PAYLOAD_BYTES,
    MAX_TRANSFER_HANDLES, STATUS_BUSY, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_HANDLE, STATUS_OK, STATUS_PEER_DEAD, STATUS_STALE_HANDLE, STATUS_STATE,
    STATUS_TABLE_FULL, STATUS_TIMEOUT,
};

use nova_sched::WaitDescriptor;

use crate::capability;

/// Maximum live endpoint objects in the kernel.
pub const MAX_ENDPOINTS: usize = 32;

/// Maximum live one-shot reply objects in the kernel.
pub const MAX_REPLIES: usize = 32;

/// One queued handle transfer, revalidated at delivery time.
#[derive(Clone, Copy)]
struct TransferCap {
    /// Sender handle at send time; it must still be held at delivery.
    source: Handle,
    /// Object and rights subset validated at send time.
    capability: Capability,
}

/// Runtime validated sender message.
#[derive(Clone, Copy)]
struct SenderMsg {
    pid: u64,
    /// Send-time identity, kept only to bind the queued message to one
    /// process instance. The delivered identity is re-read at delivery.
    identity: CallerIdentity,
    payload_ptr: u64,
    payload_len: u32,
    transfers: [Option<TransferCap>; MAX_TRANSFER_HANDLES],
    handle_count: u32,
    is_call: bool,
    deadline: u64,
    resp_ptr: u64,
    reply_ptr: u64,
    reply_capacity: u32,
}

/// Runtime validated blocked receiver.
#[derive(Clone, Copy)]
struct ReceiverMsg {
    pid: u64,
    payload_ptr: u64,
    payload_len: u32,
    resp_ptr: u64,
    deadline: u64,
    /// True when the receiver called `SYS_IPC_RECEIVE_IDENTITY` (48).
    wants_identity: bool,
}

/// One endpoint's bounded rendezvous state.
#[derive(Clone, Copy)]
struct Endpoint {
    live: bool,
    sender: Option<SenderMsg>,
    receiver: Option<ReceiverMsg>,
}

impl Endpoint {
    const EMPTY: Self = Self {
        live: false,
        sender: None,
        receiver: None,
    };
}

/// One one-shot reply object tied to one pending call.
#[derive(Clone, Copy)]
struct Reply {
    live: bool,
    peer_dead: bool,
    caller_pid: u64,
    recipient_pid: u64,
    reply_ptr: u64,
    reply_capacity: u32,
    caller_resp_ptr: u64,
}

impl Reply {
    const EMPTY: Self = Self {
        live: false,
        peer_dead: false,
        caller_pid: 0,
        recipient_pid: 0,
        reply_ptr: 0,
        reply_capacity: 0,
        caller_resp_ptr: 0,
    };
}

/// Fixed endpoint object table.
static mut ENDPOINTS: [Endpoint; MAX_ENDPOINTS] = [Endpoint::EMPTY; MAX_ENDPOINTS];

/// Fixed one-shot reply object table.
static mut REPLIES: [Reply; MAX_REPLIES] = [Reply::EMPTY; MAX_REPLIES];

/// Decision returned to the scheduler when an IPC waiter resumes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpcWaitDecision {
    /// Completion result was written; continue with this `rax` value.
    Complete(u64),
    /// The wait is still pending; park the task again.
    ReBlock(WaitDescriptor),
    /// The task state is inconsistent and must be contained.
    Quarantine,
}

fn endpoints() -> *mut [Endpoint; MAX_ENDPOINTS] {
    core::ptr::addr_of_mut!(ENDPOINTS)
}

fn replies() -> *mut [Reply; MAX_REPLIES] {
    core::ptr::addr_of_mut!(REPLIES)
}

fn to_handle(raw: u64) -> Handle {
    Handle::from_raw(raw)
}

fn endpoint_index(id: u32) -> Option<usize> {
    let index = usize::try_from(id.checked_sub(1)?).ok()?;
    (index < MAX_ENDPOINTS).then_some(index)
}

fn reply_index(id: u32) -> Option<usize> {
    let index = usize::try_from(id.checked_sub(1)?).ok()?;
    (index < MAX_REPLIES).then_some(index)
}

fn endpoint_rights() -> Rights {
    Rights::SEND
        .union(Rights::RECEIVE)
        .union(Rights::CALL)
        .union(Rights::TRANSFER)
}

fn write_user<T: Copy>(pid: u64, address: u64, value: &T) -> Result<(), ()> {
    let space = crate::process::space(pid).ok_or(())?;
    // Safety: every request and response record is `repr(C)` plain data with
    // no references. The byte view covers exactly one initialized value.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    space.copy_to_user(address, bytes).map_err(|_| ())
}

fn write_response<T: Copy>(pid: u64, address: u64, value: &T) -> u64 {
    match write_user(pid, address, value) {
        Ok(()) => 0,
        Err(()) => ERROR_FAULT,
    }
}

/// Returns true when no process table still references one object.
fn object_referenced(object_type: ObjectType, object_id: u32) -> bool {
    capability::has_any_handle(object_type, object_id)
}

/// Allocates and marks a new Endpoint object identifier.
pub fn create_endpoint_object() -> Option<u32> {
    for index in 0..MAX_ENDPOINTS {
        let id = index as u32 + 1;

        // Safety: single-core kernel path with interrupts disabled.
        let free = unsafe { !(*endpoints())[index].live };
        if free && !object_referenced(ObjectType::Endpoint, id) {
            // Safety: the endpoint slot is not live and no table references it.
            unsafe {
                (*endpoints())[index] = Endpoint {
                    live: true,
                    sender: None,
                    receiver: None,
                };
            }
            return Some(id);
        }
    }

    None
}

/// Frees one endpoint object when no handles and no pending state remain.
pub fn free_unreferenced_endpoint(id: u32) {
    free_endpoint_if_unreferenced(id);
}

/// Releases an endpoint object with no handles and no pending state.
fn free_endpoint_if_unreferenced(id: u32) {
    let Some(index) = endpoint_index(id) else {
        return;
    };

    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let endpoint = &(*endpoints())[index];
        if endpoint.live
            && endpoint.sender.is_none()
            && endpoint.receiver.is_none()
            && !object_referenced(ObjectType::Endpoint, id)
        {
            (*endpoints())[index] = Endpoint::EMPTY;
        }
    }
}

/// Allocates one one-shot reply object.
fn allocate_reply(reply: Reply) -> Option<u32> {
    for index in 0..MAX_REPLIES {
        // Safety: single-core kernel path with interrupts disabled.
        if unsafe { !(*replies())[index].live } {
            unsafe {
                (*replies())[index] = reply;
            }
            return Some(index as u32 + 1);
        }
    }
    None
}

fn free_reply(id: u32) {
    if let Some(index) = reply_index(id) {
        // Safety: single-core kernel path with interrupts disabled.
        unsafe {
            (*replies())[index] = Reply::EMPTY;
        }
    }
}

fn make_deadline(timeout_ticks: u64) -> u64 {
    if timeout_ticks == 0 {
        0
    } else {
        crate::user_sched::scheduler_now().saturating_add(timeout_ticks)
    }
}

fn validate_common(flags: u32, reserved: u32) -> Result<(), i32> {
    if flags != 0 || reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

fn validate_payload_read(pid: u64, ptr: u64, len: u32) -> Result<(), i32> {
    if len as usize > MAX_IPC_PAYLOAD_BYTES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    if len == 0 {
        return Ok(());
    }
    let space = crate::process::space(pid).ok_or(STATUS_PEER_DEAD)?;
    space
        .validate_user_range(ptr, u64::from(len), false)
        .map_err(|_| STATUS_FAULT)
}

fn validate_payload_write(pid: u64, ptr: u64, len: u32) -> Result<(), i32> {
    if len as usize > MAX_IPC_PAYLOAD_BYTES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    if len == 0 {
        return Ok(());
    }
    let space = crate::process::space(pid).ok_or(STATUS_PEER_DEAD)?;
    space
        .validate_user_range(ptr, u64::from(len), true)
        .map_err(|_| STATUS_FAULT)
}

#[allow(clippy::too_many_arguments)]
fn prepare_sender(
    pid: u64,
    endpoint_handle: u64,
    payload_ptr: u64,
    payload_len: u32,
    handle_count: u32,
    transfers: &[HandleTransfer; MAX_TRANSFER_HANDLES],
    flags: u32,
    reserved: u32,
    timeout_ticks: u64,
    is_call: bool,
    reply_ptr: u64,
    reply_capacity: u32,
    resp_ptr: u64,
) -> Result<SenderMsg, i32> {
    validate_common(flags, reserved)?;

    if handle_count as usize > MAX_TRANSFER_HANDLES {
        return Err(STATUS_INVALID_ARGUMENT);
    }

    let _endpoint = capability::require(
        pid,
        to_handle(endpoint_handle),
        ObjectType::Endpoint,
        if is_call { Rights::CALL } else { Rights::SEND },
    )
    .map_err(capability::error_status)?;

    validate_payload_read(pid, payload_ptr, payload_len)?;

    if is_call {
        if reply_capacity as usize > MAX_IPC_PAYLOAD_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        validate_payload_write(pid, reply_ptr, reply_capacity)?;
    }

    let mut validated = [None; MAX_TRANSFER_HANDLES];
    for (index, slot) in validated.iter_mut().enumerate() {
        if index >= handle_count as usize {
            continue;
        }
        let descriptor = transfers[index];
        if descriptor.reserved != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let capability = capability::duplicate_subset(
            pid,
            to_handle(descriptor.handle),
            Rights::from_bits(descriptor.rights),
        )
        .map_err(capability::error_status)?;
        *slot = Some(TransferCap {
            source: to_handle(descriptor.handle),
            capability,
        });
    }

    let identity = crate::principal::identity_for_pid(pid).ok_or(STATUS_STATE)?;
    if identity.validate().is_err() || identity.sender_pid != pid {
        return Err(STATUS_STATE);
    }

    Ok(SenderMsg {
        pid,
        identity,
        payload_ptr,
        payload_len,
        transfers: validated,
        handle_count,
        is_call,
        deadline: make_deadline(timeout_ticks),
        resp_ptr,
        reply_ptr,
        reply_capacity,
    })
}

/// Returns the sender identity that a receiver must authorize against.
///
/// The receiver must see the sender's current authority, not the send-time
/// snapshot: a principal revoked, rebound or lowered while the message was
/// queued is reported with its current fields, and a missing principal or a
/// different process instance (PID reuse) fails closed. The revocation and
/// rebind cases are exercised at runtime by the `storage_write` fixture; the
/// `STATUS_PEER_DEAD` branch is defense-in-depth: a sender blocked in the
/// rendezvous call cannot exit before delivery, so the QEMU fixture does not
/// reach it. The portable policy is host-tested in `nova_security::principal`.
fn delivery_sender_identity(sender: &SenderMsg) -> Result<CallerIdentity, i32> {
    let current = crate::principal::identity_for_pid(sender.pid);
    delivery_identity(&sender.identity, current.as_ref()).map_err(|_| STATUS_PEER_DEAD)
}

/// Revalidates one queued handle transfer against the sender's live table.
///
/// A transfer descriptor carries only authority the sender still holds; a
/// closed, revoked or replaced source handle invalidates the queued transfer
/// fail-closed. The kernel lookup is joined to the portable policy in
/// `nova_security::delivery_transfer`, which host tests cover directly. This
/// runtime rejection is defense-in-depth: a sender blocked in the rendezvous
/// call cannot close handles or exit before delivery, so the QEMU fixture does
/// not reach it and the label stays honest.
fn delivery_transfer(sender_pid: u64, transfer: &TransferCap) -> Result<Capability, i32> {
    let live = capability::require(
        sender_pid,
        transfer.source,
        transfer.capability.object_type,
        transfer.capability.rights,
    );
    transfer_policy(&transfer.capability, live).map_err(|_| STATUS_STALE_HANDLE)
}

/// Delivers one sender message directly into the receiver's address space.
///
/// Both full ranges are validated before any object or handle is installed or
/// any byte is copied. The sender's current principal and every queued handle
/// transfer are revalidated at delivery time, so authority revoked while the
/// message was queued cannot be exercised through it. On a copy failure every
/// object installed by this call is rolled back, so neither process observes a
/// partial message. The receiver response record is written on success.
fn deliver_message(sender: &SenderMsg, receiver: ReceiverMsg) -> Result<Option<u32>, i32> {
    let identity = delivery_sender_identity(sender)?;
    let sender_space = crate::process::space(sender.pid).ok_or(STATUS_PEER_DEAD)?;
    let receiver_space = crate::process::space(receiver.pid).ok_or(STATUS_PEER_DEAD)?;

    if receiver.payload_len < sender.payload_len {
        return Err(STATUS_INVALID_ARGUMENT);
    }

    validate_payload_read(sender.pid, sender.payload_ptr, sender.payload_len)?;
    validate_payload_write(receiver.pid, receiver.payload_ptr, sender.payload_len)?;
    let response_size = if receiver.wants_identity {
        size_of::<IpcReceiveIdentityResponse>()
    } else {
        size_of::<IpcReceiveResponse>()
    };
    validate_payload_write(receiver.pid, receiver.resp_ptr, response_size as u32)?;

    let needed = sender.handle_count as usize + usize::from(sender.is_call);
    let free = capability::free_slots(receiver.pid).ok_or(STATUS_PEER_DEAD)?;
    if free < needed {
        return Err(STATUS_TABLE_FULL);
    }

    // Revalidate every queued handle transfer against the sender's live table
    // before a reply object or receiver handle is installed.
    let mut validated_transfers = [None; MAX_TRANSFER_HANDLES];
    let mut validated_count = 0usize;
    for (index, slot) in sender
        .transfers
        .iter()
        .take(sender.handle_count as usize)
        .enumerate()
    {
        let transfer = slot.ok_or(STATUS_STATE)?;
        validated_transfers[index] = Some(delivery_transfer(sender.pid, &transfer)?);
        validated_count += 1;
    }
    if validated_count != sender.handle_count as usize {
        return Err(STATUS_STATE);
    }

    let mut installed_handles = [0u64; MAX_TRANSFER_HANDLES];
    let mut installed_caps = [None; MAX_TRANSFER_HANDLES];
    let mut installed_count = 0usize;
    let mut reply_id = None;
    let mut reply_handle = 0u64;

    if sender.is_call {
        let id = match allocate_reply(Reply {
            live: true,
            peer_dead: false,
            caller_pid: sender.pid,
            recipient_pid: receiver.pid,
            reply_ptr: sender.reply_ptr,
            reply_capacity: sender.reply_capacity,
            caller_resp_ptr: sender.resp_ptr,
        }) {
            Some(id) => id,
            None => return Err(STATUS_BUSY),
        };

        let handle = match capability::install(receiver.pid, ObjectType::Reply, id, Rights::REPLY) {
            Ok(handle) => handle,
            Err(error) => {
                free_reply(id);
                return Err(capability::error_status(error));
            }
        };

        reply_id = Some(id);
        reply_handle = handle.raw();
    }

    for cap in validated_transfers.iter().take(validated_count).flatten() {
        match capability::install(receiver.pid, cap.object_type, cap.object_id, cap.rights) {
            Ok(handle) => {
                installed_caps[installed_count] = Some((handle, *cap));
                installed_handles[installed_count] = handle.raw();
                installed_count += 1;
            }
            Err(error) => {
                for slot in installed_caps[..installed_count].iter().flatten() {
                    let _ = capability::remove(receiver.pid, slot.0);
                }
                if let Some(id) = reply_id {
                    let _ = capability::remove(receiver.pid, Handle::from_raw(reply_handle));
                    free_reply(id);
                }
                return Err(capability::error_status(error));
            }
        }
    }

    if sender.payload_len > 0
        && receiver_space
            .copy_from_space(
                receiver.payload_ptr,
                sender_space,
                sender.payload_ptr,
                u64::from(sender.payload_len),
            )
            .is_err()
    {
        for slot in installed_caps[..installed_count].iter().flatten() {
            let _ = capability::remove(receiver.pid, slot.0);
        }
        if let Some(id) = reply_id {
            let _ = capability::remove(receiver.pid, Handle::from_raw(reply_handle));
            free_reply(id);
        }
        return Err(STATUS_FAULT);
    }

    let response = IpcReceiveResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reply_handle,
        sender_pid: sender.pid,
        payload_len: sender.payload_len,
        handle_count: installed_count as u32,
        installed_handles,
    };

    let write_ok = if receiver.wants_identity {
        let full = IpcReceiveIdentityResponse { response, identity };
        write_user(receiver.pid, receiver.resp_ptr, &full).is_ok()
    } else {
        write_user(receiver.pid, receiver.resp_ptr, &response).is_ok()
    };

    if !write_ok {
        for slot in installed_caps[..installed_count].iter().flatten() {
            let _ = capability::remove(receiver.pid, slot.0);
        }
        if let Some(id) = reply_id {
            let _ = capability::revoke_object_for_process(receiver.pid, ObjectType::Reply, id);
            free_reply(id);
        }
        return Err(STATUS_FAULT);
    }

    Ok(reply_id)
}

/// Completes a one-way sender after its message was consumed.
fn complete_sender_send(sender: &SenderMsg) -> bool {
    let response = IpcSendResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        bytes_transferred: sender.payload_len,
        reserved: 0,
    };

    if write_user(sender.pid, sender.resp_ptr, &response).is_err() {
        return false;
    }

    crate::user_sched::ipc_complete_task(sender.pid, 0)
}

fn empty_receive_response(status: i32) -> IpcReceiveResponse {
    IpcReceiveResponse {
        header: nova_syscall::ResponseHeader::new(status),
        reply_handle: 0,
        sender_pid: 0,
        payload_len: 0,
        handle_count: 0,
        installed_handles: [0; MAX_TRANSFER_HANDLES],
    }
}

fn write_receive_result(
    pid: u64,
    resp_ptr: u64,
    response: &IpcReceiveResponse,
    wants_identity: bool,
) -> Result<(), ()> {
    if wants_identity {
        let full = IpcReceiveIdentityResponse {
            response: *response,
            identity: CallerIdentity::EMPTY,
        };
        write_user(pid, resp_ptr, &full)
    } else {
        write_user(pid, resp_ptr, response)
    }
}

/// Fails a blocked receiver's response after a delivery attempt fails.
fn fail_blocked_receiver(receiver: ReceiverMsg, status: i32) {
    let response = empty_receive_response(status);

    let result = match write_receive_result(
        receiver.pid,
        receiver.resp_ptr,
        &response,
        receiver.wants_identity,
    ) {
        Ok(()) => 0,
        Err(()) => ERROR_FAULT,
    };
    let _ = crate::user_sched::ipc_complete_task(receiver.pid, result);
}

/// Fails a blocked sender with one status response.
fn fail_blocked_sender(sender: &SenderMsg, status: i32) {
    if sender.is_call {
        let response = IpcCallResponse {
            header: nova_syscall::ResponseHeader::new(status),
            reply_len: 0,
            reserved: 0,
        };
        let result = match write_user(sender.pid, sender.resp_ptr, &response) {
            Ok(()) => 0,
            Err(()) => ERROR_FAULT,
        };
        let _ = crate::user_sched::ipc_complete_task(sender.pid, result);
    } else {
        let response = IpcSendResponse {
            header: nova_syscall::ResponseHeader::new(status),
            bytes_transferred: 0,
            reserved: 0,
        };
        let result = match write_user(sender.pid, sender.resp_ptr, &response) {
            Ok(()) => 0,
            Err(()) => ERROR_FAULT,
        };
        let _ = crate::user_sched::ipc_complete_task(sender.pid, result);
    }
}

fn take_pending_sender(endpoint_id: u32) -> Option<SenderMsg> {
    let index = endpoint_index(endpoint_id)?;
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let endpoint = &mut (*endpoints())[index];
        if !endpoint.live {
            return None;
        }
        endpoint.sender.take()
    }
}

fn restore_pending_sender(endpoint_id: u32, sender: SenderMsg) {
    let Some(index) = endpoint_index(endpoint_id) else {
        return;
    };
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let endpoint = &mut (*endpoints())[index];
        if endpoint.live && endpoint.sender.is_none() {
            endpoint.sender = Some(sender);
        }
    }
}

fn take_pending_receiver(endpoint_id: u32) -> Option<ReceiverMsg> {
    let index = endpoint_index(endpoint_id)?;
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let endpoint = &mut (*endpoints())[index];
        if !endpoint.live {
            return None;
        }
        endpoint.receiver.take()
    }
}

fn sender_from_request(pid: u64, req: &IpcSendRequest, resp_ptr: u64) -> Result<SenderMsg, i32> {
    prepare_sender(
        pid,
        req.endpoint_handle,
        req.payload_ptr,
        req.payload_len,
        req.handle_count,
        &req.transfers,
        req.flags,
        req.reserved,
        req.timeout_ticks,
        false,
        0,
        0,
        resp_ptr,
    )
}

fn call_from_request(pid: u64, req: &IpcCallRequest, resp_ptr: u64) -> Result<SenderMsg, i32> {
    prepare_sender(
        pid,
        req.endpoint_handle,
        req.payload_ptr,
        req.payload_len,
        req.handle_count,
        &req.transfers,
        req.flags,
        req.reserved,
        req.timeout_ticks,
        true,
        req.reply_ptr,
        req.reply_capacity,
        resp_ptr,
    )
}

fn finish_send_response(pid: u64, resp_ptr: u64, status: i32, bytes: u32) -> u64 {
    let response = IpcSendResponse {
        header: nova_syscall::ResponseHeader::new(status),
        bytes_transferred: bytes,
        reserved: 0,
    };
    write_response(pid, resp_ptr, &response)
}

fn finish_call_response(pid: u64, resp_ptr: u64, status: i32) -> u64 {
    let response = IpcCallResponse {
        header: nova_syscall::ResponseHeader::new(status),
        reply_len: 0,
        reserved: 0,
    };
    write_response(pid, resp_ptr, &response)
}

fn block_or_deliver_sender(
    pid: u64,
    frame: *mut u64,
    req_endpoint_handle: u64,
    sender: SenderMsg,
    resp_ptr: u64,
) -> u64 {
    let _ = pid;
    let endpoint = capability::require(
        sender.pid,
        to_handle(req_endpoint_handle),
        ObjectType::Endpoint,
        if sender.is_call {
            Rights::CALL
        } else {
            Rights::SEND
        },
    );

    let endpoint_id = match endpoint {
        Ok(cap) => cap.object_id,
        Err(error) => {
            return if sender.is_call {
                finish_call_response(sender.pid, resp_ptr, capability::error_status(error))
            } else {
                finish_send_response(sender.pid, resp_ptr, capability::error_status(error), 0)
            };
        }
    };

    let index = match endpoint_index(endpoint_id) {
        Some(index) => index,
        None => {
            let status = STATUS_INVALID_HANDLE;
            return if sender.is_call {
                finish_call_response(sender.pid, resp_ptr, status)
            } else {
                finish_send_response(sender.pid, resp_ptr, status, 0)
            };
        }
    };

    // Safety: single-core kernel path with interrupts disabled.
    let (live, sender_slot_used, receiver) = unsafe {
        let ep = &(*endpoints())[index];
        (ep.live, ep.sender.is_some(), ep.receiver)
    };

    if !live {
        let status = STATUS_INVALID_HANDLE;
        return if sender.is_call {
            finish_call_response(sender.pid, resp_ptr, status)
        } else {
            finish_send_response(sender.pid, resp_ptr, status, 0)
        };
    }

    if let Some(receiver) = receiver {
        let _ = take_pending_receiver(endpoint_id);
        match deliver_message(&sender, receiver) {
            Ok(reply_id) => {
                if !crate::user_sched::ipc_complete_task(receiver.pid, 0) {
                    // The receiver disappeared between validation and wake. No
                    // partial message is exposed; fail the sender.
                    let status = STATUS_PEER_DEAD;
                    if sender.is_call {
                        return finish_call_response(sender.pid, resp_ptr, status);
                    }
                    return finish_send_response(sender.pid, resp_ptr, status, 0);
                }

                if sender.is_call {
                    let Some(reply_id) = reply_id else {
                        return finish_call_response(sender.pid, resp_ptr, STATUS_STATE);
                    };
                    // The caller is the running task. Park it until the one-shot
                    // reply arrives or its deadline expires.
                    crate::user_sched::ipc_wait(
                        frame,
                        sender.pid,
                        WaitDescriptor::IpcReply {
                            reply_id,
                            deadline: sender.deadline,
                        },
                    );
                }

                // One-way send to an already-waiting receiver completes in
                // this syscall; the caller is running and must not be woken.
                return finish_send_response(sender.pid, resp_ptr, STATUS_OK, sender.payload_len);
            }
            Err(status) => {
                fail_blocked_receiver(receiver, status);
                return if sender.is_call {
                    finish_call_response(sender.pid, resp_ptr, status)
                } else {
                    finish_send_response(sender.pid, resp_ptr, status, 0)
                };
            }
        }
    }

    if sender_slot_used {
        return if sender.is_call {
            finish_call_response(sender.pid, resp_ptr, STATUS_BUSY)
        } else {
            finish_send_response(sender.pid, resp_ptr, STATUS_BUSY, 0)
        };
    }

    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        (*endpoints())[index].sender = Some(sender);
    }

    let wait = if sender.is_call {
        WaitDescriptor::IpcCall {
            endpoint_id,
            deadline: sender.deadline,
        }
    } else {
        WaitDescriptor::IpcSend {
            endpoint_id,
            deadline: sender.deadline,
        }
    };

    crate::user_sched::ipc_wait(frame, sender.pid, wait)
}

/// Handles `SYS_IPC_SEND`.
pub fn syscall_send(pid: u64, frame: *mut u64, req: &IpcSendRequest, resp_ptr: u64) -> u64 {
    let sender = match sender_from_request(pid, req, resp_ptr) {
        Ok(sender) => sender,
        Err(status) => return finish_send_response(pid, resp_ptr, status, 0),
    };

    block_or_deliver_sender(pid, frame, req.endpoint_handle, sender, resp_ptr)
}

/// Handles `SYS_IPC_CALL`.
pub fn syscall_call(pid: u64, frame: *mut u64, req: &IpcCallRequest, resp_ptr: u64) -> u64 {
    let sender = match call_from_request(pid, req, resp_ptr) {
        Ok(sender) => sender,
        Err(status) => return finish_call_response(pid, resp_ptr, status),
    };

    block_or_deliver_sender(pid, frame, req.endpoint_handle, sender, resp_ptr)
}

/// Handles `SYS_IPC_RECEIVE` (21): the legacy 64-byte response is unchanged.
pub fn syscall_receive(pid: u64, frame: *mut u64, req: &IpcReceiveRequest, resp_ptr: u64) -> u64 {
    syscall_receive_inner(pid, frame, req, resp_ptr, false)
}

/// Handles `SYS_IPC_RECEIVE_IDENTITY` (48): appends the kernel-captured
/// sender identity to the unchanged 64-byte receive response prefix.
pub fn syscall_receive_identity(
    pid: u64,
    frame: *mut u64,
    req: &IpcReceiveRequest,
    resp_ptr: u64,
) -> u64 {
    syscall_receive_inner(pid, frame, req, resp_ptr, true)
}

fn syscall_receive_inner(
    pid: u64,
    frame: *mut u64,
    req: &IpcReceiveRequest,
    resp_ptr: u64,
    wants_identity: bool,
) -> u64 {
    if let Err(status) = validate_common(req.flags, req.reserved) {
        return finish_receive_error(pid, resp_ptr, status, wants_identity);
    }

    if req.reserved2 != 0 {
        return finish_receive_error(pid, resp_ptr, STATUS_INVALID_ARGUMENT, wants_identity);
    }

    if req.payload_len as usize > MAX_IPC_PAYLOAD_BYTES {
        return finish_receive_error(pid, resp_ptr, STATUS_INVALID_ARGUMENT, wants_identity);
    }

    let endpoint = match capability::require(
        pid,
        to_handle(req.endpoint_handle),
        ObjectType::Endpoint,
        Rights::RECEIVE,
    ) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            return finish_receive_error(
                pid,
                resp_ptr,
                capability::error_status(error),
                wants_identity,
            );
        }
    };

    let endpoint_id = endpoint.object_id;
    let Some(index) = endpoint_index(endpoint_id) else {
        return finish_receive_error(pid, resp_ptr, STATUS_INVALID_HANDLE, wants_identity);
    };

    if validate_payload_write(pid, req.payload_ptr, req.payload_len).is_err() {
        return finish_receive_error(pid, resp_ptr, STATUS_FAULT, wants_identity);
    }

    let response_size = if wants_identity {
        size_of::<IpcReceiveIdentityResponse>()
    } else {
        size_of::<IpcReceiveResponse>()
    };
    if let Err(status) = validate_payload_write(pid, resp_ptr, response_size as u32) {
        return finish_receive_error(pid, resp_ptr, status, wants_identity);
    }

    let receiver = ReceiverMsg {
        pid,
        payload_ptr: req.payload_ptr,
        payload_len: req.payload_len,
        resp_ptr,
        deadline: make_deadline(req.timeout_ticks),
        wants_identity,
    };

    // Safety: single-core kernel path with interrupts disabled.
    let (live, pending_sender, receiver_slot_used) = unsafe {
        let ep = &(*endpoints())[index];
        (ep.live, ep.sender, ep.receiver.is_some())
    };

    if !live {
        return finish_receive_error(pid, resp_ptr, STATUS_INVALID_HANDLE, wants_identity);
    }

    if let Some(sender) = pending_sender {
        let _ = take_pending_sender(endpoint_id);
        match deliver_message(&sender, receiver) {
            Ok(reply_id) => {
                if sender.is_call {
                    let Some(reply_id) = reply_id else {
                        fail_blocked_sender(&sender, STATUS_STATE);
                        return finish_receive_error(pid, resp_ptr, STATUS_STATE, wants_identity);
                    };
                    if !crate::user_sched::ipc_transition_wait(
                        sender.pid,
                        WaitDescriptor::IpcReply {
                            reply_id,
                            deadline: sender.deadline,
                        },
                    ) {
                        fail_blocked_sender(&sender, STATUS_STATE);
                        return finish_receive_error(pid, resp_ptr, STATUS_STATE, wants_identity);
                    }
                } else if !complete_sender_send(&sender) {
                    return finish_receive_error(pid, resp_ptr, STATUS_STATE, wants_identity);
                }

                return 0;
            }
            Err(status) => {
                restore_pending_sender(endpoint_id, sender);
                return finish_receive_error(pid, resp_ptr, status, wants_identity);
            }
        }
    }

    if receiver_slot_used {
        return finish_receive_error(pid, resp_ptr, STATUS_BUSY, wants_identity);
    }

    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        (*endpoints())[index].receiver = Some(receiver);
    }

    crate::user_sched::ipc_wait(
        frame,
        pid,
        WaitDescriptor::IpcReceive {
            endpoint_id,
            deadline: receiver.deadline,
        },
    )
}

fn finish_receive_error(pid: u64, resp_ptr: u64, status: i32, wants_identity: bool) -> u64 {
    let response = empty_receive_response(status);
    match write_receive_result(pid, resp_ptr, &response, wants_identity) {
        Ok(()) => 0,
        Err(()) => ERROR_FAULT,
    }
}

fn finish_reply_response(pid: u64, resp_ptr: u64, status: i32, delivered: u32) -> u64 {
    let response = IpcReplyResponse {
        header: nova_syscall::ResponseHeader::new(status),
        delivered,
        reserved: 0,
    };
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_IPC_REPLY`.
pub fn syscall_reply(pid: u64, req: &IpcReplyRequest, resp_ptr: u64) -> u64 {
    if let Err(status) = validate_common(req.flags, req.reserved) {
        return finish_reply_response(pid, resp_ptr, status, 0);
    }
    if req.reserved2 != 0 {
        return finish_reply_response(pid, resp_ptr, STATUS_INVALID_ARGUMENT, 0);
    }
    if req.payload_len as usize > MAX_IPC_PAYLOAD_BYTES {
        return finish_reply_response(pid, resp_ptr, STATUS_INVALID_ARGUMENT, 0);
    }

    let capability = match capability::require(
        pid,
        to_handle(req.reply_handle),
        ObjectType::Reply,
        Rights::REPLY,
    ) {
        Ok(capability) => capability,
        Err(error) => {
            return finish_reply_response(pid, resp_ptr, capability::error_status(error), 0);
        }
    };

    let Some(index) = reply_index(capability.object_id) else {
        return finish_reply_response(pid, resp_ptr, STATUS_INVALID_HANDLE, 0);
    };

    // Safety: single-core kernel path with interrupts disabled.
    let reply = unsafe { (*replies())[index] };

    if !reply.live {
        return finish_reply_response(pid, resp_ptr, STATUS_STALE_HANDLE, 0);
    }

    if reply.peer_dead {
        let _ = capability::remove(pid, to_handle(req.reply_handle));
        free_reply(capability.object_id);
        return finish_reply_response(pid, resp_ptr, STATUS_PEER_DEAD, 0);
    }

    if reply.caller_pid == 0
        || crate::process::state(reply.caller_pid) != crate::process::ProcessState::Running
    {
        let _ = capability::remove(pid, to_handle(req.reply_handle));
        free_reply(capability.object_id);
        return finish_reply_response(pid, resp_ptr, STATUS_PEER_DEAD, 0);
    }

    if req.payload_len > reply.reply_capacity {
        return finish_reply_response(pid, resp_ptr, STATUS_INVALID_ARGUMENT, 0);
    }

    if let Err(status) = validate_payload_read(pid, req.payload_ptr, req.payload_len) {
        return finish_reply_response(pid, resp_ptr, status, 0);
    }

    if let Err(status) = validate_payload_write(reply.caller_pid, reply.reply_ptr, req.payload_len)
    {
        return finish_reply_response(pid, resp_ptr, status, 0);
    }

    if let Err(status) = validate_payload_write(
        reply.caller_pid,
        reply.caller_resp_ptr,
        size_of::<IpcCallResponse>() as u32,
    ) {
        return finish_reply_response(pid, resp_ptr, status, 0);
    }

    let Some(replier_space) = crate::process::space(pid) else {
        return finish_reply_response(pid, resp_ptr, STATUS_PEER_DEAD, 0);
    };
    let Some(caller_space) = crate::process::space(reply.caller_pid) else {
        return finish_reply_response(pid, resp_ptr, STATUS_PEER_DEAD, 0);
    };

    if req.payload_len > 0
        && caller_space
            .copy_from_space(
                reply.reply_ptr,
                replier_space,
                req.payload_ptr,
                u64::from(req.payload_len),
            )
            .is_err()
    {
        return finish_reply_response(pid, resp_ptr, STATUS_FAULT, 0);
    }

    let call_response = IpcCallResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reply_len: req.payload_len,
        reserved: 0,
    };

    if write_user(reply.caller_pid, reply.caller_resp_ptr, &call_response).is_err() {
        return finish_reply_response(pid, resp_ptr, STATUS_FAULT, 0);
    }

    let _ = capability::remove(pid, to_handle(req.reply_handle));
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        (*replies())[index] = Reply::EMPTY;
    }

    if !crate::user_sched::ipc_complete_task(reply.caller_pid, 0) {
        return finish_reply_response(pid, resp_ptr, STATUS_STATE, 0);
    }

    finish_reply_response(pid, resp_ptr, STATUS_OK, 1)
}

/// Handles `SYS_IPC_CANCEL`.
pub fn syscall_cancel(pid: u64, req: &IpcCancelRequest, resp_ptr: u64) -> u64 {
    if let Err(status) = validate_common(req.flags, req.reserved) {
        let response = IpcCancelResponse {
            header: nova_syscall::ResponseHeader::new(status),
        };
        return write_response(pid, resp_ptr, &response);
    }

    let capability = match capability::require(
        pid,
        to_handle(req.reply_handle),
        ObjectType::Reply,
        Rights::REPLY,
    ) {
        Ok(capability) => capability,
        Err(error) => {
            let response = IpcCancelResponse {
                header: nova_syscall::ResponseHeader::new(capability::error_status(error)),
            };
            return write_response(pid, resp_ptr, &response);
        }
    };

    let Some(index) = reply_index(capability.object_id) else {
        let response = IpcCancelResponse {
            header: nova_syscall::ResponseHeader::new(STATUS_INVALID_HANDLE),
        };
        return write_response(pid, resp_ptr, &response);
    };

    // Safety: single-core kernel path with interrupts disabled.
    let reply = unsafe { (*replies())[index] };
    if !reply.live {
        let response = IpcCancelResponse {
            header: nova_syscall::ResponseHeader::new(STATUS_STALE_HANDLE),
        };
        return write_response(pid, resp_ptr, &response);
    }

    let _ = capability::remove(pid, to_handle(req.reply_handle));

    if reply.peer_dead
        || crate::process::state(reply.caller_pid) != crate::process::ProcessState::Running
    {
        // Safety: single-core kernel path with interrupts disabled.
        unsafe {
            (*replies())[index] = Reply::EMPTY;
        }
        let response = IpcCancelResponse {
            header: nova_syscall::ResponseHeader::new(STATUS_PEER_DEAD),
        };
        return write_response(pid, resp_ptr, &response);
    }

    let call_response = IpcCallResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_CANCELED),
        reply_len: 0,
        reserved: 0,
    };
    let caller_ok = write_user(reply.caller_pid, reply.caller_resp_ptr, &call_response).is_ok();
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        (*replies())[index] = Reply::EMPTY;
    }

    if !caller_ok {
        let response = IpcCancelResponse {
            header: nova_syscall::ResponseHeader::new(STATUS_FAULT),
        };
        return write_response(pid, resp_ptr, &response);
    }

    let _ = crate::user_sched::ipc_complete_task(reply.caller_pid, 0);
    let response = IpcCancelResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
    };
    write_response(pid, resp_ptr, &response)
}

/// Cancels a pending call when its one-shot reply handle is closed.
pub fn handle_closed(pid: u64, capability: Capability) {
    match capability.object_type {
        ObjectType::Reply => {
            let Some(index) = reply_index(capability.object_id) else {
                return;
            };
            // Safety: single-core kernel path with interrupts disabled.
            let reply = unsafe { (*replies())[index] };
            if !reply.live {
                return;
            }

            if reply.peer_dead
                || reply.caller_pid == 0
                || crate::process::state(reply.caller_pid) != crate::process::ProcessState::Running
            {
                // Safety: single-core kernel path with interrupts disabled.
                unsafe {
                    (*replies())[index] = Reply::EMPTY;
                }
                return;
            }

            let response = IpcCallResponse {
                header: nova_syscall::ResponseHeader::new(STATUS_CANCELED),
                reply_len: 0,
                reserved: 0,
            };
            let copy_ok = write_user(reply.caller_pid, reply.caller_resp_ptr, &response).is_ok();
            // Safety: single-core kernel path with interrupts disabled.
            unsafe {
                (*replies())[index] = Reply::EMPTY;
            }
            let result = if copy_ok { 0 } else { ERROR_FAULT };
            let _ = crate::user_sched::ipc_complete_task(reply.caller_pid, result);
            let _ = pid;
        }
        ObjectType::Endpoint if !object_referenced(ObjectType::Endpoint, capability.object_id) => {
            cleanup_unreferenced_endpoint(capability.object_id);
        }
        ObjectType::SharedSurface => {
            crate::shared_surface::free_unreferenced();
        }
        ObjectType::IdentityAuthority => {
            // Fail closed when the last identity authority handle is closed
            // explicitly, exactly as process teardown of the last holder
            // does: no live process may keep a user session without an
            // authority. The check runs after `capability::remove` already
            // invalidated this handle.
            let revoked = crate::capability::revoke_users_without_authority(capability.object_id);
            if revoked != 0 {
                // Safety: serial output is initialized before processes run
                // and this single-core syscall path runs with interrupts
                // disabled.
                unsafe {
                    crate::serial::write_string(
                        "[IDENTITY] revoked live user principals after authority handle close: ",
                    );
                    crate::write_number(revoked as u64);
                    crate::serial::write_string("\n");
                }
            }
        }
        _ => {}
    }
}

const fn capability_rights(capability: Capability) -> u32 {
    capability.rights.bits()
}

/// Wakes pending participants of an endpoint with no remaining handles.
fn cleanup_unreferenced_endpoint(id: u32) {
    let Some(index) = endpoint_index(id) else {
        return;
    };

    // Safety: single-core kernel path with interrupts disabled.
    let (sender, receiver) = unsafe {
        let ep = &(*endpoints())[index];
        if !ep.live {
            (None, None)
        } else {
            (ep.sender, ep.receiver)
        }
    };

    if let Some(sender) = sender {
        let _ = take_pending_sender(id);
        fail_blocked_sender(&sender, STATUS_PEER_DEAD);
    }

    if let Some(receiver) = receiver {
        let _ = take_pending_receiver(id);
        fail_blocked_receiver(receiver, STATUS_PEER_DEAD);
    }

    free_endpoint_if_unreferenced(id);
}

/// Completes timeout handling when an IPC waiter resumes.
pub fn resume_wait(pid: u64, wait: WaitDescriptor) -> IpcWaitDecision {
    match wait {
        WaitDescriptor::IpcSend {
            endpoint_id,
            deadline,
        }
        | WaitDescriptor::IpcCall {
            endpoint_id,
            deadline,
        } => {
            let Some(index) = endpoint_index(endpoint_id) else {
                return IpcWaitDecision::Quarantine;
            };

            // Safety: single-core kernel path with interrupts disabled.
            let matches = unsafe {
                (*endpoints())[index]
                    .sender
                    .is_some_and(|sender| sender.pid == pid)
            };

            if !matches {
                return IpcWaitDecision::Quarantine;
            }

            let now = crate::user_sched::scheduler_now();
            if deadline != 0 && now >= deadline {
                let Some(sender) = take_pending_sender(endpoint_id) else {
                    return IpcWaitDecision::Quarantine;
                };
                let result = if sender.is_call {
                    let response = IpcCallResponse {
                        header: nova_syscall::ResponseHeader::new(STATUS_TIMEOUT),
                        reply_len: 0,
                        reserved: 0,
                    };
                    write_user(pid, sender.resp_ptr, &response)
                } else {
                    let response = IpcSendResponse {
                        header: nova_syscall::ResponseHeader::new(STATUS_TIMEOUT),
                        bytes_transferred: 0,
                        reserved: 0,
                    };
                    write_user(pid, sender.resp_ptr, &response)
                };
                return match result {
                    Ok(()) => IpcWaitDecision::Complete(0),
                    Err(()) => IpcWaitDecision::Complete(ERROR_FAULT),
                };
            }

            IpcWaitDecision::ReBlock(wait)
        }
        WaitDescriptor::IpcReceive {
            endpoint_id,
            deadline,
        } => {
            let Some(index) = endpoint_index(endpoint_id) else {
                return IpcWaitDecision::Quarantine;
            };

            // Safety: single-core kernel path with interrupts disabled.
            let matches = unsafe {
                (*endpoints())[index]
                    .receiver
                    .is_some_and(|receiver| receiver.pid == pid)
            };

            if !matches {
                return IpcWaitDecision::Quarantine;
            }

            let now = crate::user_sched::scheduler_now();
            if deadline != 0 && now >= deadline {
                let Some(receiver) = take_pending_receiver(endpoint_id) else {
                    return IpcWaitDecision::Quarantine;
                };
                let response = empty_receive_response(STATUS_TIMEOUT);
                return match write_receive_result(
                    pid,
                    receiver.resp_ptr,
                    &response,
                    receiver.wants_identity,
                ) {
                    Ok(()) => IpcWaitDecision::Complete(0),
                    Err(()) => IpcWaitDecision::Complete(ERROR_FAULT),
                };
            }

            IpcWaitDecision::ReBlock(wait)
        }
        WaitDescriptor::IpcReply { reply_id, deadline } => {
            let Some(index) = reply_index(reply_id) else {
                return IpcWaitDecision::Quarantine;
            };

            // Safety: single-core kernel path with interrupts disabled.
            let reply = unsafe { (*replies())[index] };
            if !reply.live {
                return IpcWaitDecision::Quarantine;
            }
            if reply.caller_pid != pid {
                return IpcWaitDecision::Quarantine;
            }

            let now = crate::user_sched::scheduler_now();
            if deadline != 0 && now >= deadline {
                let response = IpcCallResponse {
                    header: nova_syscall::ResponseHeader::new(STATUS_TIMEOUT),
                    reply_len: 0,
                    reserved: 0,
                };
                let copy_ok = write_user(pid, reply.caller_resp_ptr, &response).is_ok();
                let _ = capability::revoke_object_for_process(
                    reply.recipient_pid,
                    ObjectType::Reply,
                    reply_id,
                );
                // Safety: single-core kernel path with interrupts disabled.
                unsafe {
                    (*replies())[index] = Reply::EMPTY;
                }
                return if copy_ok {
                    IpcWaitDecision::Complete(0)
                } else {
                    IpcWaitDecision::Complete(ERROR_FAULT)
                };
            }

            IpcWaitDecision::ReBlock(wait)
        }
        _ => IpcWaitDecision::Quarantine,
    }
}

/// Releases every IPC object and pending operation tied to one process.
pub fn release_process(pid: u64) {
    if pid == 0 {
        return;
    }

    // Clear pending senders/receivers owned by this process and wake peers
    // whose endpoint lost all handles.
    for index in 0..MAX_ENDPOINTS {
        let endpoint_id = index as u32 + 1;

        // Safety: single-core kernel path with interrupts disabled.
        let (sender_owner, receiver_owner, has_sender, has_receiver) = unsafe {
            let ep = &(*endpoints())[index];
            (
                ep.sender.is_some_and(|sender| sender.pid == pid),
                ep.receiver.is_some_and(|receiver| receiver.pid == pid),
                ep.sender.is_some(),
                ep.receiver.is_some(),
            )
        };

        if sender_owner && has_sender {
            // The sender process is being cleaned up; the receiver is not
            // present because only one side can be pending at a time.
            let _ = take_pending_sender(endpoint_id);
        }

        if receiver_owner && has_receiver {
            let _ = take_pending_receiver(endpoint_id);
        }
    }

    // Replies where this process was the recipient are canceled for the caller.
    for index in 0..MAX_REPLIES {
        let reply_id = index as u32 + 1;

        // Safety: single-core kernel path with interrupts disabled.
        let reply = unsafe { (*replies())[index] };
        if !reply.live {
            continue;
        }

        if reply.recipient_pid == pid {
            if reply.peer_dead || reply.caller_pid == 0 {
                free_reply(reply_id);
                continue;
            }

            if crate::process::state(reply.caller_pid) == crate::process::ProcessState::Running {
                let response = IpcCallResponse {
                    header: nova_syscall::ResponseHeader::new(STATUS_PEER_DEAD),
                    reply_len: 0,
                    reserved: 0,
                };
                let result = match write_user(reply.caller_pid, reply.caller_resp_ptr, &response) {
                    Ok(()) => 0,
                    Err(()) => ERROR_FAULT,
                };
                let _ = crate::user_sched::ipc_complete_task(reply.caller_pid, result);
            }
            free_reply(reply_id);
        } else if reply.caller_pid == pid {
            // Mark the one-shot object peer-dead. The recipient's later reply
            // or cancel returns STATUS_PEER_DEAD and consumes the handle.
            // Safety: single-core kernel path with interrupts disabled.
            unsafe {
                (*replies())[index].peer_dead = true;
            }
        }
    }

    // Endpoints with no remaining handles fail any pending peer and release.
    for index in 0..MAX_ENDPOINTS {
        let endpoint_id = index as u32 + 1;

        // Safety: single-core kernel path with interrupts disabled.
        let (live, sender, receiver) = unsafe {
            let ep = &(*endpoints())[index];
            (ep.live, ep.sender, ep.receiver)
        };

        if !live || object_referenced(ObjectType::Endpoint, endpoint_id) {
            continue;
        }

        if let Some(sender) = sender {
            let _ = take_pending_sender(endpoint_id);
            fail_blocked_sender(&sender, STATUS_PEER_DEAD);
        }
        if let Some(receiver) = receiver {
            let _ = take_pending_receiver(endpoint_id);
            fail_blocked_receiver(receiver, STATUS_PEER_DEAD);
        }
        free_endpoint_if_unreferenced(endpoint_id);
    }
}

/// Handles `SYS_HANDLE_CLOSE`.
pub fn syscall_handle_close(pid: u64, req: &HandleCloseRequest, resp_ptr: u64) -> u64 {
    let status = match capability::remove(pid, to_handle(req.handle)) {
        Ok(capability) => {
            handle_closed(pid, capability);
            STATUS_OK
        }
        Err(error) => capability::error_status(error),
    };

    let response = HandleCloseResponse {
        header: nova_syscall::ResponseHeader::new(status),
    };
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_HANDLE_INFO`.
pub fn syscall_handle_info(pid: u64, req: &HandleInfoRequest, resp_ptr: u64) -> u64 {
    let response = match capability::lookup(pid, to_handle(req.handle)) {
        Ok(capability) => HandleInfoResponse {
            header: nova_syscall::ResponseHeader::new(STATUS_OK),
            object_type: capability::object_type_code(capability.object_type),
            rights: capability_rights(capability),
            object_id: capability.object_id,
            reserved: 0,
        },
        Err(error) => HandleInfoResponse {
            header: nova_syscall::ResponseHeader::new(capability::error_status(error)),
            object_type: 0,
            rights: 0,
            object_id: 0,
            reserved: 0,
        },
    };
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_ENDPOINT_CREATE`.
pub fn syscall_endpoint_create(
    pid: u64,
    req: &nova_syscall::EndpointCreateRequest,
    resp_ptr: u64,
) -> u64 {
    let status_and_handle = (|| -> Result<Handle, i32> {
        validate_common(req.flags, req.reserved)?;
        let id = create_endpoint_object().ok_or(STATUS_BUSY)?;
        capability::install(pid, ObjectType::Endpoint, id, endpoint_rights()).map_err(|error| {
            let status = capability::error_status(error);
            free_endpoint_if_unreferenced(id);
            status
        })
    })();

    let response = match status_and_handle {
        Ok(handle) => nova_syscall::EndpointCreateResponse {
            header: nova_syscall::ResponseHeader::new(STATUS_OK),
            endpoint_handle: handle.raw(),
        },
        Err(status) => nova_syscall::EndpointCreateResponse {
            header: nova_syscall::ResponseHeader::new(status),
            endpoint_handle: 0,
        },
    };
    write_response(pid, resp_ptr, &response)
}
