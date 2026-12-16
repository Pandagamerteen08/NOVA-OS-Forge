#![no_std]

//! Host-testable timer values.
//!
//! This crate holds the 8254 programmable interval timer (PIT) model, the
//! PIT calibration divisor and the arithmetic that turns measured clock counts
//! into a frequency and a local APIC timer count. It executes no I/O
//! instruction.

/// Input clock of the 8254 PIT.
pub const PIT_INPUT_HZ: u32 = 1_193_182;

/// Smallest accepted PIT frequency.
pub const PIT_MIN_HZ: u32 = 19;

/// Largest accepted PIT frequency.
pub const PIT_MAX_HZ: u32 = PIT_INPUT_HZ;

/// Calibration window used with PIT channel 2.
pub const PIT_CALIBRATION_MICROS: u32 = 50_000;

/// Longest calibration window that fits the 16-bit PIT divisor.
pub const PIT_CALIBRATION_MAX_MICROS: u32 = 54_900;

/// A rejected timer value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeError {
    /// The requested frequency is zero.
    ZeroFrequency,
    /// The requested frequency is too low for a 16-bit divisor.
    FrequencyTooLow,
    /// The requested frequency is above the PIT input clock.
    FrequencyTooHigh,
    /// The measurement window is zero.
    ZeroInterval,
    /// The measurement window is too short to produce a divisor.
    IntervalTooShort,
    /// The measurement window does not fit the 16-bit PIT divisor.
    IntervalTooLong,
    /// The measured count is zero.
    ZeroTicks,
    /// The computed value does not fit the target field.
    CounterOverflow,
}

impl TimeError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ZeroFrequency => "the timer frequency is zero",
            Self::FrequencyTooLow => "the timer frequency is too low",
            Self::FrequencyTooHigh => "the timer frequency is above the PIT input clock",
            Self::ZeroInterval => "the measurement window is zero",
            Self::IntervalTooShort => "the measurement window is too short",
            Self::IntervalTooLong => "the measurement window is too long",
            Self::ZeroTicks => "the measured count is zero",
            Self::CounterOverflow => "the timer value does not fit its field",
        }
    }
}

/// Returns the PIT command byte for channel 0, mode 2, 16-bit binary count.
///
/// Mode 2 is a rate generator. The command uses access mode `lobyte/hibyte`.
pub const fn pit_rate_generator_command() -> u8 {
    0x36
}

/// Returns the PIT command byte for the channel 2 calibration one-shot.
///
/// Channel 2, access mode `lobyte/hibyte`, mode 0 (interrupt on terminal
/// count). OUT goes high when the count reaches zero.
pub const fn pit_calibration_command() -> u8 {
    0xb0
}

/// Returns the 16-bit divisor for one PIT frequency.
///
/// The result is rounded to the nearest integer. Frequencies below
/// [`PIT_MIN_HZ`] are rejected because their divisor does not fit, and
/// frequencies above [`PIT_MAX_HZ`] are rejected because the PIT cannot count
/// faster than its input clock.
pub fn pit_divisor(hz: u32) -> Result<u16, TimeError> {
    if hz == 0 {
        return Err(TimeError::ZeroFrequency);
    }

    if hz > PIT_MAX_HZ {
        return Err(TimeError::FrequencyTooHigh);
    }

    let divisor = (PIT_INPUT_HZ + hz / 2) / hz;

    if divisor == 0 || divisor > u16::MAX as u32 {
        return Err(TimeError::FrequencyTooLow);
    }

    Ok(divisor as u16)
}

/// Returns the PIT channel 2 divisor for a calibration window.
///
/// The window must be short enough for the 16-bit down counter.
pub fn pit_calibration_divisor(window_micros: u32) -> Result<u16, TimeError> {
    if window_micros == 0 {
        return Err(TimeError::ZeroInterval);
    }

    let ticks = u64::from(PIT_INPUT_HZ) * u64::from(window_micros) / 1_000_000;

    if ticks == 0 {
        return Err(TimeError::IntervalTooShort);
    }

    if ticks > u64::from(u16::MAX) {
        return Err(TimeError::IntervalTooLong);
    }

    Ok(ticks as u16)
}

