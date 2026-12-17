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
}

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
        SYS_GETPID | SYS_WRITE | SYS_YIELD | SYS_SPAWN | SYS_WAIT | SYS_GETPPID
        | SYS_SURFACE_INFO | SYS_SURFACE_PRESENT | SYS_KEY_READ | SYS_SYSTEM_INFO
        | SYS_MEMORY_INFO | SYS_PROCESS_INFO | SYS_UPTIME_INFO => ERROR_STATE,
        _ => ERROR_INVALID,
    }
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
        for number in [17, 99, ERROR_PERMISSION, ERROR_INVALID, u64::MAX] {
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
