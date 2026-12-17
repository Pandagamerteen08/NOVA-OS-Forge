//! Host-testable NOVA audio core.
//!
//! This crate contains hardware-independent audio policy and format logic:
//!
//! - strict PCM16 WAV parsing and encoding;
//! - bounded format conversion, linear resampling and a 16-bit 48 kHz stereo
//!   mixer;
//! - per-application playback/capture grants and recording-indicator state;
//! - startup-chime policy;
//! - a synthetic Intel HDA controller, stream and endpoint model.
//!
//! It performs no MMIO, no allocation, no `unsafe` operation and no hardware
//! access. The HDA model is a host-tested register and state machine only; it
//! is not evidence of real QEMU or physical playback.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod hda;
pub mod mixer;
pub mod policy;
pub mod wav;

pub const MODULE_NAME: &str = "audio";

/// Canonical output sample rate in hertz.
pub const TARGET_SAMPLE_RATE: u32 = 48_000;
/// Canonical output channel count.
pub const TARGET_CHANNELS: u16 = 2;
/// Canonical output sample width in bits.
pub const TARGET_BITS_PER_SAMPLE: u16 = 16;
