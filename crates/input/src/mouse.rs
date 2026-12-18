//! PS/2 mouse packet decoding and pointer event queueing.
//!
//! This module is hardware-independent: it performs no port I/O. A kernel
//! driver sends each byte read from the i8042 auxiliary port to
//! [`MouseDecoder::decode`] and stores completed [`PointerEvent`] values in a
//! [`PointerQueue`].
//!
//! # Packet format
//!
//! Standard PS/2 mice send three-byte packets:
//!
//! - byte 0: left/right/middle button bits (bits 0..=2), a mandatory sync bit
//!   (bit 3, always one), X/Y sign bits (bits 4 and 5) and X/Y overflow bits
//!   (bits 6 and 7);
//! - byte 1: X movement low eight bits;
//! - byte 2: Y movement low eight bits.
//!
//! X and Y are signed 9-bit values. The PS/2 Y axis is positive upward; this
//! module reports screen-space movement, so positive `dy` moves down.
//!
//! IntelliMouse-compatible devices add a fourth byte with a signed four-bit
//! vertical wheel delta in bits 0..=3. Wheel mode is explicit because a
//! standard three-byte device never sends that fourth byte.

/// Left mouse button bit in [`PointerEvent::buttons`].
pub const BUTTON_LEFT: u8 = 1 << 0;

/// Right mouse button bit in [`PointerEvent::buttons`].
pub const BUTTON_RIGHT: u8 = 1 << 1;

/// Middle mouse button bit in [`PointerEvent::buttons`].
pub const BUTTON_MIDDLE: u8 = 1 << 2;

/// A decoded pointer movement or button change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerEvent {
    /// Horizontal movement in screen pixels; positive is right.
    pub dx: i16,
    /// Vertical movement in screen pixels; positive is down.
    pub dy: i16,
    /// Current button state bit mask (`BUTTON_*`).
    pub buttons: u8,
    /// Signed vertical wheel delta; zero when wheel reporting is disabled.
    pub wheel: i8,
}

/// Result of feeding one byte to [`MouseDecoder::decode`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MouseDecodeOutcome {
    /// The byte was stored or consumed; no complete event is ready.
    None,
    /// A complete, valid packet was decoded.
    Event(PointerEvent),
    /// A first byte had its sync bit clear and was discarded.
    InvalidSync,
    /// A complete packet reported an X or Y overflow and was discarded.
    Overflow,
}

const SYNC_BIT: u8 = 0x08;
const BUTTON_MASK: u8 = 0x07;
const X_SIGN_BIT: u8 = 0x10;
const Y_SIGN_BIT: u8 = 0x20;
const X_OVERFLOW_BIT: u8 = 0x40;
const Y_OVERFLOW_BIT: u8 = 0x80;
const STANDARD_PACKET_BYTES: usize = 3;
const WHEEL_PACKET_BYTES: usize = 4;

/// Stateful PS/2 mouse packet decoder.
#[derive(Clone, Copy, Debug)]
pub struct MouseDecoder {
    buffer: [u8; WHEEL_PACKET_BYTES],
    index: usize,
    wheel_enabled: bool,
    buttons: u8,
    packets: u64,
    invalid_packets: u64,
    overflow_packets: u64,
}

impl MouseDecoder {
    /// Creates a three-byte packet decoder with wheel reporting disabled.
    pub const fn new() -> Self {
        Self {
            buffer: [0; WHEEL_PACKET_BYTES],
            index: 0,
            wheel_enabled: false,
            buttons: 0,
            packets: 0,
            invalid_packets: 0,
            overflow_packets: 0,
        }
    }

    /// Creates a decoder with optional four-byte wheel reporting.
    pub const fn with_wheel(enabled: bool) -> Self {
        let mut decoder = Self::new();
        decoder.wheel_enabled = enabled;
        decoder
    }

