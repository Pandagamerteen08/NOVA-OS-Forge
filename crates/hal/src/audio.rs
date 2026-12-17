//! Audio transport abstraction.

use crate::{Error, Result};

/// Direction of an audio endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioDirection {
    /// Host sends audio to a speaker or headphone output.
    Playback,
    /// Host captures audio from a microphone or line input.
    Capture,
}

/// Linear PCM format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioFormat {
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Channel count.
    pub channels: u8,
    /// Bits per sample.
    pub bits_per_sample: u8,
}

impl AudioFormat {
    /// Required playback format for the baseline audio service.
    pub const PCM16_STEREO_48K: Self = Self {
        sample_rate: 48_000,
        channels: 2,
        bits_per_sample: 16,
    };

    /// Validates format limits.
    pub fn validate(&self) -> Result<()> {
        if !(8_000..=192_000).contains(&self.sample_rate) {
            return Err(Error::InvalidArgument);
        }
        if !(1..=8).contains(&self.channels) || self.bits_per_sample != 16 {
            return Err(Error::InvalidArgument);
        }
        Ok(())
    }

    /// Byte size of one sample frame.
    pub fn frame_bytes(&self) -> Result<usize> {
        self.validate()?;
        usize::from(self.channels)
            .checked_mul(usize::from(self.bits_per_sample / 8))
            .ok_or(Error::Overflow)
    }
}

/// Validated audio endpoint descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioEndpointInfo {
    /// Stable endpoint identifier within the driver.
    pub endpoint_id: u32,
    /// Playback or capture.
    pub direction: AudioDirection,
    /// Supported native format.
    pub format: AudioFormat,
    /// Maximum frames per buffer.
    pub max_buffer_frames: u32,
    /// Human-readable category, for example `analog-output`.
    pub category: &'static str,
}

impl AudioEndpointInfo {
    /// Validates endpoint metadata.
    pub fn validate(&self) -> Result<()> {
        self.format.validate()?;
        if self.endpoint_id == 0 || self.max_buffer_frames == 0 {
            return Err(Error::InvalidArgument);
        }
        if self.category.is_empty() {
            return Err(Error::InvalidArgument);
        }
        Ok(())
    }
}

/// Audio transport implemented by an HDA-compatible driver.
///
/// Applications never call this trait directly. The trusted ring-3 audio
/// service owns the stream, mixes samples and enforces permissions.
pub trait AudioTransport {
    /// Opens a playback or capture stream using `format`.
    fn open(&mut self, endpoint_id: u32, format: AudioFormat) -> Result<()>;

    /// Writes interleaved signed 16-bit PCM samples to an open playback stream.
    fn write_pcm(&mut self, samples: &[i16]) -> Result<usize>;

    /// Reads interleaved signed 16-bit PCM samples from an open capture stream.
    fn read_pcm(&mut self, samples: &mut [i16]) -> Result<usize>;

    /// Starts the DMA stream.
    fn start(&mut self) -> Result<()>;

    /// Stops the DMA stream without closing it.
    fn stop(&mut self) -> Result<()>;

    /// Releases the open stream.
    fn close(&mut self) -> Result<()>;

    /// Reports an estimated playback position in frames, when supported.
    fn position_frames(&self) -> Result<u64> {
        Err(Error::NotSupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_format_is_valid() {
        let format = AudioFormat::PCM16_STEREO_48K;
        assert_eq!(format.validate(), Ok(()));
        assert_eq!(format.frame_bytes(), Ok(4));
    }

    #[test]
    fn invalid_formats_are_rejected() {
        assert_eq!(
            AudioFormat {
                sample_rate: 0,
                ..AudioFormat::PCM16_STEREO_48K
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            AudioFormat {
                channels: 0,
                ..AudioFormat::PCM16_STEREO_48K
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            AudioFormat {
                bits_per_sample: 24,
                ..AudioFormat::PCM16_STEREO_48K
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
    }

    #[test]
    fn endpoint_metadata_is_checked() {
        let endpoint = AudioEndpointInfo {
            endpoint_id: 1,
            direction: AudioDirection::Playback,
            format: AudioFormat::PCM16_STEREO_48K,
            max_buffer_frames: 1024,
            category: "analog-output",
        };
        assert_eq!(endpoint.validate(), Ok(()));
        assert_eq!(
            AudioEndpointInfo {
                max_buffer_frames: 0,
                ..endpoint
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
    }
}
