#![no_std]

//! Host-testable timer values.
//!
//! This crate currently holds the 8254 programmable interval timer (PIT)
//! divisor calculation and command byte. It executes no I/O instruction.

/// Input clock of the 8254 PIT.
pub const PIT_INPUT_HZ: u32 = 1_193_182;

/// Smallest accepted PIT frequency.
pub const PIT_MIN_HZ: u32 = 19;

/// Largest accepted PIT frequency.
pub const PIT_MAX_HZ: u32 = PIT_INPUT_HZ;

/// A rejected timer value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeError {
    /// The requested frequency is zero.
    ZeroFrequency,
    /// The requested frequency is too low for a 16-bit divisor.
    FrequencyTooLow,
}

impl TimeError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ZeroFrequency => "the timer frequency is zero",
            Self::FrequencyTooLow => "the timer frequency is too low",
        }
    }
}

/// Returns the PIT command byte for channel 0, mode 2, 16-bit binary count.
///
/// Mode 2 is a rate generator. The command uses access mode `lobyte/hibyte`.
pub const fn pit_rate_generator_command() -> u8 {
    0x36
}

/// Returns the 16-bit divisor for one PIT frequency.
///
/// The result is rounded to the nearest integer. Frequencies below
/// [`PIT_MIN_HZ`] are rejected because their divisor does not fit.
pub fn pit_divisor(hz: u32) -> Result<u16, TimeError> {
    if hz == 0 {
        return Err(TimeError::ZeroFrequency);
    }

    let divisor = (PIT_INPUT_HZ + hz / 2) / hz;

    if divisor == 0 || divisor > u16::MAX as u32 {
        return Err(TimeError::FrequencyTooLow);
    }

    Ok(divisor as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_the_100_hz_divisor() {
        assert_eq!(pit_divisor(100), Ok(11_932));
    }

    #[test]
    fn computes_the_1000_hz_divisor() {
        assert_eq!(pit_divisor(1000), Ok(1193));
    }

    #[test]
    fn rejects_a_zero_frequency() {
        assert_eq!(pit_divisor(0), Err(TimeError::ZeroFrequency));
    }

    #[test]
    fn rejects_a_frequency_below_the_minimum() {
        assert_eq!(pit_divisor(18), Err(TimeError::FrequencyTooLow));
    }

    #[test]
    fn uses_the_rate_generator_command() {
        assert_eq!(pit_rate_generator_command(), 0x36);
        assert_eq!(PIT_MIN_HZ, 19);
    }
}
