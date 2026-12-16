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

/// Result of [`SYS_PING`]. The bytes spell `NOVA` in little-endian order.
pub const PING_VALUE: u64 = 0x4156_4f4e;

/// Result of [`SYS_VERSION`]. High byte 4, low byte 14.
pub const VERSION_VALUE: u64 = 0x040e;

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
        SYS_GETPID | SYS_WRITE | SYS_YIELD | SYS_SPAWN | SYS_WAIT | SYS_GETPPID => ERROR_STATE,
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
        assert_eq!(VERSION_VALUE, 0x040e);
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
        for number in [10, 99, ERROR_PERMISSION, ERROR_INVALID, u64::MAX] {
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