    /// Enables or disables four-byte wheel packets.
    ///
    /// Changing the packet length discards any partial packet so bytes from
    /// the old format cannot be combined with bytes from the new format.
    pub fn set_wheel(&mut self, enabled: bool) {
        if self.wheel_enabled != enabled {
            self.wheel_enabled = enabled;
            self.discard_partial_packet();
        }
    }

    /// Discards any partial packet and clears the cached button state.
    ///
    /// The cumulative diagnostic counters and the wheel mode are preserved.
    pub fn reset(&mut self) {
        self.discard_partial_packet();
        self.buttons = 0;
    }

    fn discard_partial_packet(&mut self) {
        self.buffer = [0; WHEEL_PACKET_BYTES];
        self.index = 0;
    }

    fn packet_length(&self) -> usize {
        if self.wheel_enabled {
            WHEEL_PACKET_BYTES
        } else {
            STANDARD_PACKET_BYTES
        }
    }

    /// Feeds one byte from the mouse port and returns the decode outcome.
    ///
    /// A byte with a clear sync bit is rejected as [`MouseDecodeOutcome::InvalidSync`]
    /// only when it is expected to start a packet. Once a valid first byte is
    /// accepted, the remaining packet bytes are collected before overflow
    /// flags are evaluated so a discarded packet never leaves orphaned bytes
    /// that would be misread as the next packet's header.
    pub fn decode(&mut self, byte: u8) -> MouseDecodeOutcome {
        if self.index == 0 && byte & SYNC_BIT == 0 {
            self.invalid_packets = self.invalid_packets.saturating_add(1);
            return MouseDecodeOutcome::InvalidSync;
        }

        self.buffer[self.index] = byte;
        self.index += 1;

        if self.index < self.packet_length() {
            return MouseDecodeOutcome::None;
        }

        let packet = self.buffer;
        self.discard_partial_packet();
        self.packets = self.packets.saturating_add(1);

        if packet[0] & (X_OVERFLOW_BIT | Y_OVERFLOW_BIT) != 0 {
            self.overflow_packets = self.overflow_packets.saturating_add(1);
            return MouseDecodeOutcome::Overflow;
        }

        let dx = sign_extend_9(packet[1], packet[0] & X_SIGN_BIT != 0);
        let raw_y = sign_extend_9(packet[2], packet[0] & Y_SIGN_BIT != 0);
        // PS/2 +Y points up; NOVA screen-space +Y points down.
        let dy = -raw_y;
        let buttons = packet[0] & BUTTON_MASK;
        let wheel = if self.wheel_enabled {
            sign_extend_4(packet[3] & 0x0f)
        } else {
            0
        };

        self.buttons = buttons;
        MouseDecodeOutcome::Event(PointerEvent {
            dx,
            dy,
            buttons,
            wheel,
        })
    }

    /// Returns the button state from the most recent valid packet.
    pub fn buttons(&self) -> u8 {
        self.buttons
    }

    /// Returns the number of complete packets processed, including overflows.
    pub fn packets(&self) -> u64 {
        self.packets
    }

    /// Returns the number of rejected sync bytes.
    pub fn invalid_packets(&self) -> u64 {
        self.invalid_packets
    }

    /// Returns the number of complete packets discarded because of overflow.
    pub fn overflow_packets(&self) -> u64 {
        self.overflow_packets
    }
}

impl Default for MouseDecoder {
    fn default() -> Self {
        Self::new()
    }
}

fn sign_extend_9(low: u8, negative: bool) -> i16 {
    let raw = i16::from(low) | if negative { 0x0100 } else { 0 };
    if negative { raw - 0x0200 } else { raw }
}

fn sign_extend_4(raw: u8) -> i8 {
    let value = raw & 0x0f;
    if value & 0x08 != 0 {
        (value as i8).wrapping_sub(16)
    } else {
        value as i8
    }
}

const EMPTY_EVENT: PointerEvent = PointerEvent {
    dx: 0,
    dy: 0,
    buttons: 0,
    wheel: 0,
};

