//! Bounded cleanup for IPC-transfer handles received by the service manager.
//!
//! The ring-3 service manager receives at most one temporary endpoint argument
//! per registry request and never keeps a transferred handle after the request
//! completes. These helpers express that rule as one testable cleanup path for
//! every exit, including malformed requests and extra transferred handles.

/// Clamps a received IPC transfer handle count to the receiver's installed
/// handle array capacity.
pub fn received_handle_count(handle_count: u32, capacity: usize) -> usize {
    handle_count.min(capacity as u32) as usize
}

/// Closes every received nonzero handle through one `close` callback.
///
/// `handles` is the fixed installed-handle array; only its first
/// `handle_count` entries (clamped to the array length) can hold received
/// handles. Zero entries are skipped. Returns how many handles were closed.
pub fn close_received_handles<F: FnMut(u64)>(
    handles: &[u64],
    handle_count: usize,
    mut close: F,
) -> usize {
    let received = handle_count.min(handles.len());
    let mut closed = 0usize;
    for &handle in &handles[..received] {
        if handle != 0 {
            close(handle);
            closed += 1;
        }
    }
    closed
}

/// Closes every handle owned by a received request that never reaches
/// dispatch: an optional reply handle and every transferred handle.
///
/// Used for one-way registry sends (`reply_handle == 0`) and for a payload
/// longer than the receive buffer, so neither path retains handles until
/// service exit. Returns how many handles were closed.
pub fn close_undispatched<F: FnMut(u64)>(
    reply_handle: Option<u64>,
    handles: &[u64],
    handle_count: u32,
    mut close: F,
) -> usize {
    let mut closed = 0usize;
    if let Some(reply) = reply_handle.filter(|&reply| reply != 0) {
        close(reply);
        closed += 1;
    }
    let received = received_handle_count(handle_count, handles.len());
    closed += close_received_handles(handles, received, &mut close);
    closed
}

#[cfg(test)]
mod tests {
    use super::{close_received_handles, close_undispatched, received_handle_count};
    use std::vec;
    use std::vec::Vec;

    #[test]
    fn received_count_is_clamped_to_capacity() {
        assert_eq!(received_handle_count(0, 4), 0);
        assert_eq!(received_handle_count(1, 4), 1);
        assert_eq!(received_handle_count(4, 4), 4);
        assert_eq!(received_handle_count(9, 4), 4);
    }

    #[test]
    fn every_received_handle_is_closed_once() {
        let handles = [0x10u64, 0x11, 0x12, 0x13];
        let mut closed = Vec::new();
        let count = close_received_handles(&handles, 4, |handle| closed.push(handle));
        assert_eq!(count, 4);
        assert_eq!(closed, vec![0x10, 0x11, 0x12, 0x13]);
    }

    #[test]
    fn zero_and_unreceived_slots_are_not_closed() {
        let handles = [0u64, 0x21, 0, 0x22];
        let mut closed = Vec::new();
        let count = close_received_handles(&handles, 3, |handle| closed.push(handle));
        assert_eq!(count, 1);
        assert_eq!(closed, vec![0x21]);

        let mut none = Vec::new();
        assert_eq!(
            close_received_handles(&handles, 0, |handle| none.push(handle)),
            0
        );
        assert!(none.is_empty());
    }

    #[test]
    fn one_way_request_closes_every_received_handle() {
        let handles = [0x31u64, 0x32, 0, 0x33];
        let mut closed = Vec::new();
        let count = close_undispatched(None, &handles, 9, |handle| closed.push(handle));
        assert_eq!(count, 3);
        assert_eq!(closed, vec![0x31, 0x32, 0x33]);
    }

    #[test]
    fn oversized_request_closes_reply_and_received_handles() {
        let handles = [0x41u64, 0x42];
        let mut closed = Vec::new();
        let count = close_undispatched(Some(0x40), &handles, 2, |handle| closed.push(handle));
        assert_eq!(count, 3);
        assert_eq!(closed, vec![0x40, 0x41, 0x42]);

        let mut none = Vec::new();
        assert_eq!(
            close_undispatched(Some(0), &handles, 0, |handle| none.push(handle)),
            0
        );
        assert!(none.is_empty());
    }
}
