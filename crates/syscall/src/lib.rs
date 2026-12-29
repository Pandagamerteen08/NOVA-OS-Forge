//! NOVA system-call ABI, numbers and the kernel-side call table.
//!
//! # ABI
//!
//! The caller puts the number in `rax` and up to three arguments in `rdi`,
//! `rsi` and `rdx`. The kernel returns the result in `rax` with `int 0x80`.
//! Callee-saved registers `rbx`, `rbp` and `r12` through `r15` are preserved.
//! Every caller-saved register (`rax`, `rcx`, `rdx`, `rsi`, `rdi`, `r8`, `r9`,
//! `r10`, `r11`) may be clobbered.
//!
//! A successful call returns a value that is not an error. An error is one of
//! the `ERROR_*` values; they are the top five `u64` values. `SYS_ADD` is
//! checked and converts both arithmetic overflow and a sum that would collide
//! with the error range into `ERROR_ARGUMENT`. `SYS_EXIT` rejects a status in
//! the error range with `ERROR_ARGUMENT`, so `SYS_WAIT` cannot return an
//! error-looking success value either. No successful result equals an error
//! value.
//!
//! Pointer arguments are never dereferenced here. The kernel validates them
//! against the live process page tables before it copies any byte.

#![no_std]

pub mod storage;

/// Returns a fixed marker value.
pub const SYS_PING: u64 = 0;

/// Adds the first two arguments with checked `u64` arithmetic.
///
/// Overflow returns `ERROR_ARGUMENT`. A sum inside the reserved error range
/// also returns `ERROR_ARGUMENT` so a valid result cannot be mistaken for an
/// error.
pub const SYS_ADD: u64 = 1;

/// Returns the syscall ABI version.
pub const SYS_VERSION: u64 = 2;

/// Ends the calling process. The kernel handles this number directly.
pub const SYS_EXIT: u64 = 3;

/// Returns the calling process identifier.
pub const SYS_GETPID: u64 = 4;

/// Writes a user buffer to the kernel serial console.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count. The buffer must be
/// readable in the calling process. Returns the number of bytes written.
pub const SYS_WRITE: u64 = 5;

/// Yields the calling user task to the next ready task.
///
/// The task's complete register frame is saved and resumed later. Returns zero
/// when the task is selected again.
pub const SYS_YIELD: u64 = 6;

/// Creates and loads a child process from a user-supplied ELF64 image.
///
/// Arguments: `rdi` = user pointer, `rsi` = image length. The image must fit
/// [`MAX_SPAWN_IMAGE_BYTES`] and be readable in the calling process. Returns
/// the child PID on success.
pub const SYS_SPAWN: u64 = 7;

/// Waits for a child process to exit and reaps it.
///
/// Arguments: `rdi` = child PID. The caller blocks while the child is live.
/// Returns the child exit status. The child must have been created by the
/// calling process.
pub const SYS_WAIT: u64 = 8;

/// Returns the calling process's parent PID.
///
/// A root process, or a caller whose parent has finished or is missing,
/// receives zero. A stale or missing caller record receives `ERROR_STATE`.
pub const SYS_GETPPID: u64 = 9;

/// Copies the read-only geometry of the kernel-owned full-screen surface.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count. The count must equal
/// [`SURFACE_INFO_BYTES`]. The kernel writes one [`SurfaceInfo`] record.
/// A valid call from a process that does not own the display surface returns
/// [`ERROR_PERMISSION`] after argument and user-range validation.
pub const SYS_SURFACE_INFO: u64 = 10;

/// Presents one bounded rectangle of canonical XRGB8888 pixels.
///
/// Arguments: `rdi` = user pointer to one [`SurfacePresent`] descriptor,
/// `rsi` = byte count (must equal [`SURFACE_PRESENT_BYTES`]). The descriptor
/// names a tightly packed rectangle inside the display and the user buffer
/// that holds it. The kernel validates the rectangle, the buffer and the
/// byte count before it checks surface ownership and converts or writes any
/// pixel. A valid call from a non-owner returns [`ERROR_PERMISSION`].
pub const SYS_SURFACE_PRESENT: u64 = 11;

/// Reads one ordered keyboard event, blocking while the queue is empty.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count (must equal
/// [`KEY_EVENT_BYTES`]). The kernel writes one [`KeyEventRecord`]. A valid
/// call from a process that is not the kernel-granted input owner returns
/// [`ERROR_PERMISSION`]. When the queue is empty, the task enters the scheduler
/// `Blocked` state and other ready tasks can run until a keyboard event wakes
/// it. The event is validated and copied in scheduler context.
pub const SYS_KEY_READ: u64 = 12;

/// Copies bounded read-only system identity information.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count (must equal
/// [`SYSTEM_INFO_BYTES`]). Any active ring-3 process may call this read-only
/// interface. The kernel validates the exact length, caller state and
/// writable user range, then writes one [`SystemInfo`] record. No kernel
/// pointer or arbitrary memory is exposed.
pub const SYS_SYSTEM_INFO: u64 = 13;

/// Copies bounded read-only memory statistics.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count (must equal
/// [`MEMORY_INFO_BYTES`]). The kernel writes one [`MemoryInfo`] record. The
/// record carries aggregate frame counts and, when the heap is initialized,
/// heap totals. Availability flags distinguish a real zero from unavailable
/// data. No frame addresses or page-table contents are exposed.
pub const SYS_MEMORY_INFO: u64 = 14;

/// Copies a bounded snapshot of live process records.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count (must equal
/// [`PROCESS_SNAPSHOT_BYTES`]). The kernel writes one [`ProcessSnapshot`]
/// record containing at most [`MAX_PROCESS_SNAPSHOT`] entries. The snapshot
/// contains stable identifiers and lifecycle fields only.
pub const SYS_PROCESS_INFO: u64 = 15;

/// Copies monotonic elapsed-time information.
///
/// Arguments: `rdi` = user pointer, `rsi` = byte count (must equal
/// [`UPTIME_INFO_BYTES`]). The kernel writes one [`UptimeInfo`] record. If the
/// timestamp counter was not calibrated, the call succeeds with
/// `available == 0` so zero uptime is not fabricated.
pub const SYS_UPTIME_INFO: u64 = 16;

/// Result of [`SYS_PING`]. The bytes spell `NOVA` in little-endian order.
pub const PING_VALUE: u64 = 0x4156_4f4e;

/// Result of [`SYS_VERSION`]. High byte 4, low byte 16.
pub const VERSION_VALUE: u64 = 0x0410;

/// Result for an unknown syscall number.
pub const ERROR_INVALID: u64 = u64::MAX;

/// Result when a user pointer or range is invalid.
pub const ERROR_FAULT: u64 = u64::MAX - 1;

/// Result when an argument value is invalid.
pub const ERROR_ARGUMENT: u64 = u64::MAX - 2;

/// Result when the process state does not allow the call.
pub const ERROR_STATE: u64 = u64::MAX - 3;

/// Result when the process does not own the required access.
pub const ERROR_PERMISSION: u64 = u64::MAX - 4;

/// Largest user-write request accepted by [`SYS_WRITE`].
pub const MAX_WRITE_BYTES: u64 = 256;

/// Largest ELF64 image accepted by [`SYS_SPAWN`].
pub const MAX_SPAWN_IMAGE_BYTES: u64 = 16 * 1024;

/// Canonical user pixel format: 0x00RRGGBB in a little-endian `u32`.
pub const SURFACE_FORMAT_XRGB8888: u32 = 1;

/// Byte length of [`SurfaceInfo`].
pub const SURFACE_INFO_BYTES: u64 = 32;

/// Read-only geometry copied by [`SYS_SURFACE_INFO`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceInfo {
    /// Visible width in pixels.
    pub width: u32,
    /// Visible height in pixels.
    pub height: u32,
    /// Pixel format, [`SURFACE_FORMAT_XRGB8888`].
    pub format: u32,
    /// Bytes per user pixel (four).
    pub bytes_per_pixel: u32,
    /// Largest pixel count one present call accepts.
    pub max_present_pixels: u32,
    /// Reserved, zero.
    pub reserved: [u32; 3],
}

/// Byte length of [`SurfacePresent`].
pub const SURFACE_PRESENT_BYTES: u64 = 32;

/// Descriptor passed to [`SYS_SURFACE_PRESENT`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfacePresent {
    /// Left edge of the destination rectangle.
    pub x: u32,
    /// Top edge of the destination rectangle.
    pub y: u32,
    /// Rectangle width in pixels.
    pub width: u32,
    /// Rectangle height in pixels.
    pub height: u32,
    /// User pointer to `width * height` tightly packed XRGB8888 pixels.
    pub pixels: u64,
    /// Flags, must be zero.
    pub flags: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

/// Byte length of [`KeyEventRecord`].
pub const KEY_EVENT_BYTES: u64 = 8;

/// Byte length of [`PointerEventRecord`].
pub const POINTER_EVENT_BYTES: u64 = 8;

/// Poll flag: a keyboard event is present in [`InputPollResponse`].
pub const INPUT_POLL_KEYBOARD: u32 = 1 << 0;
/// Poll flag: a pointer event is present in [`InputPollResponse`].
pub const INPUT_POLL_POINTER: u32 = 1 << 1;

/// Modifier bit: Shift is held.
pub const MODIFIER_SHIFT: u8 = 1;
/// Modifier bit: Control is held.
pub const MODIFIER_CTRL: u8 = 2;
/// Modifier bit: Alt is held.
pub const MODIFIER_ALT: u8 = 4;
/// Modifier bit: Caps Lock is toggled on.
pub const MODIFIER_CAPS_LOCK: u8 = 8;

/// One ordered keyboard event copied by [`SYS_KEY_READ`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyEventRecord {
    /// Stable key code (`KEY_*` constants).
    pub code: u16,
    /// One for a key press, zero for a release.
    pub pressed: u8,
    /// Modifier snapshot after the key changed state.
    pub modifiers: u8,
    /// Reserved, zero.
    pub reserved: u32,
}

/// One pointer movement, button or wheel event.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerEventRecord {
    /// Horizontal screen-space movement; positive is right.
    pub dx: i16,
    /// Vertical screen-space movement; positive is down.
    pub dy: i16,
    /// Current button state (`POINTER_BUTTON_*`).
    pub buttons: u8,
    /// Signed vertical wheel delta.
    pub wheel: i8,
    /// Reserved, zero.
    pub reserved: u16,
}

/// Left mouse button bit in [`PointerEventRecord::buttons`].
pub const POINTER_BUTTON_LEFT: u8 = 1 << 0;
/// Right mouse button bit in [`PointerEventRecord::buttons`].
pub const POINTER_BUTTON_RIGHT: u8 = 1 << 1;
/// Middle mouse button bit in [`PointerEventRecord::buttons`].
pub const POINTER_BUTTON_MIDDLE: u8 = 1 << 2;

/// Byte length of [`SystemInfo`].
pub const SYSTEM_INFO_BYTES: u64 = 160;

/// Read-only system identity copied by [`SYS_SYSTEM_INFO`].
///
/// All text fields are fixed-size, NUL-padded ASCII. They contain compiled
/// identity strings, not pointers.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemInfo {
    /// Syscall ABI version, [`VERSION_VALUE`].
    pub abi_version: u32,
    /// Reserved, zero.
    pub reserved0: u32,
    /// Kernel name, for example `NOVA OS`.
    pub kernel_name: [u8; 32],
    /// OS release, for example `0.1`.
    pub os_release: [u8; 16],
    /// Kernel package version, for example `0.0.1`.
    pub kernel_version: [u8; 16],
    /// CPU architecture, for example `x86-64`.
    pub architecture: [u8; 16],
    /// Development stage, for example `Early Development`.
    pub stage: [u8; 32],
    /// Bootloader identity, for example `Limine`.
    pub bootloader: [u8; 16],
    /// Firmware identity, for example `UEFI`.
    pub firmware: [u8; 16],
    /// Reserved, zero.
    pub reserved1: [u32; 2],
}

/// Byte length of [`MemoryInfo`].
pub const MEMORY_INFO_BYTES: u64 = 104;

/// Availability bit: frame allocator statistics are present.
pub const MEMORY_FLAG_FRAMES: u32 = 1;