/// Bounded FIFO queue of pointer events.
///
/// A full queue drops the newest event and increments the overflow counter.
#[derive(Clone, Copy, Debug)]
pub struct PointerQueue<const CAPACITY: usize> {
    events: [PointerEvent; CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
    overflow: u64,
}

impl<const CAPACITY: usize> PointerQueue<CAPACITY> {
    /// Creates an empty pointer queue.
    pub const fn new() -> Self {
        Self {
            events: [EMPTY_EVENT; CAPACITY],
            head: 0,
            tail: 0,
            len: 0,
            overflow: 0,
        }
    }

    /// Pushes one event at the tail.
    ///
    /// Returns `false` and counts an overflow when the queue is full. A
    /// zero-capacity queue rejects every event.
    pub fn push(&mut self, event: PointerEvent) -> bool {
        if CAPACITY == 0 || self.len == CAPACITY {
            self.overflow = self.overflow.saturating_add(1);
            return false;
        }

        self.events[self.tail] = event;
        self.tail = (self.tail + 1) % CAPACITY;
        self.len += 1;
        true
    }

    /// Removes and returns the oldest event.
    pub fn pop(&mut self) -> Option<PointerEvent> {
        if self.len == 0 {
            return None;
        }

        let event = self.events[self.head];
        self.head = (self.head + 1) % CAPACITY;
        self.len -= 1;
        Some(event)
    }

    /// Returns the number of queued events.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no event is queued.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the queue capacity.
    pub const fn capacity(&self) -> usize {
        CAPACITY
    }

    /// Removes all queued events while preserving the overflow counter.
    pub fn clear(&mut self) {
        self.head = 0;
        self.tail = 0;
        self.len = 0;
    }

    /// Returns the number of events dropped because the queue was full.
    pub fn overflow_count(&self) -> u64 {
        self.overflow
    }
}

impl<const CAPACITY: usize> Default for PointerQueue<CAPACITY> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(decoder: &mut MouseDecoder, bytes: &[u8]) -> MouseDecodeOutcome {
        let mut outcome = MouseDecodeOutcome::None;
        for (index, &byte) in bytes.iter().enumerate() {
            outcome = decoder.decode(byte);
            if index + 1 < bytes.len() {
                assert_eq!(outcome, MouseDecodeOutcome::None);
            }
        }
        outcome
    }

    fn event(dx: i16, dy: i16, buttons: u8, wheel: i8) -> PointerEvent {
        PointerEvent {
            dx,
            dy,
            buttons,
            wheel,
        }
    }