/// Returns a frequency from a measured count over a window.
///
/// `ticks` is the number of clock edges observed during `window_micros`.
pub fn hz_from_ticks(ticks: u64, window_micros: u32) -> Result<u64, TimeError> {
    if ticks == 0 {
        return Err(TimeError::ZeroTicks);
    }

    if window_micros == 0 {
        return Err(TimeError::ZeroInterval);
    }

    let hz = u128::from(ticks) * 1_000_000 / u128::from(window_micros);

    if hz == 0 || hz > u128::from(u64::MAX) {
        return Err(TimeError::CounterOverflow);
    }

    Ok(hz as u64)
}

/// Returns the timer count for one scheduler tick.
///
/// The result is rounded to the nearest count and must fit the 32-bit local
/// APIC initial-count register.
pub fn counts_per_tick(clock_hz: u64, tick_hz: u32) -> Result<u32, TimeError> {
    if clock_hz == 0 {
        return Err(TimeError::ZeroTicks);
    }

    if tick_hz == 0 {
        return Err(TimeError::ZeroFrequency);
    }

    let counts = (u128::from(clock_hz) + u128::from(tick_hz) / 2) / u128::from(tick_hz);

    if counts == 0 || counts > u128::from(u32::MAX) {
        return Err(TimeError::CounterOverflow);
    }

    Ok(counts as u32)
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
    fn rejects_a_frequency_above_the_maximum() {
        assert_eq!(pit_divisor(PIT_INPUT_HZ), Ok(1));
        assert_eq!(
            pit_divisor(PIT_MAX_HZ + 1),
            Err(TimeError::FrequencyTooHigh)
        );
        assert_eq!(pit_divisor(2_000_000), Err(TimeError::FrequencyTooHigh));
    }

    #[test]
    fn uses_the_rate_generator_command() {
        assert_eq!(pit_rate_generator_command(), 0x36);
        assert_eq!(PIT_MIN_HZ, 19);
    }

    #[test]
    fn computes_the_calibration_divisor() {
        assert_eq!(pit_calibration_divisor(50_000), Ok(59_659));
        assert_eq!(pit_calibration_command(), 0xb0);
    }

    #[test]
    fn rejects_bad_calibration_windows() {
        assert_eq!(pit_calibration_divisor(0), Err(TimeError::ZeroInterval));
        assert_eq!(
            pit_calibration_divisor(55_000),
            Err(TimeError::IntervalTooLong)
        );
    }

    #[test]
    fn computes_a_frequency_from_ticks() {
        assert_eq!(hz_from_ticks(1_000_000, 10_000), Ok(100_000_000));
        assert_eq!(hz_from_ticks(50_000_000, 50_000), Ok(1_000_000_000));
    }

    #[test]
    fn rejects_bad_frequency_inputs() {
        assert_eq!(hz_from_ticks(0, 10_000), Err(TimeError::ZeroTicks));
        assert_eq!(hz_from_ticks(1, 0), Err(TimeError::ZeroInterval));
    }

    #[test]
    fn computes_counts_for_one_tick() {
        assert_eq!(counts_per_tick(6_250_000, 100), Ok(62_500));
        assert_eq!(counts_per_tick(100_000_000, 1000), Ok(100_000));
    }

    #[test]
    fn rejects_bad_tick_inputs() {
        assert_eq!(counts_per_tick(0, 100), Err(TimeError::ZeroTicks));
        assert_eq!(counts_per_tick(1_000, 0), Err(TimeError::ZeroFrequency));
        assert_eq!(
            counts_per_tick(u64::from(u32::MAX) + 1, 1),
            Err(TimeError::CounterOverflow)
        );
    }

    #[test]
    fn reports_clear_error_descriptions() {
        assert_eq!(
            TimeError::ZeroTicks.description(),
            "the measured count is zero"
        );
        assert_eq!(
            TimeError::CounterOverflow.description(),
            "the timer value does not fit its field"
        );
    }
}