/// Availability bit: heap statistics are present.
pub const MEMORY_FLAG_HEAP: u32 = 2;

/// Read-only aggregate memory statistics copied by [`SYS_MEMORY_INFO`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryInfo {
    /// Availability flags, a bitmask of `MEMORY_FLAG_*`.
    pub flags: u32,
    /// Reserved, zero.
    pub reserved0: u32,
    /// Total managed physical frames.
    pub total_frames: u64,
    /// Allocated physical frames.
    pub allocated_frames: u64,
    /// Available physical frames.
    pub available_frames: u64,
    /// Managed physical memory region count.
    pub region_count: u64,
    /// Bytes per physical frame.
    pub page_size_bytes: u64,
    /// Total managed physical bytes.
    pub total_bytes: u64,
    /// Allocated physical bytes.
    pub allocated_bytes: u64,
    /// Available physical bytes.
    pub available_bytes: u64,
    /// Total kernel heap bytes.
    pub heap_total_bytes: u64,
    /// Used kernel heap bytes.
    pub heap_used_bytes: u64,
    /// Free kernel heap bytes.
    pub heap_free_bytes: u64,
    /// Reserved, zero.
    pub reserved1: u64,
}

/// Byte length of one [`ProcessInfo`] record.
pub const PROCESS_INFO_BYTES: u64 = 40;

/// Maximum number of process records in one [`ProcessSnapshot`].
pub const MAX_PROCESS_SNAPSHOT: usize = 4;

/// Stable process state code: empty slot, not included in snapshots.
pub const PROCESS_STATE_EMPTY: u32 = 0;
/// Stable process state code: record created but image not ready.
pub const PROCESS_STATE_CREATED: u32 = 1;
/// Stable process state code: image loaded and schedulable.
pub const PROCESS_STATE_READY: u32 = 2;
/// Stable process state code: scheduler selected the process.
pub const PROCESS_STATE_RUNNING: u32 = 3;
/// Stable process state code: process called exit.
pub const PROCESS_STATE_EXITED: u32 = 4;
/// Stable process state code: process faulted and was terminated.
pub const PROCESS_STATE_FAULTED: u32 = 5;

/// One bounded process record copied inside [`ProcessSnapshot`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessInfo {
    /// Process identifier.
    pub pid: u64,
    /// Parent process identifier, or zero for a root process.
    pub parent_pid: u64,
    /// Exit code or fault status; zero when not exited or faulted.
    pub exit_code: u64,
    /// Fault vector for a faulted process, otherwise zero.
    pub fault_vector: u64,
    /// Stable state code (`PROCESS_STATE_*`).
    pub state: u32,
    /// Scheduler task identifier, or zero when no task is attached.
    pub task_id: u32,
}

/// Byte length of [`ProcessSnapshot`].
pub const PROCESS_SNAPSHOT_BYTES: u64 = 176;

/// Bounded snapshot of live process records copied by [`SYS_PROCESS_INFO`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessSnapshot {
    /// Number of valid entries in [`Self::processes`].
    pub count: u32,
    /// Snapshot capacity, equal to [`MAX_PROCESS_SNAPSHOT`].
    pub capacity: u32,
    /// Reserved, zero.
    pub reserved: u64,
    /// Process records; entries after `count` are zero.
    pub processes: [ProcessInfo; MAX_PROCESS_SNAPSHOT],
}

/// Byte length of [`UptimeInfo`].
pub const UPTIME_INFO_BYTES: u64 = 40;

/// Monotonic elapsed-time record copied by [`SYS_UPTIME_INFO`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UptimeInfo {
    /// One when a reliable time source is available, zero otherwise.
    pub available: u32,
    /// Reserved, zero.
    pub reserved0: u32,
    /// Whole elapsed seconds.
    pub seconds: u64,
    /// Remaining elapsed milliseconds within the current second (0..999).
    pub subsecond_millis: u32,
    /// Reserved, zero.
    pub reserved1: u32,
    /// Calibrated timestamp-counter frequency in Hz, or zero when unavailable.
    pub tsc_hz: u64,
    /// Reserved, zero.
    pub reserved2: u64,
}

/// Key codes for the keyboard ABI. Letters are 1..=26, digits 0..=9 are
/// 32..=41 and named keys follow contiguously.
pub mod key {
    pub const A: u16 = 1;
    pub const Z: u16 = 26;
    pub const DIGIT0: u16 = 32;
    pub const DIGIT9: u16 = 41;
    pub const ENTER: u16 = 48;
    pub const ESCAPE: u16 = 49;
    pub const BACKSPACE: u16 = 50;
    pub const TAB: u16 = 51;
    pub const SPACE: u16 = 52;
    pub const SHIFT_LEFT: u16 = 53;
    pub const SHIFT_RIGHT: u16 = 54;
    pub const CONTROL_LEFT: u16 = 55;
    pub const CONTROL_RIGHT: u16 = 56;
    pub const ALT_LEFT: u16 = 57;
    pub const ALT_RIGHT: u16 = 58;
    pub const CAPS_LOCK: u16 = 59;
    pub const ARROW_UP: u16 = 60;
    pub const ARROW_DOWN: u16 = 61;
    pub const ARROW_LEFT: u16 = 62;
    pub const ARROW_RIGHT: u16 = 63;
    pub const HOME: u16 = 64;
    pub const END: u16 = 65;
    pub const DELETE: u16 = 66;
    pub const PAUSE: u16 = 67;
    pub const F1: u16 = 68;
    pub const F12: u16 = 79;
    pub const MINUS: u16 = 80;
    pub const EQUAL: u16 = 81;
    pub const LEFT_BRACKET: u16 = 82;
    pub const RIGHT_BRACKET: u16 = 83;
    pub const BACKSLASH: u16 = 84;
    pub const SEMICOLON: u16 = 85;
    pub const APOSTROPHE: u16 = 86;
    pub const GRAVE: u16 = 87;
    pub const COMMA: u16 = 88;
    pub const PERIOD: u16 = 89;
    pub const SLASH: u16 = 90;
    pub const OTHER_BASE: u16 = 0x00f0;
    pub const OTHER_EXTENDED: u16 = 0x00f1;
    /// Kernel-generated focus notification for Ctrl+Alt+T.
    pub const SHORTCUT_FOCUS_TERMINAL: u16 = 0x0100;
    /// Kernel-generated close notification for Ctrl+Alt+Q.
    pub const SHORTCUT_CLOSE_TERMINAL: u16 = 0x0101;
    /// Application-launch shortcuts use ordinary key events with Ctrl+Alt
    /// modifiers: W opens the two-window test, F Files, S Settings, M System
    /// Monitor, P Package Manager and H Help.
    pub const SHORTCUT_WINDOW_TEST: u16 = 23; // W
    pub const SHORTCUT_FILES: u16 = 6; // F
    pub const SHORTCUT_SETTINGS: u16 = 19; // S
    pub const SHORTCUT_SYSTEM_MONITOR: u16 = 13; // M
    pub const SHORTCUT_PACKAGE_MANAGER: u16 = 16; // P
    pub const SHORTCUT_HELP: u16 = 8; // H
}

// ============================================================
// ABI 0x0410 ADDITIVE CAPABILITY, IPC AND STORAGE EXTENSION
// ============================================================
//
// Calls 17 and above use four arguments `(req_ptr, req_len, resp_ptr,
// resp_len)`. The fourth argument is passed in `r10`. Every new call writes a
// versioned response record and returns zero from `rax` whenever that record
// was written, even when `ResponseHeader::status` reports an error. The legacy
// top-five `u64` error values remain reserved for syscall-level failures such
// as a malformed record length, an invalid user pointer or a wrong caller
// state. This keeps detailed handle/IPC errors separate from the legacy error
// range, so high process exit statuses and fault statuses can never collide
// with a new response status.

/// Close one per-process handle.
pub const SYS_HANDLE_CLOSE: u64 = 17;
/// Query the type and rights of one per-process handle.
pub const SYS_HANDLE_INFO: u64 = 18;
/// Create a synchronous IPC endpoint and install a handle for it.
pub const SYS_ENDPOINT_CREATE: u64 = 19;
/// Send one bounded one-way message to an endpoint.
pub const SYS_IPC_SEND: u64 = 20;
/// Receive one bounded message from an endpoint.
pub const SYS_IPC_RECEIVE: u64 = 21;
/// Reply once to a pending call through a one-shot reply handle.
pub const SYS_IPC_REPLY: u64 = 22;
/// Cancel a pending call through its one-shot reply handle.
pub const SYS_IPC_CANCEL: u64 = 23;
/// Query the read-only block-device geometry through a block capability.
pub const SYS_BLOCK_INFO: u64 = 24;
/// Read bounded blocks through a read-only block capability.
pub const SYS_BLOCK_READ: u64 = 25;
/// Start one kernel-registered trusted service through a control capability.
pub const SYS_SERVICE_START: u64 = 26;
/// Send one synchronous call request and block for its one-shot reply.
pub const SYS_IPC_CALL: u64 = 27;
/// Poll queued keyboard and pointer events without blocking.
pub const SYS_INPUT_POLL: u64 = 28;
/// Query read-only keyboard and pointer hardware readiness.
pub const SYS_INPUT_STATUS: u64 = 29;
/// Create and map one bounded graphics shared surface.
pub const SYS_SHARED_SURFACE_CREATE: u64 = 30;
/// Query bounded graphics shared-surface geometry.
pub const SYS_SHARED_SURFACE_INFO: u64 = 31;
/// Map a graphics shared-surface handle into the caller address space.
pub const SYS_SHARED_SURFACE_MAP: u64 = 32;
/// Unmap a graphics shared surface from the caller address space.
pub const SYS_SHARED_SURFACE_UNMAP: u64 = 33;
/// Write bounded blocks through a writable block capability.
pub const SYS_BLOCK_WRITE: u64 = 34;
/// Flush the block device write cache.
pub const SYS_BLOCK_FLUSH: u64 = 35;
/// Query or request ACPI system power actions.
pub const SYS_POWER: u64 = 36;
/// Verify and load a signed `.nexe` container from user memory.
pub const SYS_NEXE_SPAWN: u64 = 37;
/// Query the kernel audio device capability.
pub const SYS_AUDIO_INFO: u64 = 38;
/// Submit bounded PCM16 playback bytes to the kernel audio device.
pub const SYS_AUDIO_WRITE: u64 = 39;
/// Query the kernel network device capability.
pub const SYS_NET_INFO: u64 = 40;
/// Transmit one bounded Ethernet frame.
pub const SYS_NET_TX: u64 = 41;
/// Receive one bounded Ethernet frame without blocking.
pub const SYS_NET_RX: u64 = 42;
/// Report bounded PCI/device inventory and driver states.
pub const SYS_DEVICE_LIST: u64 = 43;
/// Nonblocking direct-child exit check and reap.
pub const SYS_WAIT_TRY: u64 = 44;
/// Query size of an embedded system asset.
pub const SYS_ASSET_INFO: u64 = 45;
/// Read bounded bytes of an embedded system asset.
pub const SYS_ASSET_READ: u64 = 46;
/// Fill a bounded user buffer from hardware randomness (fail closed).
pub const SYS_RANDOM: u64 = 47;
/// Receive one message together with the kernel-captured sender identity.
///
/// Additive after ABI 0x0410. The request and response records are
/// [`IpcReceiveRequest`] and [`IpcReceiveIdentityResponse`]. `SYS_IPC_RECEIVE`
/// (21) keeps its original 64-byte response and behavior.
pub const SYS_IPC_RECEIVE_IDENTITY: u64 = 48;
/// Bind a verified local account identity to one live process instance.
///
/// Requires an `IdentityAuthority` capability. The kernel owns the process
/// instance token and the monotonic session generation; the caller cannot
/// raise a process to `System` or overwrite another process's `System`
/// principal.
pub const SYS_IDENTITY_BIND: u64 = 49;
/// Copy the calling process's kernel-managed identity record.
///
/// Read-only self query. Any active ring-3 process may call it; it never
/// exposes another process's identity and can never supply or alter fields.
pub const SYS_IDENTITY_INFO: u64 = 50;
/// Check whether a process instance token is still the live principal owner.
///
/// System service callers only. The response reports liveness for one known
/// PID and instance token without exposing identity fields; a dead, exited or
/// reused process instance returns `STATUS_STALE_IDENTITY`.
pub const SYS_IDENTITY_VERIFY: u64 = 51;

