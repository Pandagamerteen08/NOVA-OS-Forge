//! Bounded PCM conversion, linear resampling and stereo mixing.
//!
//! Everything here operates on caller-provided slices. No heap allocation and
//! no `unsafe` are used. Input buffers are validated before any sample is read.

use crate::TARGET_SAMPLE_RATE;

/// Largest output block accepted by one mixer call.
pub const MAX_MIX_FRAMES: usize = 1024;
/// Largest number of simultaneous sources in one mixer call.
pub const MAX_MIX_STREAMS: usize = 16;
/// Lowest accepted input sample rate.
pub const MIN_INPUT_SAMPLE_RATE: u32 = 8_000;
/// Highest accepted input sample rate.
pub const MAX_INPUT_SAMPLE_RATE: u32 = 192_000;

/// One stereo frame in signed 16-bit PCM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StereoFrame {
    pub left: i16,
    pub right: i16,
}

impl StereoFrame {
    /// Silent stereo frame.
    pub const SILENCE: Self = Self { left: 0, right: 0 };

    /// Creates a stereo frame.
    pub const fn new(left: i16, right: i16) -> Self {
        Self { left, right }
    }
}

/// Input sample encoding accepted by the converter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SampleFormat {
    /// Unsigned 8-bit PCM (silence at 128).
    Pcm8Unsigned,
    /// Signed 16-bit little-endian PCM.
    Pcm16,
    /// Signed 24-bit little-endian PCM.
    Pcm24,
}

impl SampleFormat {
    /// Bytes occupied by one sample in this encoding.
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::Pcm8Unsigned => 1,
            Self::Pcm16 => 2,
            Self::Pcm24 => 3,
        }
    }
}

/// Input channel layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelLayout {
    /// One channel, duplicated to both stereo outputs.
    Mono,
    /// Left and right channels.
    Stereo,
}

impl ChannelLayout {
    /// Number of interleaved channels.
    pub const fn channels(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }
}

/// Format of one raw PCM stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamFormat {
    pub sample_format: SampleFormat,
    pub layout: ChannelLayout,
    pub sample_rate: u32,
}

impl StreamFormat {
    /// Bytes occupied by one complete frame.
    pub fn frame_bytes(&self) -> Result<usize, MixError> {
        self.sample_format
            .bytes_per_sample()
            .checked_mul(self.layout.channels())
            .ok_or(MixError::Overflow)
    }
}

/// A rejected conversion or mix operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MixError {
    /// Volume percentages must be 0 through 100.
    InvalidVolume,
    /// The sample rate is outside the supported range.
    RateOutOfRange,
    /// A raw buffer does not contain a whole number of frames.
    InvalidBufferLength,
    /// A frame index is outside the raw buffer.
    FrameOutOfRange,
    /// The destination slice is too small.
    OutputTooSmall,
    /// The destination block exceeds [`MAX_MIX_FRAMES`].
    TooManyFrames,
    /// The source list exceeds [`MAX_MIX_STREAMS`].
    TooManyStreams,
    /// Checked size arithmetic overflowed.
    Overflow,
}

/// Volume percentage from 0 to 100.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Volume(u8);

impl Volume {
    /// Full volume.
    pub const MAX: Self = Self(100);
    /// Muted volume.
    pub const ZERO: Self = Self(0);

    /// Creates a checked volume percentage.
    pub fn from_percent(percent: u8) -> Result<Self, MixError> {
        if percent > 100 {
            Err(MixError::InvalidVolume)
        } else {
            Ok(Self(percent))
        }
    }

    /// Returns the percentage value.
    pub const fn percent(self) -> u8 {
        self.0
    }

    /// Returns true when the volume is zero.
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Scales one signed sample using checked integer arithmetic.
    pub fn apply(self, sample: i16) -> i16 {
        // i16 * 0..100 always fits in i32.
        let scaled = i32::from(sample) * i32::from(self.0);
        (scaled / 100) as i16
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self::MAX
    }
}

