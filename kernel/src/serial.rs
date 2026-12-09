#![allow(dead_code)]

//! NOVA OS early serial communication.
//!
//! Initial hardware interface: 16550-compatible UART.
//! Initial serial port: COM1 (0x3F8).
//!
//! This module provides early boot diagnostics before
//! the full NOVA device-driver framework is available.

use core::arch::asm;

const COM1: u16 = 0x3F8;

const DATA: u16 = COM1;
const INTERRUPT_ENABLE: u16 = COM1 + 1;
const FIFO_CONTROL: u16 = COM1 + 2;
const LINE_CONTROL: u16 = COM1 + 3;
const MODEM_CONTROL: u16 = COM1 + 4;
const LINE_STATUS: u16 = COM1 + 5;

/// Writes one byte to an x86 I/O port.
unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
}

/// Reads one byte from an x86 I/O port.
unsafe fn inb(port: u16) -> u8 {
    let value: u8;

    unsafe {
        asm!(
            "in al, dx",
            in("dx") port,
            out("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }

    value
}

/// Initializes the COM1 UART.
pub unsafe fn initialize() {
    unsafe {
        // Disable UART interrupts.
        outb(INTERRUPT_ENABLE, 0x00);

        // Enable divisor latch access.
        outb(LINE_CONTROL, 0x80);

        // Set baud rate to 38400.
        outb(DATA, 0x03);
        outb(INTERRUPT_ENABLE, 0x00);

        // 8 data bits, no parity, one stop bit.
        outb(LINE_CONTROL, 0x03);

        // Enable and clear FIFO buffers.
        outb(FIFO_CONTROL, 0xC7);

        // Enable modem control outputs.
        outb(MODEM_CONTROL, 0x0B);
    }
}

/// Checks whether the UART can transmit a byte.
fn transmitter_ready() -> bool {
    unsafe { (inb(LINE_STATUS) & 0x20) != 0 }
}

/// Writes one byte to COM1.
///
/// Returns false if the transmitter does not become ready
/// within the polling limit.
pub unsafe fn write_byte(byte: u8) -> bool {
    let mut attempts = 0u32;

    while !transmitter_ready() {
        attempts += 1;

        if attempts >= 1_000_000 {
            return false;
        }
    }

    unsafe {
        outb(DATA, byte);
    }

    true
}

/// Writes a string to COM1.
pub unsafe fn write_string(message: &str) {
    for byte in message.bytes() {
        if byte == b'\n' {
            if !unsafe { write_byte(b'\r') } {
                return;
            }
        }

        if !unsafe { write_byte(byte) } {
            return;
        }
    }
}

/// Writes a string followed by a newline.
pub unsafe fn write_line(message: &str) {
    unsafe {
        write_string(message);
        write_string("\n");
    }
}