/// Startup chime canonical WAV asset identifier.
pub const ASSET_ID_STARTUP_CHIME: u32 = 1;
/// Maximum bytes read from an embedded asset in one call.
pub const MAX_ASSET_READ_BYTES: usize = 4096;
/// Maximum bytes requested from `SYS_RANDOM`.
pub const MAX_RANDOM_BYTES: usize = 256;
/// Maximum Ethernet frame bytes accepted by the kernel transport.
pub const MAX_NET_FRAME_BYTES: usize = 2048;
/// Maximum audio PCM chunk bytes accepted in one write.
pub const MAX_AUDIO_CHUNK_BYTES: usize = 4096;
/// Maximum devices returned by `SYS_DEVICE_LIST`.
pub const MAX_DEVICE_RECORDS: usize = 24;

/// Version stored in the header of every new request and response record.
pub const ABI_RECORD_VERSION: u32 = 1;

/// Status code for a successful new response record.
pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARGUMENT: i32 = 1;
pub const STATUS_FAULT: i32 = 2;
pub const STATUS_PERMISSION: i32 = 3;
pub const STATUS_STATE: i32 = 4;
pub const STATUS_INVALID_HANDLE: i32 = 5;
pub const STATUS_STALE_HANDLE: i32 = 6;
pub const STATUS_WRONG_TYPE: i32 = 7;
pub const STATUS_INSUFFICIENT_RIGHTS: i32 = 8;
pub const STATUS_TABLE_FULL: i32 = 9;
pub const STATUS_NOT_TRANSFERABLE: i32 = 10;
pub const STATUS_INVALID_RIGHTS: i32 = 11;
pub const STATUS_TIMEOUT: i32 = 12;
pub const STATUS_CANCELED: i32 = 13;
pub const STATUS_PEER_DEAD: i32 = 14;
pub const STATUS_BUSY: i32 = 15;
pub const STATUS_NOT_FOUND: i32 = 16;
pub const STATUS_NOT_SUPPORTED: i32 = 17;
pub const STATUS_IO: i32 = 18;
pub const STATUS_END_OF_FILE: i32 = 19;
pub const STATUS_NOT_DIRECTORY: i32 = 20;
pub const STATUS_IS_DIRECTORY: i32 = 21;
pub const STATUS_NAME_TOO_LONG: i32 = 22;
pub const STATUS_NO_DEVICE: i32 = 23;
pub const STATUS_PATH_INVALID: i32 = 24;
/// A directory continuation token was already used, was replaced by a newer
/// page, or does not belong to the supplied directory handle.
pub const STATUS_STALE_CONTINUATION: i32 = 25;
/// The supplied process instance or session generation no longer matches the
/// live process record (stale identity reference after exit, rebind or reuse).
pub const STATUS_STALE_IDENTITY: i32 = 26;

/// Object type codes reported by [`HandleInfoResponse`].
pub const OBJECT_TYPE_ENDPOINT: u32 = 1;
pub const OBJECT_TYPE_REPLY: u32 = 2;
pub const OBJECT_TYPE_BLOCK_DEVICE: u32 = 3;
pub const OBJECT_TYPE_SERVICE_CONTROL: u32 = 4;
pub const OBJECT_TYPE_SHARED_SURFACE: u32 = 5;
pub const OBJECT_TYPE_AUDIO_DEVICE: u32 = 6;
pub const OBJECT_TYPE_NETWORK_DEVICE: u32 = 7;
pub const OBJECT_TYPE_IDENTITY_AUTHORITY: u32 = 8;

/// Capability rights bits. These match `nova-security` exactly.
pub const RIGHT_SEND: u32 = 1 << 0;
pub const RIGHT_RECEIVE: u32 = 1 << 1;
pub const RIGHT_CALL: u32 = 1 << 2;
pub const RIGHT_REPLY: u32 = 1 << 3;
pub const RIGHT_TRANSFER: u32 = 1 << 4;
pub const RIGHT_BLOCK_READ: u32 = 1 << 5;
pub const RIGHT_SERVICE_START: u32 = 1 << 6;
pub const RIGHT_BLOCK_INFO: u32 = 1 << 7;
pub const RIGHT_SURFACE_MAP: u32 = 1 << 8;
pub const RIGHT_SURFACE_READ: u32 = 1 << 9;
pub const RIGHT_SURFACE_WRITE: u32 = 1 << 10;
pub const RIGHT_BLOCK_WRITE: u32 = 1 << 11;
pub const RIGHT_AUDIO_CONTROL: u32 = 1 << 12;
pub const RIGHT_NETWORK_CONTROL: u32 = 1 << 13;
pub const RIGHT_IDENTITY_BIND: u32 = 1 << 14;

/// Largest bounded IPC payload copied between two address spaces.
///
/// Raised from 512 to 8192 bytes for the approved 4 KiB file-transfer
/// records and bounded service records. Ordinary IPC remains synchronous,
/// copy-through and bounded by this constant.
pub const MAX_IPC_PAYLOAD_BYTES: usize = 8192;
/// Largest number of handle-transfer descriptors in one send or call.
pub const MAX_TRANSFER_HANDLES: usize = 4;
/// Largest block-read request accepted by one block syscall.
pub const MAX_BLOCK_READ_BYTES: usize = 4096;
/// Largest block write accepted by one block syscall.
pub const MAX_BLOCK_WRITE_BYTES: usize = 4096;
/// Largest complete `.nexe` container accepted by `SYS_NEXE_SPAWN`.
pub const MAX_NEXE_CONTAINER_BYTES: usize = 512 * 1024;
/// Shared-surface mapping flags.
pub const SHARED_SURFACE_MAP_WRITABLE: u32 = 1;
/// Maximum shared-surface dimensions accepted by the kernel.
pub const SHARED_SURFACE_MAX_WIDTH: u32 = 1280;
pub const SHARED_SURFACE_MAX_HEIGHT: u32 = 768;
pub const SHARED_SURFACE_MIN_WIDTH: u32 = 64;
pub const SHARED_SURFACE_MIN_HEIGHT: u32 = 48;
/// Power actions accepted by `SYS_POWER`.
pub const POWER_ACTION_QUERY: u32 = 0;
pub const POWER_ACTION_SHUTDOWN: u32 = 1;
pub const POWER_ACTION_RESTART: u32 = 2;
/// Power capability flags returned in `PowerResponse`.
pub const POWER_FLAG_SHUTDOWN_SUPPORTED: u32 = 1 << 0;
pub const POWER_FLAG_RESTART_SUPPORTED: u32 = 1 << 1;
/// `.nexe` purpose selectors for `SYS_NEXE_SPAWN`.
pub const NEXE_PURPOSE_SYSTEM: u32 = 1;
pub const NEXE_PURPOSE_APP: u32 = 2;
/// Largest service path accepted in one fixed record.
pub const MAX_SERVICE_PATH_BYTES: usize = 128;
/// Maximum discovered FAT volumes in one storage reply.
pub const MAX_STORAGE_VOLUMES: usize = 5;

/// Kernel-registered trusted service identifiers for [`SYS_SERVICE_START`].
pub const SERVICE_ID_STORAGE: u32 = 1;
pub const SERVICE_ID_TERMINAL: u32 = 2;
pub const SERVICE_ID_STORAGE_PROBE: u32 = 3;
pub const SERVICE_ID_STARTUP: u32 = 4;
pub const SERVICE_ID_SESSION: u32 = 5;
pub const SERVICE_ID_DISPLAY: u32 = 6;
pub const SERVICE_ID_DEVICE_MANAGER: u32 = 7;
pub const SERVICE_ID_NETWORK: u32 = 8;
pub const SERVICE_ID_AUDIO: u32 = 9;
pub const SERVICE_ID_SETTINGS: u32 = 10;
pub const SERVICE_ID_ACCOUNTS: u32 = 11;
pub const SERVICE_ID_SECURITY: u32 = 12;
pub const SERVICE_ID_PACKAGE: u32 = 13;
pub const SERVICE_ID_UPDATE: u32 = 14;
pub const SERVICE_ID_RECOVERY: u32 = 15;
pub const SERVICE_ID_ACCESSIBILITY: u32 = 16;
pub const SERVICE_ID_INSTALLER: u32 = 17;
pub const SERVICE_ID_SETUP: u32 = 18;
pub const SERVICE_ID_SERVICE_MANAGER: u32 = 19;
pub const SERVICE_ID_FILES: u32 = 20;
pub const SERVICE_ID_SYSTEM_MONITOR: u32 = 21;
pub const SERVICE_ID_PACKAGE_MANAGER: u32 = 22;
pub const SERVICE_ID_HELP: u32 = 23;
pub const SERVICE_ID_WINDOW_TEST: u32 = 24;
/// Settings application (distinct from the settings service).
pub const SERVICE_ID_SETTINGS_APP: u32 = 25;
/// Trusted runtime logging service (owner-approved application log sink).
pub const SERVICE_ID_LOGGING: u32 = 26;

/// Kernel-granted block-device object identifier.
pub const BLOCK_DEVICE_ATA: u32 = 1;

/// Storage filesystem codes.
pub const STORAGE_FS_UNKNOWN: u32 = 0;
pub const STORAGE_FS_FAT12: u32 = 1;
pub const STORAGE_FS_FAT16: u32 = 2;
pub const STORAGE_FS_FAT32: u32 = 3;

/// Fixed header at the start of every new request record.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecordHeader {
    /// Record format version, [`ABI_RECORD_VERSION`].
    pub version: u32,
    /// Total record length in bytes.
    pub length: u32,
}

impl RecordHeader {
    /// Builds a header for a record of exactly `length` bytes.
    pub const fn new(length: u32) -> Self {
        Self {
            version: ABI_RECORD_VERSION,
            length,
        }
    }
}

/// Fixed header at the start of every new response record.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResponseHeader {
    /// Record format version, [`ABI_RECORD_VERSION`].
    pub version: u32,
    /// Detailed status, one of `STATUS_*`.
    pub status: i32,
}

impl ResponseHeader {
    /// Builds a response header carrying one `STATUS_*` value.
    pub const fn new(status: i32) -> Self {
        Self {
            version: ABI_RECORD_VERSION,
            status,
        }
    }
}

/// Handle-close request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandleCloseRequest {
    pub header: RecordHeader,
    pub handle: u64,
    pub reserved: u64,
}

/// Handle-close response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandleCloseResponse {
    pub header: ResponseHeader,
}

/// Handle-information request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandleInfoRequest {
    pub header: RecordHeader,
    pub handle: u64,
}

/// Handle-information response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandleInfoResponse {
    pub header: ResponseHeader,
    pub object_type: u32,
    pub rights: u32,
    pub object_id: u32,
    pub reserved: u32,
}

/// Endpoint-create request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EndpointCreateRequest {
    pub header: RecordHeader,
    pub flags: u32,
    pub reserved: u32,
}

/// Endpoint-create response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EndpointCreateResponse {
    pub header: ResponseHeader,
    pub endpoint_handle: u64,
}

/// One handle-transfer descriptor carried by send or call.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandleTransfer {
    /// Source handle in the sender's handle table.
    pub handle: u64,
    /// Requested rights; must be a non-empty subset of the source rights.
    pub rights: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

/// One-way send request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcSendRequest {
    pub header: RecordHeader,
    pub flags: u32,
    pub handle_count: u32,
    pub endpoint_handle: u64,
    pub payload_ptr: u64,
    pub payload_len: u32,
    pub reserved: u32,
    pub timeout_ticks: u64,
    pub transfers: [HandleTransfer; MAX_TRANSFER_HANDLES],
}

/// One-way send response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcSendResponse {
    pub header: ResponseHeader,
    pub bytes_transferred: u32,
    pub reserved: u32,
}

/// Synchronous call request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcCallRequest {
    pub header: RecordHeader,
    pub flags: u32,
    pub handle_count: u32,
    pub endpoint_handle: u64,
    pub payload_ptr: u64,
    pub payload_len: u32,
    pub reserved: u32,
    pub timeout_ticks: u64,
    pub transfers: [HandleTransfer; MAX_TRANSFER_HANDLES],
    pub reply_ptr: u64,
    pub reply_capacity: u32,
    pub reserved2: u32,
}