fn decode_sample(bytes: &[u8], offset: usize, format: SampleFormat) -> Result<i16, MixError> {
    match format {
        SampleFormat::Pcm8Unsigned => {
            let value = *bytes.get(offset).ok_or(MixError::FrameOutOfRange)?;
            Ok((i16::from(value) - 128) << 8)
        }
        SampleFormat::Pcm16 => {
            let end = offset.checked_add(2).ok_or(MixError::Overflow)?;
            let slice = bytes.get(offset..end).ok_or(MixError::FrameOutOfRange)?;
            Ok(i16::from_le_bytes([slice[0], slice[1]]))
        }
        SampleFormat::Pcm24 => {
            let end = offset.checked_add(3).ok_or(MixError::Overflow)?;
            let slice = bytes.get(offset..end).ok_or(MixError::FrameOutOfRange)?;
            let raw =
                i32::from(slice[0]) | (i32::from(slice[1]) << 8) | (i32::from(slice[2]) << 16);
            let signed = if raw & 0x0080_0000 != 0 {
                raw - 0x0100_0000
            } else {
                raw
            };
            Ok((signed >> 8) as i16)
        }
    }
}

/// Decodes one frame from a raw PCM buffer and converts it to stereo.
pub fn decode_pcm_frame(
    bytes: &[u8],
    format: StreamFormat,
    frame_index: usize,
) -> Result<StereoFrame, MixError> {
    let frame_bytes = format.frame_bytes()?;
    if !bytes.len().is_multiple_of(frame_bytes) {
        return Err(MixError::InvalidBufferLength);
    }
    let frame_count = bytes.len() / frame_bytes;
    if frame_index >= frame_count {
        return Err(MixError::FrameOutOfRange);
    }
    let frame_offset = frame_index
        .checked_mul(frame_bytes)
        .ok_or(MixError::Overflow)?;
    let sample_bytes = format.sample_format.bytes_per_sample();
    let left = decode_sample(bytes, frame_offset, format.sample_format)?;
    match format.layout {
        ChannelLayout::Mono => Ok(StereoFrame::new(left, left)),
        ChannelLayout::Stereo => {
            let right_offset = frame_offset
                .checked_add(sample_bytes)
                .ok_or(MixError::Overflow)?;
            let right = decode_sample(bytes, right_offset, format.sample_format)?;
            Ok(StereoFrame::new(left, right))
        }
    }
}

/// Converts a raw PCM buffer into caller-provided stereo frames.
///
/// Returns the number of frames written.
pub fn convert_pcm_to_stereo(
    bytes: &[u8],
    sample_format: SampleFormat,
    layout: ChannelLayout,
    output: &mut [StereoFrame],
) -> Result<usize, MixError> {
    let frame_bytes = sample_format
        .bytes_per_sample()
        .checked_mul(layout.channels())
        .ok_or(MixError::Overflow)?;
    if frame_bytes == 0 || !bytes.len().is_multiple_of(frame_bytes) {
        return Err(MixError::InvalidBufferLength);
    }
    let frame_count = bytes.len() / frame_bytes;
    if output.len() < frame_count {
        return Err(MixError::OutputTooSmall);
    }
    let format = StreamFormat {
        sample_format,
        layout,
        sample_rate: TARGET_SAMPLE_RATE,
    };
    for (index, slot) in output.iter_mut().take(frame_count).enumerate() {
        *slot = decode_pcm_frame(bytes, format, index)?;
    }
    Ok(frame_count)
}

/// Returns the number of whole output frames produced from `input_frames` at
/// `source_rate` when resampling to 48 kHz.
pub fn output_frames_for(input_frames: usize, source_rate: u32) -> Result<usize, MixError> {
    validate_rate(source_rate)?;
    if input_frames == 0 {
        return Ok(0);
    }
    let numer = (input_frames as u128)
        .checked_mul(u128::from(TARGET_SAMPLE_RATE))
        .ok_or(MixError::Overflow)?;
    let frames = numer / u128::from(source_rate);
    usize::try_from(frames).map_err(|_| MixError::Overflow)
}

fn validate_rate(source_rate: u32) -> Result<(), MixError> {
    if !(MIN_INPUT_SAMPLE_RATE..=MAX_INPUT_SAMPLE_RATE).contains(&source_rate) {
        return Err(MixError::RateOutOfRange);
    }
    Ok(())
}

