//! NOVA system-call ABI, numbers and the kernel-side call table.
//!
//! # ABI
//!
//! The caller puts the number in `rax` and up to three arguments in `rdi`,
//! `rsi` and `rdx`. The kernel returns the result in `rax` with `int 0x80`.
//! Callee-saved registers are preserved; caller-saved `rcx` and `r11` are
//! clobbered by the interrupt path.
//!
//! A successful call returns a value that is not an error. An error is one of
//! the `ERROR_*` values; they are the top five `u64` values, so they cannot
//! collide with the small results that the current table returns.
//!
//! Pointer arguments are never dereferenced here. The kernel validates them
//! against the live process page tables before it copies any byte.

#![no_std]

/// Returns a fixed marker value.
pub const SYS_PING: u64 = 0;

/// Adds the first two arguments.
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

/// Result of [`SYS_PING`]. The bytes spell `NOVA` in little-endian order.
pub const PING_VALUE: u64 = 0x4156_4f4e;

/// Result of [`SYS_VERSION`]. High byte 4, low byte 13.
pub const VERSION_VALUE: u64 = 0x040d;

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

/// Handles one syscall and returns its result.
///
/// Process-specific calls are handled by the kernel because they need the live
/// process. This table keeps the pure results in one host-tested place.
pub fn dispatch(number: u64, a: u64, b: u64, _c: u64) -> u64 {
    match number {
        SYS_PING => PING_VALUE,
        SYS_ADD => a.wrapping_add(b),
        SYS_VERSION => VERSION_VALUE,
        // The kernel intercepts exit and the process calls before dispatch.
        SYS_EXIT => 0,
        SYS_GETPID | SYS_WRITE => ERROR_STATE,
        _ => ERROR_INVALID,
    }
}

/// Returns true when a result is an error value.
pub const fn is_error(result: u64) -> bool {
    result >= ERROR_PERMISSION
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
    fn add_wraps_at_the_word_limit() {
        assert_eq!(dispatch(SYS_ADD, u64::MAX, 1, 0), 0);
    }

    #[test]
    fn version_returns_the_current_abi() {
        assert_eq!(dispatch(SYS_VERSION, 0, 0, 0), VERSION_VALUE);
        assert_eq!(VERSION_VALUE, 0x040d);
    }

    #[test]
    fn an_unknown_number_returns_the_error_value() {
        assert_eq!(dispatch(99, 0, 0, 0), ERROR_INVALID);
    }

    #[test]
    fn process_calls_need_the_kernel_dispatch() {
        assert_eq!(dispatch(SYS_GETPID, 0, 0, 0), ERROR_STATE);
        assert_eq!(dispatch(SYS_WRITE, 0, 0, 0), ERROR_STATE);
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
}