/// Synchronous call response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcCallResponse {
    pub header: ResponseHeader,
    pub reply_len: u32,
    pub reserved: u32,
}

/// Receive request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcReceiveRequest {
    pub header: RecordHeader,
    pub flags: u32,
    pub reserved: u32,
    pub endpoint_handle: u64,
    pub payload_ptr: u64,
    pub payload_len: u32,
    pub reserved2: u32,
    pub timeout_ticks: u64,
}

/// Receive response. Transferred handles are installed in the receiver and
/// their new handle values are returned here.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcReceiveResponse {
    pub header: ResponseHeader,
    pub reply_handle: u64,
    pub sender_pid: u64,
    pub payload_len: u32,
    pub handle_count: u32,
    pub installed_handles: [u64; MAX_TRANSFER_HANDLES],
}

/// Version stored in [`CallerIdentity::abi_version`].
///
/// The identity record is versioned independently from the additive syscall
/// ABI. A future incompatible identity layout must use a new version value;
/// services reject any other version instead of guessing field meanings.
pub const CALLER_IDENTITY_ABI_VERSION: u32 = 1;
/// Exact fixed width of [`CallerIdentity`] in bytes.
pub const CALLER_IDENTITY_BYTES: u64 = 72;
/// Principal kind: no authenticated authority (default for untrusted spawns).
pub const PRINCIPAL_KIND_UNAUTHENTICATED: u32 = 0;
/// Principal kind: kernel-trusted system service principal.
pub const PRINCIPAL_KIND_SYSTEM: u32 = 1;
/// Principal kind: local account principal bound through `SYS_IDENTITY_BIND`.
pub const PRINCIPAL_KIND_USER: u32 = 2;
/// Role code: no role (only valid for an unauthenticated principal).
pub const PRINCIPAL_ROLE_NONE: u32 = 0;
/// Role code: standard local user.
pub const PRINCIPAL_ROLE_STANDARD: u32 = 1;
/// Role code: local administrator (still needs explicit data grants).
pub const PRINCIPAL_ROLE_ADMINISTRATOR: u32 = 2;
/// Role code: trusted system service.
pub const PRINCIPAL_ROLE_SERVICE: u32 = 3;

/// Kernel-captured identity of the sender of one IPC message.
///
/// The record is fixed-width, little-endian, `repr(C)`, with no implicit
/// padding and no pointers. Reserved fields must be zero. The kernel fills
/// every field from the live process record; a sender cannot supply, change
/// or forge any field in its message.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallerIdentity {
    /// Record layout version, [`CALLER_IDENTITY_ABI_VERSION`].
    pub abi_version: u32,
    /// Record width in bytes, [`CALLER_IDENTITY_BYTES`].
    pub size: u32,
    /// Principal kind (`PRINCIPAL_KIND_*`).
    pub principal_kind: u32,
    /// Role code (`PRINCIPAL_ROLE_*`), consistent with `principal_kind`.
    pub role: u32,
    /// Sending process identifier at capture time.
    pub sender_pid: u64,
    /// Non-reusable process instance token assigned at process creation.
    pub sender_instance: u64,
    /// Local account identifier, or zero for non-user principals.
    pub account_id: u32,
    /// Local user identifier, or zero for non-user principals.
    pub uid: u32,
    /// Primary group identifier, or zero for non-user principals.
    pub gid: u32,
    /// Account session identifier, or zero for non-user principals.
    pub session_id: u32,
    /// Kernel-assigned monotonic session security generation; changes on bind.
    pub session_generation: u64,
    /// Reserved, must be zero.
    pub reserved0: u64,
    /// Reserved, must be zero.
    pub reserved1: u64,
}

/// Reason a [`CallerIdentity`] record failed structural validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallerIdentityError {
    /// `abi_version` is not [`CALLER_IDENTITY_ABI_VERSION`].
    UnsupportedVersion,
    /// `size` does not equal [`CALLER_IDENTITY_BYTES`].
    InvalidSize,
    /// A reserved field is non-zero.
    ReservedNonZero,
    /// `principal_kind` is unknown.
    InvalidKind,
    /// `role` is not valid for `principal_kind`.
    InvalidRole,
    /// A field required for the kind is zero or a non-user field is set.
    InvalidFields,
}

impl CallerIdentity {
    /// Zero placeholder; not valid because all identifiers are zero.
    pub const EMPTY: Self = Self {
        abi_version: CALLER_IDENTITY_ABI_VERSION,
        size: CALLER_IDENTITY_BYTES as u32,
        principal_kind: PRINCIPAL_KIND_UNAUTHENTICATED,
        role: PRINCIPAL_ROLE_NONE,
        sender_pid: 0,
        sender_instance: 0,
        account_id: 0,
        uid: 0,
        gid: 0,
        session_id: 0,
        session_generation: 0,
        reserved0: 0,
        reserved1: 0,
    };

    /// Builds an unauthenticated process identity.
    pub const fn unauthenticated(pid: u64, instance: u64) -> Self {
        Self {
            sender_pid: pid,
            sender_instance: instance,
            ..Self::EMPTY
        }
    }

    /// Builds a kernel-trusted system service identity.
    pub const fn system(pid: u64, instance: u64) -> Self {
        Self {
            principal_kind: PRINCIPAL_KIND_SYSTEM,
            role: PRINCIPAL_ROLE_SERVICE,
            sender_pid: pid,
            sender_instance: instance,
            ..Self::EMPTY
        }
    }

    /// Builds a bound local user identity.
    #[allow(clippy::too_many_arguments)]
    pub const fn user(
        pid: u64,
        instance: u64,
        role: u32,
        account_id: u32,
        uid: u32,
        gid: u32,
        session_id: u32,
        session_generation: u64,
    ) -> Self {
        Self {
            principal_kind: PRINCIPAL_KIND_USER,
            role,
            sender_pid: pid,
            sender_instance: instance,
            account_id,
            uid,
            gid,
            session_id,
            session_generation,
            ..Self::EMPTY
        }
    }

    /// Returns true when the record is a valid `System` service principal.
    ///
    /// Invalid, unauthenticated and user records return false. Services use
    /// this helper for defense-in-depth checks on privileged operations.
    pub fn is_system_service(&self) -> bool {
        self.validate().is_ok()
            && self.principal_kind == PRINCIPAL_KIND_SYSTEM
            && self.role == PRINCIPAL_ROLE_SERVICE
    }

    /// Validates the identity record structure, version and invariants.
    ///
    /// The check is total and allocation-free. Services must reject any
    /// invalid record and must not use partial fields from it.
    pub const fn validate(&self) -> Result<(), CallerIdentityError> {
        if self.abi_version != CALLER_IDENTITY_ABI_VERSION {
            return Err(CallerIdentityError::UnsupportedVersion);
        }
        if self.size != CALLER_IDENTITY_BYTES as u32 {
            return Err(CallerIdentityError::InvalidSize);
        }
        if self.reserved0 != 0 || self.reserved1 != 0 {
            return Err(CallerIdentityError::ReservedNonZero);
        }
        if self.sender_pid == 0 || self.sender_instance == 0 {
            return Err(CallerIdentityError::InvalidFields);
        }
        match self.principal_kind {
            PRINCIPAL_KIND_UNAUTHENTICATED => {
                if self.role != PRINCIPAL_ROLE_NONE
                    || self.account_id != 0
                    || self.uid != 0
                    || self.gid != 0
                    || self.session_id != 0
                    || self.session_generation != 0
                {
                    return Err(CallerIdentityError::InvalidFields);
                }
            }
            PRINCIPAL_KIND_SYSTEM => {
                if self.role != PRINCIPAL_ROLE_SERVICE
                    || self.account_id != 0
                    || self.uid != 0
                    || self.gid != 0
                    || self.session_id != 0
                    || self.session_generation != 0
                {
                    return Err(CallerIdentityError::InvalidFields);
                }
            }
            PRINCIPAL_KIND_USER => {
                if self.role != PRINCIPAL_ROLE_STANDARD && self.role != PRINCIPAL_ROLE_ADMINISTRATOR
                {
                    return Err(CallerIdentityError::InvalidRole);
                }
                if self.account_id == 0
                    || self.uid == 0
                    || self.gid == 0
                    || self.session_id == 0
                    || self.session_generation == 0
                {
                    return Err(CallerIdentityError::InvalidFields);
                }
            }
            _ => return Err(CallerIdentityError::InvalidKind),
        }
        Ok(())
    }
}

/// Receive response that appends the kernel-captured sender identity.
///
/// The first 64 bytes are exactly [`IpcReceiveResponse`]; the trailing 72
/// bytes are [`CallerIdentity`] captured atomically with the message.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcReceiveIdentityResponse {
    /// Original receive response prefix.
    pub response: IpcReceiveResponse,
    /// Sender identity resolved at delivery time from the live principal
    /// table, so a principal revoked, rebound or lowered while the message was
    /// queued is reported with its current fields.
    pub identity: CallerIdentity,
}

/// Identity-bind request. Reserved fields must be zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityBindRequest {
    /// Record header with the fixed request size.
    pub header: RecordHeader,
    /// Caller's `IdentityAuthority` capability handle.
    pub authority_handle: u64,
    /// Target process identifier.
    pub target_pid: u64,
    /// Target process instance token previously observed by the authority.
    pub target_instance: u64,
    /// Requested user role (`PRINCIPAL_ROLE_STANDARD` or `ADMINISTRATOR`).
    pub target_role: u32,
    /// Reserved, must be zero.
    pub reserved0: u32,
    /// Local account identifier, non-zero.
    pub account_id: u32,
    /// Local user identifier, non-zero.
    pub uid: u32,
    /// Primary group identifier, non-zero.
    pub gid: u32,
    /// Account session identifier, non-zero.
    pub session_id: u32,
    /// Reserved, must be zero.
    pub reserved1: u64,
    /// Reserved, must be zero.
    pub reserved2: u64,
}

/// Identity-bind response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityBindResponse {
    /// Response header with detailed status.
    pub header: ResponseHeader,
    /// Kernel-assigned session generation for the new principal.
    pub session_generation: u64,
    /// Reserved, zero.
    pub reserved: u64,
}

/// Self identity query request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityInfoRequest {
    /// Record header with the fixed request size.
    pub header: RecordHeader,
}

/// Self identity query response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityInfoResponse {
    /// Response header with detailed status.
    pub header: ResponseHeader,
    /// Kernel-managed identity of the calling process.
    pub identity: CallerIdentity,
}

/// Instance liveness verification request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityVerifyRequest {
    /// Record header with the fixed request size.
    pub header: RecordHeader,
    /// Target process identifier.
    pub target_pid: u64,
    /// Previously observed target process instance token.
    pub target_instance: u64,
}

/// Instance liveness verification response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityVerifyResponse {
    /// Response header with detailed status.
    pub header: ResponseHeader,
    /// One when the same live process instance still holds a principal.
    pub live: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// One-shot reply request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcReplyRequest {
    pub header: RecordHeader,
    pub flags: u32,
    pub reserved: u32,
    pub reply_handle: u64,
    pub payload_ptr: u64,
    pub payload_len: u32,
    pub reserved2: u32,
}

/// One-shot reply response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcReplyResponse {
    pub header: ResponseHeader,
    pub delivered: u32,
    pub reserved: u32,
}

/// Cancel a pending call through its one-shot reply handle.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcCancelRequest {
    pub header: RecordHeader,
    pub reserved: u32,
    pub flags: u32,
    pub reply_handle: u64,
}

/// Cancellation response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpcCancelResponse {
    pub header: ResponseHeader,
}

/// Block-device geometry request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockInfoRequest {
    pub header: RecordHeader,
}

/// Block-device geometry response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockInfoResponse {
    pub header: ResponseHeader,
    pub block_size: u32,
    pub read_only: u32,
    pub block_count: u64,
    pub max_transfer_blocks: u32,
    pub reserved: u32,
}

/// Bounded block-read request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockReadRequest {
    pub header: RecordHeader,
    pub block_device_handle: u64,
    pub lba: u64,
    pub count: u32,
    pub buffer_len: u32,
    pub buffer_ptr: u64,
}

/// Block-read response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockReadResponse {
    pub header: ResponseHeader,
    pub reserved: u32,
}