/// Resamples stereo 16-bit frames linearly to 48 kHz.
///
/// The output length is [`output_frames_for`]. Samples beyond the last input
/// frame are held at the last frame. The caller must provide a destination of
/// at least that length.
pub fn resample_linear_to_48k(
    input: &[StereoFrame],
    source_rate: u32,
    output: &mut [StereoFrame],
) -> Result<usize, MixError> {
    let output_frames = output_frames_for(input.len(), source_rate)?;
    if output_frames == 0 {
        return Ok(0);
    }
    if output.len() < output_frames {
        return Err(MixError::OutputTooSmall);
    }
    let last_index = input.len() - 1;
    for (index, slot) in output.iter_mut().take(output_frames).enumerate() {
        let numer = (index as u128)
            .checked_mul(u128::from(source_rate))
            .ok_or(MixError::Overflow)?;
        let base = usize::try_from(numer / u128::from(TARGET_SAMPLE_RATE))
            .map_err(|_| MixError::Overflow)?;
        let remainder = (numer % u128::from(TARGET_SAMPLE_RATE)) as u64;
        let first_index = base.min(last_index);
        let second_index = base.saturating_add(1).min(last_index);
        let first = input[first_index];
        let second = input[second_index];
        if remainder == 0 || first_index == second_index {
            *slot = first;
        } else {
            let weight_first = 48_000u64 - remainder;
            let left = (i64::from(first.left) * weight_first as i64
                + i64::from(second.left) * remainder as i64)
                / i64::from(TARGET_SAMPLE_RATE);
            let right = (i64::from(first.right) * weight_first as i64
                + i64::from(second.right) * remainder as i64)
                / i64::from(TARGET_SAMPLE_RATE);
            *slot = StereoFrame::new(left as i16, right as i16);
        }
    }
    Ok(output_frames)
}

/// One mixed source. Inactive sources contribute silence and do not count as
/// underruns.
#[derive(Clone, Copy, Debug)]
pub struct MixSource<'a> {
    /// Stereo frames already converted to 48 kHz.
    pub samples: &'a [StereoFrame],
    /// Per-stream volume.
    pub volume: Volume,
    /// Whether this stream is active.
    pub active: bool,
}

/// Result counters for one mixer block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MixResult {
    /// Frames written to the destination.
    pub frames_written: usize,
    /// Frames that required clipping on at least one channel.
    pub clipped_frames: usize,
    /// Frames that were silent after mixing.
    pub silent_frames: usize,
}

/// Bounded stereo mixer with persistent master volume, mute and error counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mixer {
    master_volume: Volume,
    muted: bool,
    underruns: u64,
    overruns: u64,
}

impl Mixer {
    /// Creates a mixer at the requested master volume.
    pub const fn new(master_volume: Volume) -> Self {
        Self {
            master_volume,
            muted: false,
            underruns: 0,
            overruns: 0,
        }
    }

    /// Returns the master volume.
    pub const fn master_volume(&self) -> Volume {
        self.master_volume
    }

    /// Replaces the master volume.
    pub fn set_master_volume(&mut self, volume: Volume) {
        self.master_volume = volume;
    }

    /// Returns true when the master output is muted.
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    /// Sets or clears the master mute.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Number of mixer calls that had no active data or a short active stream.
    pub const fn underruns(&self) -> u64 {
        self.underruns
    }

    /// Number of rejected calls because a bounded limit was exceeded.
    pub const fn overruns(&self) -> u64 {
        self.overruns
    }

