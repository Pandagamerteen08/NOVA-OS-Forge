//! NOVA syscall numbers and the kernel-side call table.
//!
//! The kernel enters this table from the `int 0x80` gate. The caller puts the
//! number in `rax` and up to three arguments in `rdi`, `rsi` and `rdx`. The
//! result is returned in `rax`.
//!
//! K4.9 has no user mode, so every call runs at ring 0. The table is small on
//! purpose: it proves the entry path, argument passing, return values and the
//! unknown-call path.

#![no_std]

/// Returns a fixed marker value.
pub const SYS_PING: u64 = 0;

/// Adds the first two arguments.
pub const SYS_ADD: u64 = 1;

/// Returns the kernel call-table version.
pub const SYS_VERSION: u64 = 2;

/// Ends a ring-3 program. The kernel intercepts this number.
pub const SYS_EXIT: u64 = 3;

/// Result of [`SYS_PING`]. The bytes spell `NOVA` in little-endian order.
pub const PING_VALUE: u64 = 0x4156_4f4e;

/// Result of [`SYS_VERSION`]. High byte 4, low byte 9.
pub const VERSION_VALUE: u64 = 0x0409;

/// Result for an unknown syscall number.
pub const ERROR_INVALID: u64 = u64::MAX;

/// Handles one syscall and returns its result.
pub fn dispatch(number: u64, a: u64, b: u64, _c: u64) -> u64 {
    match number {
        SYS_PING => PING_VALUE,
        SYS_ADD => a.wrapping_add(b),
        SYS_VERSION => VERSION_VALUE,
        // The kernel intercepts exit to resume its own context. This value is
        // only a table total for host tests.
        SYS_EXIT => 0,
        _ => ERROR_INVALID,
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
    fn add_wraps_at_the_word_limit() {
        assert_eq!(dispatch(SYS_ADD, u64::MAX, 1, 0), 0);
    }

    #[test]
    fn version_returns_the_table_version() {
        assert_eq!(dispatch(SYS_VERSION, 0, 0, 0), VERSION_VALUE);
    }

    #[test]
    fn an_unknown_number_returns_the_error_value() {
        assert_eq!(dispatch(99, 0, 0, 0), ERROR_INVALID);
    }

    #[test]
    fn the_error_value_differs_from_every_valid_result() {
        for result in [
            dispatch(SYS_PING, 1, 2, 3),
            dispatch(SYS_ADD, 1, 2, 3),
            dispatch(SYS_VERSION, 1, 2, 3),
        ] {
            assert_ne!(result, ERROR_INVALID);
        }
    }

    #[test]
    fn the_third_argument_does_not_change_the_result() {
        assert_eq!(dispatch(SYS_ADD, 5, 6, 7), dispatch(SYS_ADD, 5, 6, 8));
    }

    #[test]
    fn exit_stops_the_user_table() {
        assert_eq!(dispatch(SYS_EXIT, 7, 0, 0), 0);
    }

    #[test]
    fn the_call_numbers_are_distinct() {
        let numbers = [SYS_PING, SYS_ADD, SYS_VERSION, SYS_EXIT];

        for (index, first) in numbers.iter().enumerate() {
            for second in &numbers[index + 1..] {
                assert_ne!(first, second);
            }
        }
    }
}