/// Trusted-service start request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceStartRequest {
    pub header: RecordHeader,
    pub service_id: u32,
    pub flags: u32,
    pub control_handle: u64,
    pub arg_handle: u64,
    pub reserved: u64,
}

/// Trusted-service start response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceStartResponse {
    pub header: ResponseHeader,
    pub pid: u64,
    pub endpoint_handle: u64,
}

/// Shared-surface create request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceCreateRequest {
    pub header: RecordHeader,
    pub width: u32,
    pub height: u32,
    pub flags: u32,
    pub reserved: u32,
}

/// Byte length of [`SharedSurfaceCreateRequest`].
pub const SHARED_SURFACE_CREATE_REQUEST_BYTES: u64 = 24;

/// Shared-surface create response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceCreateResponse {
    pub header: ResponseHeader,
    pub handle: u64,
    pub base_address: u64,
    pub byte_len: u32,
    pub stride: u32,
    pub surface_id: u32,
    pub reserved: u32,
}

/// Byte length of [`SharedSurfaceCreateResponse`].
pub const SHARED_SURFACE_CREATE_RESPONSE_BYTES: u64 = 40;

/// Shared-surface info request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceInfoRequest {
    pub header: RecordHeader,
    pub handle: u64,
}

/// Byte length of [`SharedSurfaceInfoRequest`].
pub const SHARED_SURFACE_INFO_REQUEST_BYTES: u64 = 16;

/// Shared-surface info response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceInfoResponse {
    pub header: ResponseHeader,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stride: u32,
    pub byte_len: u32,
    pub surface_id: u32,
}

/// Byte length of [`SharedSurfaceInfoResponse`].
pub const SHARED_SURFACE_INFO_RESPONSE_BYTES: u64 = 32;

/// Shared-surface map request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceMapRequest {
    pub header: RecordHeader,
    pub handle: u64,
    pub flags: u32,
    pub reserved: u32,
}

/// Byte length of [`SharedSurfaceMapRequest`].
pub const SHARED_SURFACE_MAP_REQUEST_BYTES: u64 = 24;

/// Shared-surface map response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceMapResponse {
    pub header: ResponseHeader,
    pub base_address: u64,
    pub byte_len: u32,
    pub reserved: u32,
}

/// Byte length of [`SharedSurfaceMapResponse`].
pub const SHARED_SURFACE_MAP_RESPONSE_BYTES: u64 = 24;

/// Shared-surface unmap request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceUnmapRequest {
    pub header: RecordHeader,
    pub base_address: u64,
    pub byte_len: u32,
    pub reserved: u32,
}

/// Byte length of [`SharedSurfaceUnmapRequest`].
pub const SHARED_SURFACE_UNMAP_REQUEST_BYTES: u64 = 24;

/// Shared-surface unmap response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedSurfaceUnmapResponse {
    pub header: ResponseHeader,
}

/// Byte length of [`SharedSurfaceUnmapResponse`].
pub const SHARED_SURFACE_UNMAP_RESPONSE_BYTES: u64 = 8;

/// Block write request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockWriteRequest {
    pub header: RecordHeader,
    pub block_device_handle: u64,
    pub lba: u64,
    pub count: u32,
    pub buffer_len: u32,
    pub buffer_ptr: u64,
}

/// Byte length of [`BlockWriteRequest`].
pub const BLOCK_WRITE_REQUEST_BYTES: u64 = 40;

/// Block write response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockWriteResponse {
    pub header: ResponseHeader,
    pub reserved: u32,
}

/// Byte length of [`BlockWriteResponse`].
pub const BLOCK_WRITE_RESPONSE_BYTES: u64 = 12;

/// Block flush request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockFlushRequest {
    pub header: RecordHeader,
    pub block_device_handle: u64,
}

/// Byte length of [`BlockFlushRequest`].
pub const BLOCK_FLUSH_REQUEST_BYTES: u64 = 16;

/// Block flush response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockFlushResponse {
    pub header: ResponseHeader,
    pub reserved: u32,
}

/// Byte length of [`BlockFlushResponse`].
pub const BLOCK_FLUSH_RESPONSE_BYTES: u64 = 12;

/// Power request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerRequest {
    pub header: RecordHeader,
    pub action: u32,
    pub flags: u32,
    pub control_handle: u64,
}

/// Byte length of [`PowerRequest`].
pub const POWER_REQUEST_BYTES: u64 = 24;

/// Power response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerResponse {
    pub header: ResponseHeader,
    pub supported_flags: u32,
    pub action: u32,
}

/// Byte length of [`PowerResponse`].
pub const POWER_RESPONSE_BYTES: u64 = 16;

/// Signed `.nexe` spawn request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NexeSpawnRequest {
    pub header: RecordHeader,
    pub container_ptr: u64,
    pub container_len: u32,
    pub purpose: u32,
    pub flags: u32,
    pub reserved: u32,
}

/// Byte length of [`NexeSpawnRequest`].
pub const NEXE_SPAWN_REQUEST_BYTES: u64 = 32;

/// Signed `.nexe` spawn response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NexeSpawnResponse {
    pub header: ResponseHeader,
    pub pid: u64,
}

/// Byte length of [`NexeSpawnResponse`].
pub const NEXE_SPAWN_RESPONSE_BYTES: u64 = 16;

/// Non-blocking input poll request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputPollRequest {
    pub header: RecordHeader,
    pub flags: u32,
    pub reserved: u32,
}

/// Byte length of [`InputPollRequest`].
pub const INPUT_POLL_REQUEST_BYTES: u64 = 16;

/// Non-blocking input poll response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputPollResponse {
    pub header: ResponseHeader,
    /// Bit mask of `INPUT_POLL_*` flags for available events.
    pub flags: u32,
    /// One when the keyboard device is ready.
    pub keyboard_ready: u8,
    /// One when the pointer device is ready.
    pub mouse_ready: u8,
    pub reserved0: u16,
    pub reserved1: u32,
    pub keyboard: KeyEventRecord,
    pub pointer: PointerEventRecord,
}

/// Byte length of [`InputPollResponse`].
pub const INPUT_POLL_RESPONSE_BYTES: u64 = 36;

/// Input status request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputStatusRequest {
    pub header: RecordHeader,
}

/// Byte length of [`InputStatusRequest`].
pub const INPUT_STATUS_REQUEST_BYTES: u64 = 8;

/// Input hardware readiness response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputStatusResponse {
    pub header: ResponseHeader,
    pub keyboard_ready: u8,
    pub mouse_ready: u8,
    pub reserved0: u16,
    pub reserved1: u32,
}

/// Byte length of [`InputStatusResponse`].
pub const INPUT_STATUS_RESPONSE_BYTES: u64 = 16;

/// Handles one syscall and returns its result.
///
/// Process-specific calls are handled by the kernel because they need the live
/// process. This table keeps the pure results in one host-tested place.
pub fn dispatch(number: u64, a: u64, b: u64, _c: u64) -> u64 {
    match number {
        SYS_PING => PING_VALUE,
        SYS_ADD => match a.checked_add(b) {
            Some(sum) if !is_error(sum) => sum,
            _ => ERROR_ARGUMENT,
        },
        SYS_VERSION => VERSION_VALUE,
        // The kernel intercepts exit and the process calls before dispatch.
        SYS_EXIT => 0,
        SYS_GETPID
        | SYS_WRITE
        | SYS_YIELD
        | SYS_SPAWN
        | SYS_WAIT
        | SYS_GETPPID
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
        | SYS_IPC_RECEIVE_IDENTITY
        | SYS_IDENTITY_BIND
        | SYS_IDENTITY_INFO
        | SYS_IDENTITY_VERIFY => ERROR_STATE,
        _ => ERROR_INVALID,
    }
}

/// Audio device request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioInfoRequest {
    pub header: RecordHeader,
    pub device_handle: u64,
}

/// Audio device status response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioInfoResponse {
    pub header: ResponseHeader,
    pub ready: u32,
    pub status_code: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub max_chunk_bytes: u32,
    pub queued_bytes: u32,
    pub reserved: u64,
}

/// Audio PCM write request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioWriteRequest {
    pub header: RecordHeader,
    pub device_handle: u64,
    pub data_ptr: u64,
    pub data_len: u32,
    pub reserved: u32,
}

/// Audio PCM write response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioWriteResponse {
    pub header: ResponseHeader,
    pub bytes_accepted: u32,
    pub reserved: u32,
}

/// Network device status request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetInfoRequest {
    pub header: RecordHeader,
    pub device_handle: u64,
}

/// Network device status response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetInfoResponse {
    pub header: ResponseHeader,
    pub ready: u32,
    pub link_up: u32,
    pub driver: u32,
    pub mtu: u32,
    pub mac: [u8; 6],
    pub reserved: u16,
    pub rx_frames: u64,
    pub tx_frames: u64,
    pub dropped_rx: u64,
    pub dropped_tx: u64,
}

/// Network transmit request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetTxRequest {
    pub header: RecordHeader,
    pub device_handle: u64,
    pub frame_ptr: u64,
    pub frame_len: u32,
    pub reserved: u32,
}

/// Network transmit response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetTxResponse {
    pub header: ResponseHeader,
    pub queued: u32,
    pub reserved: u32,
}

/// Network receive request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetRxRequest {
    pub header: RecordHeader,
    pub device_handle: u64,
    pub buffer_ptr: u64,
    pub capacity: u32,
    pub reserved: u32,
}

/// Network receive response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetRxResponse {
    pub header: ResponseHeader,
    pub frame_len: u32,
    pub reserved: u32,
}

/// One device record in `DeviceListResponse`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceRecord {
    pub kind: u32,
    pub bus: u32,
    pub vendor: u32,
    pub device: u32,
    pub class_code: u32,
    pub state: u32,
    pub driver_id: u32,
    pub reserved: u32,
}

/// Device inventory request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceListRequest {
    pub header: RecordHeader,
}

/// Device inventory response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceListResponse {
    pub header: ResponseHeader,
    pub count: u32,
    pub reserved: u32,
    pub devices: [DeviceRecord; MAX_DEVICE_RECORDS],
}

/// Nonblocking child wait request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaitTryRequest {
    pub header: RecordHeader,
    pub pid: u64,
}

/// Nonblocking child wait response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaitTryResponse {
    pub header: ResponseHeader,
    pub state: u32,
    pub reserved: u32,
    pub exit_code: u64,
}

/// Embedded asset size request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AssetInfoRequest {
    pub header: RecordHeader,
    pub asset_id: u32,
    pub reserved: u32,
}

/// Embedded asset size response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AssetInfoResponse {
    pub header: ResponseHeader,
    pub size: u32,
    pub reserved: u32,
}

/// Embedded asset read request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AssetReadRequest {
    pub header: RecordHeader,
    pub asset_id: u32,
    pub reserved: u32,
    pub offset: u32,
    pub length: u32,
    pub buffer_ptr: u64,
}

/// Embedded asset read response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AssetReadResponse {
    pub header: ResponseHeader,
    pub bytes_read: u32,
    pub reserved: u32,
}

/// Random bytes request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RandomRequest {
    pub header: RecordHeader,
    pub length: u32,
    pub reserved: u32,
    pub buffer_ptr: u64,
}

/// Random bytes response.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RandomResponse {
    pub header: ResponseHeader,
    pub bytes_written: u32,
    pub reserved: u32,
    pub source: u32,
    pub reserved2: u32,
}

/// Returns true when a result is an error value.
pub const fn is_error(result: u64) -> bool {
    result >= ERROR_PERMISSION
}

/// Returns true when an exit status can be returned as a successful result.
///
/// `SYS_EXIT` accepts any status outside the top-five error range. This keeps
/// the `SYS_WAIT` success result distinguishable from `ERROR_*` values.
pub const fn is_valid_exit_status(status: u64) -> bool {
    !is_error(status)
}

/// Maximum number of `STATUS_BUSY` retries for one client IPC call.
pub const IPC_BUSY_RETRY_LIMIT: u32 = 200;