    #[test]
    fn movement_right_and_up_maps_to_positive_dx_and_negative_dy() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x08, 10, 5]),
            MouseDecodeOutcome::Event(event(10, -5, 0, 0))
        );
        assert_eq!(decoder.packets(), 1);
        assert_eq!(decoder.invalid_packets(), 0);
        assert_eq!(decoder.overflow_packets(), 0);
    }

    #[test]
    fn movement_left_and_down_maps_to_negative_dx_and_positive_dy() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x38, 0xfd, 0xf9]),
            MouseDecodeOutcome::Event(event(-3, 7, 0, 0))
        );
    }

    #[test]
    fn sign_extension_covers_full_9_bit_range() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x18, 0x00, 0xff]),
            MouseDecodeOutcome::Event(event(-256, -255, 0, 0))
        );
        assert_eq!(
            feed(&mut decoder, &[0x28, 0xff, 0x00]),
            MouseDecodeOutcome::Event(event(255, 256, 0, 0))
        );
        assert_eq!(
            feed(&mut decoder, &[0x08, 0x00, 0x00]),
            MouseDecodeOutcome::Event(event(0, 0, 0, 0))
        );
    }

    #[test]
    fn left_right_middle_buttons_and_combined_motion() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x08 | BUTTON_LEFT, 4, 2]),
            MouseDecodeOutcome::Event(event(4, -2, BUTTON_LEFT, 0))
        );
        assert_eq!(decoder.buttons(), BUTTON_LEFT);
        assert_eq!(
            feed(
                &mut decoder,
                &[0x08 | BUTTON_LEFT | BUTTON_RIGHT | BUTTON_MIDDLE, 1, 1]
            ),
            MouseDecodeOutcome::Event(event(1, -1, BUTTON_LEFT | BUTTON_RIGHT | BUTTON_MIDDLE, 0))
        );
        assert_eq!(
            decoder.buttons(),
            BUTTON_LEFT | BUTTON_RIGHT | BUTTON_MIDDLE
        );
    }

    #[test]
    fn button_press_and_release_packets() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x08 | BUTTON_RIGHT, 0, 0]),
            MouseDecodeOutcome::Event(event(0, 0, BUTTON_RIGHT, 0))
        );
        assert_eq!(
            feed(&mut decoder, &[0x08, 0, 0]),
            MouseDecodeOutcome::Event(event(0, 0, 0, 0))
        );
        assert_eq!(decoder.buttons(), 0);
    }

    #[test]
    fn invalid_sync_byte_is_rejected_and_next_packet_resynchronizes() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(decoder.decode(0x00), MouseDecodeOutcome::InvalidSync);
        assert_eq!(decoder.decode(0x07), MouseDecodeOutcome::InvalidSync);
        assert_eq!(decoder.invalid_packets(), 2);
        assert_eq!(
            feed(&mut decoder, &[0x08, 3, 4]),
            MouseDecodeOutcome::Event(event(3, -4, 0, 0))
        );
        assert_eq!(decoder.packets(), 1);
        assert_eq!(decoder.invalid_packets(), 2);
    }

    #[test]
    fn overflow_packet_is_discarded_without_changing_buttons() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x08 | BUTTON_LEFT, 1, 1]),
            MouseDecodeOutcome::Event(event(1, -1, BUTTON_LEFT, 0))
        );
        assert_eq!(
            feed(&mut decoder, &[0x08 | BUTTON_RIGHT | X_OVERFLOW_BIT, 9, 9]),
            MouseDecodeOutcome::Overflow
        );
        assert_eq!(decoder.buttons(), BUTTON_LEFT);
        assert_eq!(decoder.packets(), 2);
        assert_eq!(decoder.overflow_packets(), 1);
        assert_eq!(
            feed(&mut decoder, &[0x08 | Y_OVERFLOW_BIT, 0, 0]),
            MouseDecodeOutcome::Overflow
        );
        assert_eq!(decoder.overflow_packets(), 2);
        assert_eq!(
            feed(&mut decoder, &[0x08, 2, 2]),
            MouseDecodeOutcome::Event(event(2, -2, 0, 0))
        );
    }

    #[test]
    fn wheel_packets_decode_signed_vertical_nibble() {
        let mut decoder = MouseDecoder::with_wheel(true);
        assert_eq!(
            feed(&mut decoder, &[0x08, 0, 0, 0x02]),
            MouseDecodeOutcome::Event(event(0, 0, 0, 2))
        );
        assert_eq!(
            feed(&mut decoder, &[0x08, 0, 0, 0xfe]),
            MouseDecodeOutcome::Event(event(0, 0, 0, -2))
        );
        assert_eq!(
            feed(&mut decoder, &[0x08, 0, 0, 0x07]),
            MouseDecodeOutcome::Event(event(0, 0, 0, 7))
        );
        assert_eq!(
            feed(&mut decoder, &[0x08, 0, 0, 0xf8]),
            MouseDecodeOutcome::Event(event(0, 0, 0, -8))
        );
    }

    #[test]
    fn disabled_wheel_reports_zero_and_uses_three_byte_packets() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(
            feed(&mut decoder, &[0x08, 1, 2]),
            MouseDecodeOutcome::Event(event(1, -2, 0, 0))
        );
        assert_eq!(decoder.decode(0x03), MouseDecodeOutcome::InvalidSync);
        let mut decoder = MouseDecoder::with_wheel(true);
        decoder.set_wheel(false);
        assert_eq!(
            feed(&mut decoder, &[0x08, 1, 2]),
            MouseDecodeOutcome::Event(event(1, -2, 0, 0))
        );
    }

    #[test]
    fn set_wheel_discards_partial_packet() {
        let mut decoder = MouseDecoder::with_wheel(true);
        assert_eq!(decoder.decode(0x08), MouseDecodeOutcome::None);
        assert_eq!(decoder.decode(0x04), MouseDecodeOutcome::None);
        decoder.set_wheel(false);
        assert_eq!(
            feed(&mut decoder, &[0x08, 6, 7]),
            MouseDecodeOutcome::Event(event(6, -7, 0, 0))
        );
    }

    #[test]
    fn reset_discards_partial_packet_and_buttons_but_keeps_counters() {
        let mut decoder = MouseDecoder::new();
        assert_eq!(decoder.decode(0x00), MouseDecodeOutcome::InvalidSync);
        assert_eq!(
            feed(&mut decoder, &[0x08 | BUTTON_LEFT, 1, 1]),
            MouseDecodeOutcome::Event(event(1, -1, BUTTON_LEFT, 0))
        );
        decoder.decode(0x08);
        decoder.reset();
        assert_eq!(decoder.buttons(), 0);
        assert_eq!(decoder.packets(), 1);
        assert_eq!(decoder.invalid_packets(), 1);
        assert_eq!(
            feed(&mut decoder, &[0x08, 2, 3]),
            MouseDecodeOutcome::Event(event(2, -3, 0, 0))
        );
    }

    #[test]
    fn arbitrary_byte_streams_never_panic() {
        for wheel in [false, true] {
            let mut decoder = MouseDecoder::with_wheel(wheel);
            let mut state = 0x1234_5678u32;

            for _ in 0..100_000 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let byte = (state & 0xff) as u8;
                let _ = decoder.decode(byte);
            }
        }
    }

    #[test]
    fn queue_is_fifo_and_wraps_around() {
        let mut queue = PointerQueue::<3>::new();
        let first = event(1, 0, 0, 0);
        let second = event(2, 0, 0, 0);
        let third = event(3, 0, 0, 0);
        let fourth = event(4, 0, 0, 0);

        assert!(queue.push(first));
        assert!(queue.push(second));
        assert!(queue.push(third));
        assert_eq!(queue.pop(), Some(first));
        assert!(queue.push(fourth));
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.pop(), Some(second));
        assert_eq!(queue.pop(), Some(third));
        assert_eq!(queue.pop(), Some(fourth));
        assert!(queue.is_empty());
        assert_eq!(queue.pop(), None);
        assert_eq!(queue.overflow_count(), 0);
    }

    #[test]
    fn full_queue_drops_newest_and_counts_overflow() {
        let mut queue = PointerQueue::<2>::new();
        let first = event(1, 1, BUTTON_LEFT, 0);
        let second = event(2, 2, 0, 0);
        let dropped = event(3, 3, BUTTON_RIGHT, 0);

        assert!(queue.push(first));
        assert!(queue.push(second));
        assert!(!queue.push(dropped));
        assert_eq!(queue.overflow_count(), 1);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.pop(), Some(first));
        assert_eq!(queue.pop(), Some(second));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn queue_clear_preserves_overflow_count() {
        let mut queue = PointerQueue::<1>::new();
        let first = event(1, 0, 0, 0);
        assert!(queue.push(first));
        assert!(!queue.push(first));
        queue.clear();
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
        assert_eq!(queue.pop(), None);
        assert_eq!(queue.overflow_count(), 1);
    }

    #[test]
    fn zero_capacity_queue_accepts_nothing() {
        let mut queue = PointerQueue::<0>::new();
        let first = event(1, 2, BUTTON_MIDDLE, -1);

        assert_eq!(queue.capacity(), 0);
        assert!(queue.is_empty());
        assert!(!queue.push(first));
        assert!(!queue.push(first));
        assert_eq!(queue.overflow_count(), 2);
        assert_eq!(queue.pop(), None);
        assert_eq!(queue.len(), 0);
    }
}