    /// Mixes active streams into `output`.
    ///
    /// Missing samples from a shorter active stream are treated as silence and
    /// increment the underrun counter once for the call. Inactive streams are
    /// ignored without an underrun. A muted mixer writes silence without
    /// clipping.
    pub fn mix(
        &mut self,
        output: &mut [StereoFrame],
        sources: &[MixSource<'_>],
    ) -> Result<MixResult, MixError> {
        if sources.len() > MAX_MIX_STREAMS {
            self.overruns = self.overruns.saturating_add(1);
            return Err(MixError::TooManyStreams);
        }
        if output.len() > MAX_MIX_FRAMES {
            self.overruns = self.overruns.saturating_add(1);
            return Err(MixError::TooManyFrames);
        }
        if output.is_empty() {
            return Ok(MixResult {
                frames_written: 0,
                clipped_frames: 0,
                silent_frames: 0,
            });
        }

        let mut any_active = false;
        let mut short_active = false;
        for source in sources {
            if source.active {
                any_active = true;
                if source.samples.len() < output.len() {
                    short_active = true;
                }
            }
        }
        if !any_active || short_active {
            self.underruns = self.underruns.saturating_add(1);
        }
        if !any_active {
            for frame in output.iter_mut() {
                *frame = StereoFrame::SILENCE;
            }
            return Ok(MixResult {
                frames_written: output.len(),
                clipped_frames: 0,
                silent_frames: output.len(),
            });
        }

        let master = i32::from(self.master_volume.percent());
        let mut clipped_frames = 0usize;
        let mut silent_frames = 0usize;

        for (index, slot) in output.iter_mut().enumerate() {
            if self.muted {
                *slot = StereoFrame::SILENCE;
                silent_frames += 1;
                continue;
            }
            let mut left = 0i32;
            let mut right = 0i32;
            for source in sources {
                if !source.active {
                    continue;
                }
                if let Some(frame) = source.samples.get(index) {
                    left += i32::from(source.volume.apply(frame.left));
                    right += i32::from(source.volume.apply(frame.right));
                }
            }
            left = (left * master) / 100;
            right = (right * master) / 100;

            let mut clipped = false;
            let out_left = if left > i32::from(i16::MAX) {
                clipped = true;
                i16::MAX
            } else if left < i32::from(i16::MIN) {
                clipped = true;
                i16::MIN
            } else {
                left as i16
            };
            let out_right = if right > i32::from(i16::MAX) {
                clipped = true;
                i16::MAX
            } else if right < i32::from(i16::MIN) {
                clipped = true;
                i16::MIN
            } else {
                right as i16
            };
            if clipped {
                clipped_frames += 1;
            }
            if out_left == 0 && out_right == 0 {
                silent_frames += 1;
            }
            *slot = StereoFrame::new(out_left, out_right);
        }

        Ok(MixResult {
            frames_written: output.len(),
            clipped_frames,
            silent_frames,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn ramp(frames: usize) -> Vec<StereoFrame> {
        (0..frames)
            .map(|index| StereoFrame::new(index as i16, -(index as i16)))
            .collect()
    }

    #[test]
    fn volume_checks_range_and_scales_samples() {
        assert_eq!(Volume::from_percent(101), Err(MixError::InvalidVolume));
        assert_eq!(Volume::from_percent(0), Ok(Volume::ZERO));
        assert_eq!(Volume::from_percent(100), Ok(Volume::MAX));
        let half = Volume::from_percent(50).expect("50");
        assert_eq!(half.percent(), 50);
        assert_eq!(half.apply(10_000), 5_000);
        assert_eq!(half.apply(-10_000), -5_000);
        assert_eq!(Volume::ZERO.apply(i16::MIN), 0);
        assert_eq!(Volume::MAX.apply(i16::MIN), i16::MIN);
        assert_eq!(Volume::MAX.apply(i16::MAX), i16::MAX);
        assert_eq!(Volume::default(), Volume::MAX);
        assert!(Volume::ZERO.is_zero());
    }

    #[test]
    fn decodes_8bit_unsigned_pcm() {
        let bytes = [0u8, 128, 255];
        let format = StreamFormat {
            sample_format: SampleFormat::Pcm8Unsigned,
            layout: ChannelLayout::Mono,
            sample_rate: 48_000,
        };
        assert_eq!(
            decode_pcm_frame(&bytes, format, 0),
            Ok(StereoFrame::new(-32768, -32768))
        );
        assert_eq!(
            decode_pcm_frame(&bytes, format, 1),
            Ok(StereoFrame::SILENCE)
        );
        let frame = decode_pcm_frame(&bytes, format, 2).expect("last");
        assert_eq!(frame, StereoFrame::new(32512, 32512));
        assert_eq!(
            decode_pcm_frame(&bytes, format, 3),
            Err(MixError::FrameOutOfRange)
        );
    }

    #[test]
    fn decodes_16bit_stereo_pcm() {
        let bytes = [0x00, 0x80, 0xFF, 0x7F, 0x34, 0x12, 0xFE, 0xFF];
        let format = StreamFormat {
            sample_format: SampleFormat::Pcm16,
            layout: ChannelLayout::Stereo,
            sample_rate: 48_000,
        };
        assert_eq!(
            decode_pcm_frame(&bytes, format, 0),
            Ok(StereoFrame::new(i16::MIN, i16::MAX))
        );
        assert_eq!(
            decode_pcm_frame(&bytes, format, 1),
            Ok(StereoFrame::new(0x1234, -2))
        );
        assert_eq!(format.frame_bytes(), Ok(4));
    }

    #[test]
    fn decodes_24bit_signed_pcm_with_sign_extension() {
        // +0x7FFFFF -> 32767, -0x800000 -> -32768, -0x010000 -> -256.
        let bytes = [0xFF, 0xFF, 0x7F, 0x00, 0x00, 0x80, 0x00, 0x00, 0xFF];
        let format = StreamFormat {
            sample_format: SampleFormat::Pcm24,
            layout: ChannelLayout::Mono,
            sample_rate: 48_000,
        };
        assert_eq!(
            decode_pcm_frame(&bytes, format, 0),
            Ok(StereoFrame::new(32767, 32767))
        );
        assert_eq!(
            decode_pcm_frame(&bytes, format, 1),
            Ok(StereoFrame::new(-32768, -32768))
        );
        assert_eq!(
            decode_pcm_frame(&bytes, format, 2),
            Ok(StereoFrame::new(-256, -256))
        );
    }

    #[test]
    fn rejects_partial_frames_and_small_output() {
        let format = StreamFormat {
            sample_format: SampleFormat::Pcm16,
            layout: ChannelLayout::Stereo,
            sample_rate: 48_000,
        };
        assert_eq!(
            decode_pcm_frame(&[0u8; 3], format, 0),
            Err(MixError::InvalidBufferLength)
        );
        let mut output = [StereoFrame::SILENCE; 1];
        assert_eq!(
            convert_pcm_to_stereo(
                &[0u8; 8],
                SampleFormat::Pcm16,
                ChannelLayout::Stereo,
                &mut output
            ),
            Err(MixError::OutputTooSmall)
        );
        assert_eq!(
            convert_pcm_to_stereo(
                &[0u8; 3],
                SampleFormat::Pcm16,
                ChannelLayout::Stereo,
                &mut output
            ),
            Err(MixError::InvalidBufferLength)
        );
    }

    #[test]
    fn converts_raw_stereo_and_mono_buffers() {
        let raw = [0x00, 0x10, 0x00, 0xF0, 0x00, 0x20, 0x00, 0xE0];
        let mut out = [StereoFrame::SILENCE; 2];
        let written =
            convert_pcm_to_stereo(&raw, SampleFormat::Pcm16, ChannelLayout::Stereo, &mut out)
                .expect("convert");
        assert_eq!(written, 2);
        assert_eq!(out[0], StereoFrame::new(0x1000, -0x1000));
        assert_eq!(out[1], StereoFrame::new(0x2000, -0x2000));

        let mono = [0x34, 0x12, 0xFE, 0xFF];
        let mut mono_out = [StereoFrame::SILENCE; 2];
        let written = convert_pcm_to_stereo(
            &mono,
            SampleFormat::Pcm16,
            ChannelLayout::Mono,
            &mut mono_out,
        )
        .expect("mono");
        assert_eq!(written, 2);
        assert_eq!(mono_out[0], StereoFrame::new(0x1234, 0x1234));
        assert_eq!(mono_out[1], StereoFrame::new(-2, -2));
    }

    #[test]
    fn output_frame_count_handles_ratios() {
        assert_eq!(output_frames_for(0, 48_000), Ok(0));
        assert_eq!(output_frames_for(10, 48_000), Ok(10));
        assert_eq!(output_frames_for(10, 24_000), Ok(20));
        assert_eq!(output_frames_for(10, 96_000), Ok(5));
        assert_eq!(output_frames_for(44_100, 44_100), Ok(48_000));
        assert_eq!(output_frames_for(1, 7_999), Err(MixError::RateOutOfRange));
        assert_eq!(output_frames_for(1, 192_001), Err(MixError::RateOutOfRange));
        assert_eq!(output_frames_for(1, 0), Err(MixError::RateOutOfRange));
    }

    #[test]
    fn resamples_identity_and_interpolates_upsampling() {
        let input = [StereoFrame::new(0, 0), StereoFrame::new(1000, -1000)];
        let mut identity = [StereoFrame::SILENCE; 2];
        let written = resample_linear_to_48k(&input, 48_000, &mut identity).expect("identity");
        assert_eq!(written, 2);
        assert_eq!(identity, input);

        let mut up = [StereoFrame::SILENCE; 4];
        let written = resample_linear_to_48k(&input, 24_000, &mut up).expect("upsample");
        assert_eq!(written, 4);
        assert_eq!(up[0], StereoFrame::new(0, 0));
        assert_eq!(up[1], StereoFrame::new(500, -500));
        assert_eq!(up[2], StereoFrame::new(1000, -1000));
        assert_eq!(up[3], StereoFrame::new(1000, -1000));
    }

    #[test]
    fn resamples_downsampling_and_44100() {
        let input = ramp(96);
        let mut down = [StereoFrame::SILENCE; 48];
        let written = resample_linear_to_48k(&input, 96_000, &mut down).expect("downsample");
        assert_eq!(written, 48);
        assert_eq!(down[0], StereoFrame::new(0, 0));
        assert_eq!(down[1], StereoFrame::new(2, -2));
        assert_eq!(down[47], StereoFrame::new(94, -94));

        let input_441 = vec![StereoFrame::new(7, -7); 44_100];
        let mut out_441 = [StereoFrame::SILENCE; 48_000];
        let written = resample_linear_to_48k(&input_441, 44_100, &mut out_441).expect("44100");
        assert_eq!(written, 48_000);
        assert!(
            out_441
                .iter()
                .all(|frame| *frame == StereoFrame::new(7, -7))
        );
    }

    #[test]
    fn resampler_rejects_small_output_and_bad_rates() {
        let input = [StereoFrame::new(1, 1); 4];
        let mut small = [StereoFrame::SILENCE; 1];
        assert_eq!(
            resample_linear_to_48k(&input, 24_000, &mut small),
            Err(MixError::OutputTooSmall)
        );
        assert_eq!(
            resample_linear_to_48k(&input, 4_000, &mut small),
            Err(MixError::RateOutOfRange)
        );
        assert_eq!(resample_linear_to_48k(&[], 48_000, &mut small), Ok(0));
    }

    #[test]
    fn mixes_two_streams_with_per_stream_and_master_volume() {
        let first = [StereoFrame::new(4000, -4000); 2];
        let second = [StereoFrame::new(2000, 2000); 2];
        let sources = [
            MixSource {
                samples: &first,
                volume: Volume::from_percent(50).expect("50"),
                active: true,
            },
            MixSource {
                samples: &second,
                volume: Volume::from_percent(100).expect("100"),
                active: true,
            },
        ];
        let mut mixer = Mixer::new(Volume::from_percent(50).expect("50"));
        let mut out = [StereoFrame::SILENCE; 2];
        let result = mixer.mix(&mut out, &sources).expect("mix");
        assert_eq!(result.frames_written, 2);
        assert_eq!(result.clipped_frames, 0);
        assert_eq!(result.silent_frames, 0);
        assert_eq!(out[0], StereoFrame::new(2000, 0));
        assert_eq!(out[1], StereoFrame::new(2000, 0));
        assert_eq!(mixer.underruns(), 0);
        assert_eq!(mixer.overruns(), 0);
    }

    #[test]
    fn clips_and_counts_clipped_frames() {
        let loud = [StereoFrame::new(30_000, -30_000); 2];
        let sources = [
            MixSource {
                samples: &loud,
                volume: Volume::MAX,
                active: true,
            },
            MixSource {
                samples: &loud,
                volume: Volume::MAX,
                active: true,
            },
        ];
        let mut mixer = Mixer::new(Volume::MAX);
        let mut out = [StereoFrame::SILENCE; 2];
        let result = mixer.mix(&mut out, &sources).expect("mix");
        assert_eq!(result.clipped_frames, 2);
        assert_eq!(out[0], StereoFrame::new(i16::MAX, i16::MIN));
        // Master volume reduction keeps the sum in range again.
        mixer.set_master_volume(Volume::from_percent(50).expect("50"));
        let result = mixer.mix(&mut out, &sources).expect("mix at 50");
        assert_eq!(result.clipped_frames, 0);
        assert_eq!(out[0], StereoFrame::new(30_000, -30_000));
    }

    #[test]
    fn mute_and_zero_volume_output_silence() {
        let samples = [StereoFrame::new(12_000, -12_000); 3];
        let sources = [MixSource {
            samples: &samples,
            volume: Volume::MAX,
            active: true,
        }];
        let mut mixer = Mixer::new(Volume::MAX);
        let mut out = [StereoFrame::SILENCE; 3];
        let result = mixer
            .mix(
                &mut out,
                &[MixSource {
                    samples: &samples,
                    volume: Volume::ZERO,
                    active: true,
                }],
            )
            .expect("zero volume");
        assert_eq!(result.silent_frames, 3);
        assert_eq!(out, [StereoFrame::SILENCE; 3]);

        mixer.set_muted(true);
        assert!(mixer.is_muted());
        let result = mixer.mix(&mut out, &sources).expect("muted");
        assert_eq!(result.silent_frames, 3);
        assert_eq!(out, [StereoFrame::SILENCE; 3]);

        mixer.set_muted(false);
        let result = mixer.mix(&mut out, &sources).expect("unmuted");
        assert_eq!(out, samples);
        assert_eq!(result.silent_frames, 0);
    }

    #[test]
    fn handles_inactive_and_short_streams_as_underruns() {
        let samples = [StereoFrame::new(1, 1); 2];
        let mut mixer = Mixer::new(Volume::MAX);
        let mut out = [StereoFrame::SILENCE; 4];
        let inactive = [MixSource {
            samples: &samples,
            volume: Volume::MAX,
            active: false,
        }];
        let result = mixer.mix(&mut out, &inactive).expect("inactive");
        assert_eq!(result.silent_frames, 4);
        assert_eq!(mixer.underruns(), 1);

        let active = [MixSource {
            samples: &samples,
            volume: Volume::MAX,
            active: true,
        }];
        let result = mixer.mix(&mut out, &active).expect("short");
        assert_eq!(result.frames_written, 4);
        assert_eq!(out[0], StereoFrame::new(1, 1));
        assert_eq!(out[2], StereoFrame::SILENCE);
        assert_eq!(out[3], StereoFrame::SILENCE);
        assert_eq!(mixer.underruns(), 2);
    }

    #[test]
    fn rejects_over_limit_blocks_and_sources_and_counts_overruns() {
        let mut mixer = Mixer::new(Volume::MAX);
        let mut big = [StereoFrame::SILENCE; MAX_MIX_FRAMES + 1];
        assert_eq!(mixer.mix(&mut big, &[]), Err(MixError::TooManyFrames));
        assert_eq!(mixer.overruns(), 1);

        let many = [MixSource {
            samples: &[],
            volume: Volume::MAX,
            active: false,
        }; MAX_MIX_STREAMS + 1];
        let mut out = [StereoFrame::SILENCE; 1];
        assert_eq!(mixer.mix(&mut out, &many), Err(MixError::TooManyStreams));
        assert_eq!(mixer.overruns(), 2);
    }

    #[test]
    fn empty_output_is_a_valid_no_op() {
        let mut mixer = Mixer::new(Volume::MAX);
        let result = mixer.mix(&mut [], &[]).expect("empty");
        assert_eq!(result.frames_written, 0);
        assert_eq!(mixer.underruns(), 0);
        assert_eq!(mixer.overruns(), 0);
    }
}