/// Returns true when a synchronous IPC call that failed with `status` should
/// be retried after a yield.
///
/// A kernel endpoint accepts one pending sender at a time. A second caller
/// receives `STATUS_BUSY` immediately and its message is not delivered, so a
/// yield and retry is safe: it cannot duplicate a delivered message. Every
/// other status, including `STATUS_TIMEOUT` (a delivered call may still be
/// processed by the peer), is never retried.
pub const fn should_retry_ipc_busy(status: i32, attempts: u32) -> bool {
    status == STATUS_BUSY && attempts < IPC_BUSY_RETRY_LIMIT
}

/// Runs one synchronous IPC call with bounded `STATUS_BUSY` retries.
///
/// `call` performs the syscall and returns the peer status as `Result<bytes,
/// status>`. `yield_now` yields the calling task so the receiver can drain
/// its pending sender and the retry can succeed. The first result that is not
/// a retryable `STATUS_BUSY` is returned.
pub fn ipc_call_retry_busy<C, Y>(mut call: C, mut yield_now: Y) -> Result<usize, i32>
where
    C: FnMut() -> Result<usize, i32>,
    Y: FnMut(),
{
    let mut attempts = 0u32;
    loop {
        match call() {
            Err(status) if should_retry_ipc_busy(status, attempts) => {
                attempts += 1;
                yield_now();
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_returns_the_marker() {
        assert_eq!(dispatch(SYS_PING, 0, 0, 0), PING_VALUE);
    }

    #[test]
    fn add_returns_the_sum() {
        assert_eq!(dispatch(SYS_ADD, 40, 2, 0), 42);
    }

    #[test]
    fn add_rejects_overflow() {
        assert_eq!(dispatch(SYS_ADD, u64::MAX, 1, 0), ERROR_ARGUMENT);
        assert_eq!(dispatch(SYS_ADD, u64::MAX, u64::MAX, 0), ERROR_ARGUMENT);
    }

    #[test]
    fn add_rejects_a_sum_in_the_error_range() {
        assert_eq!(dispatch(SYS_ADD, ERROR_PERMISSION, 0, 0), ERROR_ARGUMENT);
        assert_eq!(
            dispatch(SYS_ADD, ERROR_PERMISSION - 1, 1, 0),
            ERROR_ARGUMENT
        );
    }

    #[test]
    fn add_accepts_the_largest_non_error_sum() {
        let largest = ERROR_PERMISSION - 1;
        assert_eq!(dispatch(SYS_ADD, largest - 1, 1, 0), largest);
        assert!(!is_error(largest));
    }

    #[test]
    fn version_returns_the_current_abi() {
        assert_eq!(dispatch(SYS_VERSION, 0, 0, 0), VERSION_VALUE);
        assert_eq!(VERSION_VALUE, 0x0410);
    }

    #[test]
    fn new_service_calls_need_the_kernel_dispatch() {
        assert_eq!(dispatch(SYS_SURFACE_INFO, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_SURFACE_PRESENT, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_KEY_READ, 0, 0, 0), ERROR_STATE);
    }

    #[test]
    fn information_calls_need_the_kernel_dispatch() {
        assert_eq!(dispatch(SYS_SYSTEM_INFO, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_MEMORY_INFO, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_PROCESS_INFO, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_UPTIME_INFO, 0, 0, 0), ERROR_STATE);
    }

    #[test]
    fn information_record_layouts_match_the_abi() {
        assert_eq!(core::mem::size_of::<SystemInfo>() as u64, SYSTEM_INFO_BYTES);
        assert_eq!(core::mem::size_of::<MemoryInfo>() as u64, MEMORY_INFO_BYTES);
        assert_eq!(
            core::mem::size_of::<ProcessInfo>() as u64,
            PROCESS_INFO_BYTES
        );
        assert_eq!(
            core::mem::size_of::<ProcessSnapshot>() as u64,
            PROCESS_SNAPSHOT_BYTES
        );
        assert_eq!(core::mem::size_of::<UptimeInfo>() as u64, UPTIME_INFO_BYTES);
        assert_eq!(MAX_PROCESS_SNAPSHOT, 4);
        assert_eq!(
            core::mem::size_of::<ProcessInfo>() * MAX_PROCESS_SNAPSHOT + 16,
            PROCESS_SNAPSHOT_BYTES as usize
        );
    }

    #[test]
    fn information_constants_match_the_abi() {
        assert_eq!(MEMORY_FLAG_FRAMES, 1);
        assert_eq!(MEMORY_FLAG_HEAP, 2);
        assert_eq!(PROCESS_STATE_EMPTY, 0);
        assert_eq!(PROCESS_STATE_CREATED, 1);
        assert_eq!(PROCESS_STATE_READY, 2);
        assert_eq!(PROCESS_STATE_RUNNING, 3);
        assert_eq!(PROCESS_STATE_EXITED, 4);
        assert_eq!(PROCESS_STATE_FAULTED, 5);
    }

    #[test]
    fn service_record_layouts_match_the_abi() {
        assert_eq!(
            core::mem::size_of::<SurfaceInfo>() as u64,
            SURFACE_INFO_BYTES
        );
        assert_eq!(
            core::mem::size_of::<SurfacePresent>() as u64,
            SURFACE_PRESENT_BYTES
        );
        assert_eq!(
            core::mem::size_of::<KeyEventRecord>() as u64,
            KEY_EVENT_BYTES
        );
    }

    #[test]
    fn an_unknown_number_returns_the_error_value() {
        assert_eq!(dispatch(99, 0, 0, 0), ERROR_INVALID);
    }

    #[test]
    fn input_record_layouts_match_the_abi() {
        assert_eq!(
            core::mem::size_of::<KeyEventRecord>() as u64,
            KEY_EVENT_BYTES
        );
        assert_eq!(
            core::mem::size_of::<PointerEventRecord>() as u64,
            POINTER_EVENT_BYTES
        );
        assert_eq!(
            core::mem::size_of::<InputPollRequest>() as u64,
            INPUT_POLL_REQUEST_BYTES
        );
        assert_eq!(
            core::mem::size_of::<InputPollResponse>() as u64,
            INPUT_POLL_RESPONSE_BYTES
        );
        assert_eq!(
            core::mem::size_of::<InputStatusRequest>() as u64,
            INPUT_STATUS_REQUEST_BYTES
        );
        assert_eq!(
            core::mem::size_of::<InputStatusResponse>() as u64,
            INPUT_STATUS_RESPONSE_BYTES
        );
    }

    #[test]
    fn process_calls_need_the_kernel_dispatch() {
        assert_eq!(dispatch(SYS_GETPID, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_WRITE, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_YIELD, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_SPAWN, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_WAIT, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_GETPPID, 0, 0, 0), ERROR_STATE);
    }

    #[test]
    fn error_values_are_distinct_and_ordered() {
        let errors = [
            ERROR_INVALID,
            ERROR_FAULT,
            ERROR_ARGUMENT,
            ERROR_STATE,
            ERROR_PERMISSION,
        ];

        for (index, first) in errors.iter().enumerate() {
            assert!(is_error(*first));
            for second in &errors[index + 1..] {
                assert_ne!(first, second);
            }
        }
    }

    #[test]
    fn normal_results_are_not_errors() {
        for result in [0, 1, 42, PING_VALUE, VERSION_VALUE, MAX_WRITE_BYTES] {
            assert!(!is_error(result));
        }
    }

    #[test]
    fn the_call_numbers_are_distinct() {
        let numbers = [
            SYS_PING,
            SYS_ADD,
            SYS_VERSION,
            SYS_EXIT,
            SYS_GETPID,
            SYS_WRITE,
            SYS_YIELD,
            SYS_SPAWN,
            SYS_WAIT,
            SYS_GETPPID,
            SYS_SURFACE_INFO,
            SYS_SURFACE_PRESENT,
            SYS_KEY_READ,
            SYS_SYSTEM_INFO,
            SYS_MEMORY_INFO,
            SYS_PROCESS_INFO,
            SYS_UPTIME_INFO,
        ];

        for (index, first) in numbers.iter().enumerate() {
            for second in &numbers[index + 1..] {
                assert_ne!(first, second);
            }
        }
    }

    #[test]
    fn exit_returns_zero_from_the_table() {
        assert_eq!(dispatch(SYS_EXIT, 7, 0, 0), 0);
    }

    #[test]
    fn exit_statuses_cannot_collide_with_error_values() {
        for status in [
            0,
            1,
            42,
            0xff,
            u64::from(u32::MAX),
            0x8000_0000_0000_0000,
            ERROR_PERMISSION - 1,
        ] {
            assert!(is_valid_exit_status(status));
        }

        for status in [
            ERROR_PERMISSION,
            ERROR_STATE,
            ERROR_ARGUMENT,
            ERROR_FAULT,
            ERROR_INVALID,
            u64::MAX,
        ] {
            assert!(!is_valid_exit_status(status));
        }
    }

    #[test]
    fn unknown_numbers_include_out_of_range_and_error_values() {
        for number in [52, 99, ERROR_PERMISSION, ERROR_INVALID, u64::MAX] {
            assert_eq!(dispatch(number, 0, 0, 0), ERROR_INVALID);
        }
    }

    #[test]
    fn every_successful_table_result_is_not_an_error() {
        let results = [
            dispatch(SYS_PING, 0, 0, 0),
            dispatch(SYS_ADD, 20, 22, 0),
            dispatch(SYS_VERSION, 0, 0, 0),
            dispatch(SYS_EXIT, 7, 0, 0),
        ];

        for result in results {
            assert!(!is_error(result));
        }
    }
}

#[cfg(test)]
mod extension_tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn new_syscall_numbers_match_the_approved_abi() {
        assert_eq!(SYS_HANDLE_CLOSE, 17);
        assert_eq!(SYS_HANDLE_INFO, 18);
        assert_eq!(SYS_ENDPOINT_CREATE, 19);
        assert_eq!(SYS_IPC_SEND, 20);
        assert_eq!(SYS_IPC_RECEIVE, 21);
        assert_eq!(SYS_IPC_REPLY, 22);
        assert_eq!(SYS_IPC_CANCEL, 23);
        assert_eq!(SYS_BLOCK_INFO, 24);
        assert_eq!(SYS_BLOCK_READ, 25);
        assert_eq!(SYS_SERVICE_START, 26);
        assert_eq!(SYS_IPC_CALL, 27);
        assert_eq!(SYS_INPUT_POLL, 28);
        assert_eq!(SYS_INPUT_STATUS, 29);
        assert_eq!(SYS_SHARED_SURFACE_CREATE, 30);
        assert_eq!(SYS_SHARED_SURFACE_INFO, 31);
        assert_eq!(SYS_SHARED_SURFACE_MAP, 32);
        assert_eq!(SYS_SHARED_SURFACE_UNMAP, 33);
        assert_eq!(SYS_BLOCK_WRITE, 34);
        assert_eq!(SYS_BLOCK_FLUSH, 35);
        assert_eq!(SYS_POWER, 36);
        assert_eq!(SYS_NEXE_SPAWN, 37);
        assert_eq!(SYS_AUDIO_INFO, 38);
        assert_eq!(core::mem::size_of::<AudioInfoRequest>(), 16);
        assert_eq!(core::mem::size_of::<AudioInfoResponse>(), 40);
        assert_eq!(core::mem::size_of::<AudioWriteRequest>(), 32);
        assert_eq!(core::mem::size_of::<AudioWriteResponse>(), 16);
        assert_eq!(core::mem::size_of::<NetInfoRequest>(), 16);
        assert_eq!(core::mem::size_of::<NetInfoResponse>(), 64);
        assert_eq!(core::mem::size_of::<NetTxRequest>(), 32);
        assert_eq!(core::mem::size_of::<NetTxResponse>(), 16);
        assert_eq!(core::mem::size_of::<NetRxRequest>(), 32);
        assert_eq!(core::mem::size_of::<NetRxResponse>(), 16);
        assert_eq!(core::mem::size_of::<DeviceRecord>(), 32);
        assert_eq!(core::mem::size_of::<DeviceListRequest>(), 8);
        assert_eq!(core::mem::size_of::<DeviceListResponse>(), 784);
        assert_eq!(core::mem::size_of::<WaitTryRequest>(), 16);
        assert_eq!(core::mem::size_of::<WaitTryResponse>(), 24);
        assert_eq!(core::mem::size_of::<AssetInfoRequest>(), 16);
        assert_eq!(core::mem::size_of::<AssetInfoResponse>(), 16);
        assert_eq!(core::mem::size_of::<AssetReadRequest>(), 32);
        assert_eq!(core::mem::size_of::<AssetReadResponse>(), 16);
        assert_eq!(core::mem::size_of::<RandomRequest>(), 24);
        assert_eq!(core::mem::size_of::<RandomResponse>(), 24);
        assert_eq!(SYS_AUDIO_WRITE, 39);
        assert_eq!(SYS_NET_INFO, 40);
        assert_eq!(SYS_NET_TX, 41);
        assert_eq!(SYS_NET_RX, 42);
        assert_eq!(SYS_DEVICE_LIST, 43);
        assert_eq!(SYS_WAIT_TRY, 44);
        assert_eq!(SYS_ASSET_INFO, 45);
        assert_eq!(SYS_ASSET_READ, 46);
        assert_eq!(SYS_RANDOM, 47);
        assert_eq!(SYS_IPC_RECEIVE_IDENTITY, 48);
        assert_eq!(SYS_IDENTITY_BIND, 49);
        assert_eq!(SYS_IDENTITY_INFO, 50);
        assert_eq!(SYS_IDENTITY_VERIFY, 51);
        assert_eq!(size_of::<IdentityVerifyRequest>(), 24);
        assert_eq!(size_of::<IdentityVerifyResponse>(), 16);
        assert_eq!(STATUS_STALE_IDENTITY, 26);
        assert_eq!(OBJECT_TYPE_IDENTITY_AUTHORITY, 8);
        assert_eq!(RIGHT_IDENTITY_BIND, 1 << 14);
        assert_eq!(SERVICE_ID_SESSION, 5);
        assert_eq!(SERVICE_ID_DISPLAY, 6);
        assert_eq!(SERVICE_ID_WINDOW_TEST, 24);
        assert_eq!(SERVICE_ID_SETTINGS_APP, 25);
    }

    #[test]
    fn extension_record_layouts_match_the_abi() {
        assert_eq!(size_of::<SharedSurfaceCreateRequest>(), 24);
        assert_eq!(size_of::<SharedSurfaceCreateResponse>(), 40);
        assert_eq!(size_of::<SharedSurfaceInfoRequest>(), 16);
        assert_eq!(size_of::<SharedSurfaceInfoResponse>(), 32);
        assert_eq!(size_of::<SharedSurfaceMapRequest>(), 24);
        assert_eq!(size_of::<SharedSurfaceMapResponse>(), 24);
        assert_eq!(size_of::<SharedSurfaceUnmapRequest>(), 24);
        assert_eq!(size_of::<SharedSurfaceUnmapResponse>(), 8);
        assert_eq!(size_of::<BlockWriteRequest>(), 40);
        assert_eq!(size_of::<BlockWriteResponse>(), 12);
        assert_eq!(size_of::<BlockFlushRequest>(), 16);
        assert_eq!(size_of::<BlockFlushResponse>(), 12);
        assert_eq!(size_of::<PowerRequest>(), 24);
        assert_eq!(size_of::<PowerResponse>(), 16);
        assert_eq!(size_of::<NexeSpawnRequest>(), 32);
        assert_eq!(size_of::<NexeSpawnResponse>(), 16);
        assert_eq!(OBJECT_TYPE_SHARED_SURFACE, 5);
        assert_eq!(RIGHT_SURFACE_MAP, 1 << 8);
        assert_eq!(RIGHT_SURFACE_READ, 1 << 9);
        assert_eq!(RIGHT_SURFACE_WRITE, 1 << 10);
        assert_eq!(RIGHT_BLOCK_WRITE, 1 << 11);
    }

    #[test]
    fn all_call_numbers_remain_distinct_and_legacy_abi_is_unchanged() {
        let numbers = [
            SYS_PING,
            SYS_ADD,
            SYS_VERSION,
            SYS_EXIT,
            SYS_GETPID,
            SYS_WRITE,
            SYS_YIELD,
            SYS_SPAWN,
            SYS_WAIT,
            SYS_GETPPID,
            SYS_SURFACE_INFO,
            SYS_SURFACE_PRESENT,
            SYS_KEY_READ,
            SYS_SYSTEM_INFO,
            SYS_MEMORY_INFO,
            SYS_PROCESS_INFO,
            SYS_UPTIME_INFO,
            SYS_HANDLE_CLOSE,
            SYS_HANDLE_INFO,
            SYS_ENDPOINT_CREATE,
            SYS_IPC_SEND,
            SYS_IPC_RECEIVE,
            SYS_IPC_REPLY,
            SYS_IPC_CANCEL,
            SYS_BLOCK_INFO,
            SYS_BLOCK_READ,
            SYS_SERVICE_START,
            SYS_IPC_CALL,
            SYS_INPUT_POLL,
            SYS_INPUT_STATUS,
        ];

        for (index, first) in numbers.iter().enumerate() {
            for second in &numbers[index + 1..] {
                assert_ne!(first, second);
            }
        }

        assert_eq!(VERSION_VALUE, 0x0410);
        assert_eq!(dispatch(SYS_VERSION, 0, 0, 0), 0x0410);
        assert_eq!(size_of::<ProcessSnapshot>(), 176);
        assert_eq!(MAX_PROCESS_SNAPSHOT, 4);
        assert_eq!(size_of::<ProcessInfo>(), 40);
    }

    #[test]
    fn new_calls_need_kernel_dispatch_and_unknown_numbers_stay_invalid() {
        for number in [
            SYS_HANDLE_CLOSE,
            SYS_HANDLE_INFO,
            SYS_ENDPOINT_CREATE,
            SYS_IPC_SEND,
            SYS_IPC_RECEIVE,
            SYS_IPC_REPLY,
            SYS_IPC_CANCEL,
            SYS_BLOCK_INFO,
            SYS_BLOCK_READ,
            SYS_SERVICE_START,
            SYS_IPC_CALL,
            SYS_INPUT_POLL,
            SYS_INPUT_STATUS,
            SYS_SHARED_SURFACE_CREATE,
            SYS_SHARED_SURFACE_INFO,
            SYS_SHARED_SURFACE_MAP,
            SYS_SHARED_SURFACE_UNMAP,
            SYS_BLOCK_WRITE,
            SYS_BLOCK_FLUSH,
            SYS_POWER,
            SYS_NEXE_SPAWN,
        ] {
            assert_eq!(dispatch(number, 0, 0, 0), ERROR_STATE);
        }

        for number in [52, 99, ERROR_PERMISSION, u64::MAX] {
            assert_eq!(dispatch(number, 0, 0, 0), ERROR_INVALID);
        }
        for number in [
            SYS_IPC_RECEIVE_IDENTITY,
            SYS_IDENTITY_BIND,
            SYS_IDENTITY_INFO,
            SYS_IDENTITY_VERIFY,
        ] {
            assert_eq!(dispatch(number, 0, 0, 0), ERROR_STATE);
        }
    }

    #[test]
    fn record_and_response_headers_have_the_documented_layout() {
        assert_eq!(size_of::<RecordHeader>(), 8);
        assert_eq!(size_of::<ResponseHeader>(), 8);
        assert_eq!(ABI_RECORD_VERSION, 1);

        let request = RecordHeader::new(112);
        assert_eq!(request.version, 1);
        assert_eq!(request.length, 112);

        let response = ResponseHeader::new(STATUS_TIMEOUT);
        assert_eq!(response.version, 1);
        assert_eq!(response.status, STATUS_TIMEOUT);
    }

    #[test]
    fn capability_record_layouts_match_the_abi() {
        assert_eq!(size_of::<HandleCloseRequest>(), 24);
        assert_eq!(size_of::<HandleCloseResponse>(), 8);
        assert_eq!(size_of::<HandleInfoRequest>(), 16);
        assert_eq!(size_of::<HandleInfoResponse>(), 24);
        assert_eq!(size_of::<EndpointCreateRequest>(), 16);
        assert_eq!(size_of::<EndpointCreateResponse>(), 16);
        assert_eq!(size_of::<HandleTransfer>(), 16);
        assert_eq!(size_of::<BlockInfoRequest>(), 8);
        assert_eq!(size_of::<BlockInfoResponse>(), 32);
        assert_eq!(size_of::<BlockReadRequest>(), 40);
        assert_eq!(size_of::<BlockReadResponse>(), 12);
        assert_eq!(size_of::<ServiceStartRequest>(), 40);
        assert_eq!(size_of::<ServiceStartResponse>(), 24);
    }

    #[test]
    fn ipc_record_layouts_match_the_abi() {
        assert_eq!(size_of::<IpcSendRequest>(), 112);
        assert_eq!(size_of::<IpcSendResponse>(), 16);
        assert_eq!(size_of::<IpcCallRequest>(), 128);
        assert_eq!(size_of::<IpcCallResponse>(), 16);
        assert_eq!(size_of::<IpcReceiveRequest>(), 48);
        assert_eq!(size_of::<IpcReceiveResponse>(), 64);
        assert_eq!(size_of::<CallerIdentity>(), 72);
        assert_eq!(size_of::<IpcReceiveIdentityResponse>(), 136);
        assert_eq!(size_of::<IdentityBindRequest>(), 72);
        assert_eq!(size_of::<IdentityBindResponse>(), 24);
        assert_eq!(size_of::<IdentityInfoRequest>(), 8);
        assert_eq!(size_of::<IdentityInfoResponse>(), 80);
        assert_eq!(size_of::<IpcReplyRequest>(), 40);
        assert_eq!(size_of::<IpcReplyResponse>(), 16);
        assert_eq!(size_of::<IpcCancelRequest>(), 24);
        assert_eq!(size_of::<IpcCancelResponse>(), 8);
    }

    #[test]
    fn key_field_offsets_are_stable() {
        let send = IpcSendRequest {
            header: RecordHeader::new(size_of::<IpcSendRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle: 0,
            payload_ptr: 0,
            payload_len: 0,
            reserved: 0,
            timeout_ticks: 0,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
        };
        let base = core::ptr::addr_of!(send) as usize;

        assert_eq!(core::ptr::addr_of!(send.header) as usize - base, 0);
        assert_eq!(core::ptr::addr_of!(send.handle_count) as usize - base, 12);
        assert_eq!(
            core::ptr::addr_of!(send.endpoint_handle) as usize - base,
            16
        );
        assert_eq!(core::ptr::addr_of!(send.payload_ptr) as usize - base, 24);
        assert_eq!(core::ptr::addr_of!(send.payload_len) as usize - base, 32);
        assert_eq!(core::ptr::addr_of!(send.timeout_ticks) as usize - base, 40);
        assert_eq!(core::ptr::addr_of!(send.transfers) as usize - base, 48);

        let call = IpcCallRequest {
            header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle: 0,
            payload_ptr: 0,
            payload_len: 0,
            reserved: 0,
            timeout_ticks: 0,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
            reply_ptr: 0,
            reply_capacity: 0,
            reserved2: 0,
        };
        let base = core::ptr::addr_of!(call) as usize;

        assert_eq!(core::ptr::addr_of!(call.transfers) as usize - base, 48);
        assert_eq!(core::ptr::addr_of!(call.reply_ptr) as usize - base, 112);
        assert_eq!(
            core::ptr::addr_of!(call.reply_capacity) as usize - base,
            120
        );
    }

    #[test]
    fn limits_object_types_and_rights_match_the_contract() {
        assert_eq!(MAX_IPC_PAYLOAD_BYTES, 8192);
        assert_eq!(MAX_TRANSFER_HANDLES, 4);
        assert_eq!(MAX_BLOCK_READ_BYTES, 4096);
        assert_eq!(MAX_SERVICE_PATH_BYTES, 128);
        assert_eq!(MAX_STORAGE_VOLUMES, 5);

        assert_eq!(OBJECT_TYPE_ENDPOINT, 1);
        assert_eq!(OBJECT_TYPE_REPLY, 2);
        assert_eq!(OBJECT_TYPE_BLOCK_DEVICE, 3);
        assert_eq!(OBJECT_TYPE_SERVICE_CONTROL, 4);

        assert_eq!(RIGHT_SEND, 1);
        assert_eq!(RIGHT_RECEIVE, 2);
        assert_eq!(RIGHT_CALL, 4);
        assert_eq!(RIGHT_REPLY, 8);
        assert_eq!(RIGHT_TRANSFER, 16);
        assert_eq!(RIGHT_BLOCK_READ, 32);
        assert_eq!(RIGHT_SERVICE_START, 64);
        assert_eq!(RIGHT_BLOCK_INFO, 128);

        assert_eq!(SERVICE_ID_STORAGE, 1);
        assert_eq!(SERVICE_ID_TERMINAL, 2);
        assert_eq!(SERVICE_ID_STORAGE_PROBE, 3);
        assert_eq!(SERVICE_ID_STARTUP, 4);
        assert_eq!(BLOCK_DEVICE_ATA, 1);
        assert_eq!(STORAGE_FS_UNKNOWN, 0);
        assert_eq!(STORAGE_FS_FAT12, 1);
        assert_eq!(STORAGE_FS_FAT16, 2);
        assert_eq!(STORAGE_FS_FAT32, 3);
    }

    #[test]
    fn caller_identity_layout_and_validation_match_the_abi() {
        let identity = CallerIdentity::user(9, 3, PRINCIPAL_ROLE_STANDARD, 42, 1000, 1000, 7, 5);
        let base = core::ptr::addr_of!(identity) as usize;
        assert_eq!(core::ptr::addr_of!(identity.abi_version) as usize - base, 0);
        assert_eq!(core::ptr::addr_of!(identity.size) as usize - base, 4);
        assert_eq!(
            core::ptr::addr_of!(identity.principal_kind) as usize - base,
            8
        );
        assert_eq!(core::ptr::addr_of!(identity.role) as usize - base, 12);
        assert_eq!(core::ptr::addr_of!(identity.sender_pid) as usize - base, 16);
        assert_eq!(
            core::ptr::addr_of!(identity.sender_instance) as usize - base,
            24
        );
        assert_eq!(core::ptr::addr_of!(identity.account_id) as usize - base, 32);
        assert_eq!(core::ptr::addr_of!(identity.uid) as usize - base, 36);
        assert_eq!(core::ptr::addr_of!(identity.gid) as usize - base, 40);
        assert_eq!(core::ptr::addr_of!(identity.session_id) as usize - base, 44);
        assert_eq!(
            core::ptr::addr_of!(identity.session_generation) as usize - base,
            48
        );
        assert_eq!(core::ptr::addr_of!(identity.reserved0) as usize - base, 56);
        assert_eq!(core::ptr::addr_of!(identity.reserved1) as usize - base, 64);
        assert_eq!(
            core::mem::size_of::<CallerIdentity>() as u64,
            CALLER_IDENTITY_BYTES
        );
        assert_eq!(identity.validate(), Ok(()));
        assert!(!identity.is_system_service());
        assert!(CallerIdentity::system(9, 3).is_system_service());
        assert!(!CallerIdentity::unauthenticated(9, 3).is_system_service());
        let mut malformed_system = CallerIdentity::system(9, 3);
        malformed_system.reserved0 = 1;
        assert!(!malformed_system.is_system_service());
        assert!(!CallerIdentity::system(0, 3).is_system_service());

        let response = IpcReceiveIdentityResponse {
            response: IpcReceiveResponse {
                header: ResponseHeader::new(STATUS_OK),
                reply_handle: 0,
                sender_pid: 9,
                payload_len: 0,
                handle_count: 0,
                installed_handles: [0; MAX_TRANSFER_HANDLES],
            },
            identity,
        };
        let base = core::ptr::addr_of!(response) as usize;
        assert_eq!(core::ptr::addr_of!(response.response) as usize - base, 0);
        assert_eq!(core::ptr::addr_of!(response.identity) as usize - base, 64);
        assert_eq!(core::mem::size_of::<IpcReceiveIdentityResponse>(), 136);

        let valid = [
            CallerIdentity::unauthenticated(1, 1),
            CallerIdentity::system(2, 2),
            CallerIdentity::user(3, 3, PRINCIPAL_ROLE_STANDARD, 1, 1000, 1000, 1, 1),
            CallerIdentity::user(4, 4, PRINCIPAL_ROLE_ADMINISTRATOR, 2, 1001, 1001, 2, 2),
        ];
        for record in valid {
            assert_eq!(record.validate(), Ok(()));
        }

        let mut invalid = CallerIdentity::unauthenticated(1, 1);
        invalid.abi_version = 2;
        assert_eq!(
            invalid.validate(),
            Err(CallerIdentityError::UnsupportedVersion)
        );
        let mut invalid = CallerIdentity::unauthenticated(1, 1);
        invalid.size = 64;
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidSize));
        let mut invalid = CallerIdentity::unauthenticated(1, 1);
        invalid.reserved0 = 1;
        assert_eq!(
            invalid.validate(),
            Err(CallerIdentityError::ReservedNonZero)
        );
        let mut invalid = CallerIdentity::unauthenticated(1, 1);
        invalid.reserved1 = 1 << 63;
        assert_eq!(
            invalid.validate(),
            Err(CallerIdentityError::ReservedNonZero)
        );
        let mut invalid = CallerIdentity::unauthenticated(1, 1);
        invalid.principal_kind = 9;
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidKind));
        let invalid = CallerIdentity::user(1, 1, 99, 1, 1, 1, 1, 1);
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidRole));
        let mut invalid = CallerIdentity::system(1, 1);
        invalid.account_id = 1;
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidFields));
        let mut invalid = CallerIdentity::unauthenticated(1, 1);
        invalid.role = PRINCIPAL_ROLE_SERVICE;
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidFields));
        let mut invalid = CallerIdentity::user(1, 1, PRINCIPAL_ROLE_STANDARD, 1, 1, 1, 1, 1);
        invalid.uid = 0;
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidFields));
        let mut invalid = CallerIdentity::user(1, 1, PRINCIPAL_ROLE_STANDARD, 1, 1, 1, 1, 1);
        invalid.session_generation = 0;
        assert_eq!(invalid.validate(), Err(CallerIdentityError::InvalidFields));
        assert_eq!(
            CallerIdentity::unauthenticated(0, 1).validate(),
            Err(CallerIdentityError::InvalidFields)
        );
        assert_eq!(
            CallerIdentity::unauthenticated(1, 0).validate(),
            Err(CallerIdentityError::InvalidFields)
        );
    }

    #[test]
    fn response_statuses_are_distinct_and_independent_of_legacy_errors() {
        let statuses = [
            STATUS_OK,
            STATUS_INVALID_ARGUMENT,
            STATUS_FAULT,
            STATUS_PERMISSION,
            STATUS_STATE,
            STATUS_INVALID_HANDLE,
            STATUS_STALE_HANDLE,
            STATUS_WRONG_TYPE,
            STATUS_INSUFFICIENT_RIGHTS,
            STATUS_TABLE_FULL,
            STATUS_NOT_TRANSFERABLE,
            STATUS_INVALID_RIGHTS,
            STATUS_TIMEOUT,
            STATUS_CANCELED,
            STATUS_PEER_DEAD,
            STATUS_BUSY,
            STATUS_NOT_FOUND,
            STATUS_NOT_SUPPORTED,
            STATUS_IO,
            STATUS_END_OF_FILE,
            STATUS_NOT_DIRECTORY,
            STATUS_IS_DIRECTORY,
            STATUS_NAME_TOO_LONG,
            STATUS_NO_DEVICE,
            STATUS_PATH_INVALID,
            STATUS_STALE_CONTINUATION,
            STATUS_STALE_IDENTITY,
        ];

        for (index, first) in statuses.iter().enumerate() {
            for second in &statuses[index + 1..] {
                assert_ne!(first, second);
            }
        }

        assert_eq!(STATUS_OK, 0);
        assert_eq!(STATUS_INVALID_ARGUMENT, 1);
        assert_eq!(STATUS_PATH_INVALID, 24);
        assert_eq!(STATUS_STALE_CONTINUATION, 25);
        assert_eq!(STATUS_STALE_IDENTITY, 26);
        assert!(!is_error(STATUS_OK as u64));
        assert_ne!(STATUS_OK as u64, ERROR_PERMISSION);
        assert_ne!(STATUS_PERMISSION, STATUS_INVALID_HANDLE);
    }

    #[test]
    fn exit_status_collision_policy_is_explicit_and_stable() {
        // High values, including the fault-status base, remain valid exit
        // statuses. Only the legacy top-five u64 error values are rejected.
        let high_fault_like = 0x8000_0000_0000_0000;
        assert!(is_valid_exit_status(high_fault_like));
        assert!(is_valid_exit_status(high_fault_like | 14));
        assert!(!is_error(high_fault_like));

        for error in [
            ERROR_PERMISSION,
            ERROR_STATE,
            ERROR_ARGUMENT,
            ERROR_FAULT,
            ERROR_INVALID,
        ] {
            assert!(!is_valid_exit_status(error));
            assert!(is_error(error));
        }

        // New detailed errors use signed i32 response statuses. They never
        // change the reserved u64 error range and cannot be mistaken for a
        // process exit code returned by SYS_WAIT.
        assert_eq!(size_of::<i32>(), 4);
        assert_ne!(STATUS_OK as u64, u64::MAX);
        assert!(!is_error(STATUS_OK as u64));
    }

    #[test]
    fn status_typed_structs_preserve_response_header_offsets() {
        let response = HandleInfoResponse {
            header: ResponseHeader::new(STATUS_STALE_HANDLE),
            object_type: OBJECT_TYPE_ENDPOINT,
            rights: RIGHT_SEND | RIGHT_RECEIVE,
            object_id: 7,
            reserved: 0,
        };
        let base = core::ptr::addr_of!(response) as usize;
        assert_eq!(core::ptr::addr_of!(response.header) as usize - base, 0);
        assert_eq!(core::ptr::addr_of!(response.object_type) as usize - base, 8);
        assert_eq!(core::ptr::addr_of!(response.rights) as usize - base, 12);
        assert_eq!(core::ptr::addr_of!(response.object_id) as usize - base, 16);
        assert_eq!(core::ptr::addr_of!(response.reserved) as usize - base, 20);
    }

    #[test]
    fn ipc_busy_retry_policy_retries_only_busy_within_the_limit() {
        assert!(should_retry_ipc_busy(STATUS_BUSY, 0));
        assert!(should_retry_ipc_busy(STATUS_BUSY, IPC_BUSY_RETRY_LIMIT - 1));
        assert!(!should_retry_ipc_busy(STATUS_BUSY, IPC_BUSY_RETRY_LIMIT));
        for status in [
            STATUS_OK,
            STATUS_TIMEOUT,
            STATUS_PEER_DEAD,
            STATUS_IO,
            STATUS_INVALID_ARGUMENT,
        ] {
            assert!(!should_retry_ipc_busy(status, 0));
        }
    }

    #[test]
    fn ipc_call_retry_busy_retries_busy_and_returns_the_first_success() {
        let results = [Err(STATUS_BUSY), Err(STATUS_BUSY), Ok(7usize)];
        let mut cursor = 0usize;
        let mut yields = 0u32;
        let outcome = ipc_call_retry_busy(
            || {
                let value = results[cursor];
                cursor += 1;
                value
            },
            || yields += 1,
        );
        assert_eq!(outcome, Ok(7));
        assert_eq!(cursor, 3);
        assert_eq!(yields, 2);
    }

    #[test]
    fn ipc_call_retry_busy_stops_at_the_limit_and_never_retries_timeout() {
        let mut calls = 0u32;
        let mut yields = 0u32;
        let outcome = ipc_call_retry_busy(
            || {
                calls += 1;
                Err(STATUS_BUSY)
            },
            || yields += 1,
        );
        assert_eq!(outcome, Err(STATUS_BUSY));
        assert_eq!(calls, IPC_BUSY_RETRY_LIMIT + 1);
        assert_eq!(yields, IPC_BUSY_RETRY_LIMIT);

        let mut timeout_calls = 0u32;
        let mut timeout_yields = 0u32;
        let timed_out = ipc_call_retry_busy(
            || {
                timeout_calls += 1;
                Err(STATUS_TIMEOUT)
            },
            || timeout_yields += 1,
        );
        assert_eq!(timed_out, Err(STATUS_TIMEOUT));
        assert_eq!(timeout_calls, 1);
        assert_eq!(timeout_yields, 0);
    }
}
