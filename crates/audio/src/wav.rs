//! Strict RIFF/WAVE PCM16 parsing, validation and encoding.
//!
//! Only uncompressed PCM (`format tag 1`), 16-bit samples, 48 kHz and one or
//! two channels are accepted. Unknown chunks are skipped only after their
//! declared length and padding byte have been bounds-checked. All offsets and
//! lengths use checked arithmetic.

use crate::TARGET_SAMPLE_RATE;

/// Canonical WAV header length for PCM with a 16-byte `fmt ` chunk.
pub const PCM16_HEADER_BYTES: usize = 44;
/// PCM format tag.
pub const WAVE_FORMAT_PCM: u16 = 1;

/// A WAV validation error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WavError {
    /// The input is shorter than a RIFF header.
    TooShort,
    /// The RIFF container does not start with `RIFF` or `WAVE`.
    BadMagic,
    /// The declared RIFF size does not match the input bounds.
    BadRiffSize,
    /// A chunk header or body extends beyond the RIFF container.
    TruncatedChunk,
    /// A chunk header is incomplete.
    IncompleteChunkHeader,
    /// The `fmt ` chunk is missing.
    MissingFmt,
    /// The `data` chunk is missing.
    MissingData,
    /// A `fmt ` or `data` chunk appears more than once.
    DuplicateChunk,
    /// The `fmt ` chunk is shorter than 16 bytes.
    ShortFmt,
    /// The encoding is not uncompressed PCM.
    UnsupportedFormat,
    /// The channel count is not one or two.
    UnsupportedChannels,
    /// The sample rate is not 48 kHz.
    UnsupportedSampleRate,
    /// The sample width is not 16 bits.
    UnsupportedBits,
    /// The block alignment does not match the channel width.
    InvalidBlockAlign,
    /// The byte rate does not match the sample rate and block alignment.
    InvalidByteRate,
    /// The data length is not a whole number of frames.
    InvalidDataSize,
    /// The output buffer is too small.
    BufferTooSmall,
    /// A sample or frame index is outside the data chunk.
    OutOfRange,
    /// A frame index or data length overflows the supported range.
    Overflow,
}

impl core::fmt::Display for WavError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(match self {
            Self::TooShort => "WAV input is too short",
            Self::BadMagic => "not a RIFF/WAVE container",
            Self::BadRiffSize => "RIFF size does not match the input",
            Self::TruncatedChunk => "chunk extends past the RIFF container",
            Self::IncompleteChunkHeader => "incomplete chunk header",
            Self::MissingFmt => "missing fmt chunk",
            Self::MissingData => "missing data chunk",
            Self::DuplicateChunk => "duplicate fmt or data chunk",
            Self::ShortFmt => "fmt chunk is shorter than 16 bytes",
            Self::UnsupportedFormat => "unsupported WAV encoding",
            Self::UnsupportedChannels => "unsupported WAV channel count",
            Self::UnsupportedSampleRate => "unsupported WAV sample rate",
            Self::UnsupportedBits => "unsupported WAV sample width",
            Self::InvalidBlockAlign => "invalid WAV block alignment",
            Self::InvalidByteRate => "invalid WAV byte rate",
            Self::InvalidDataSize => "WAV data is not a whole number of frames",
            Self::BufferTooSmall => "output buffer is too small",
            Self::OutOfRange => "sample or frame index is out of range",
            Self::Overflow => "WAV size arithmetic overflow",
        })
    }
}

/// Validated PCM16 WAV metadata and payload location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WavInfo {
    /// Channel count (one or two).
    pub channels: u16,
    /// Sample rate in hertz (always 48,000).
    pub sample_rate: u32,
    /// Bytes per second.
    pub byte_rate: u32,
    /// Bytes per complete frame.
    pub block_align: u16,
    /// Bits per sample (always 16).
    pub bits_per_sample: u16,
    /// Start offset of the `data` payload.
    pub data_offset: usize,
    /// Byte length of the `data` payload.
    pub data_len: usize,
    /// Number of whole sample frames in the payload.
    pub frame_count: usize,
}

impl WavInfo {
    /// Total WAV size in bytes, including the header and data chunk.
    pub fn total_bytes(&self) -> Option<usize> {
        self.data_offset.checked_add(self.data_len)
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) -> Result<(), WavError> {
    let end = offset.checked_add(2).ok_or(WavError::Overflow)?;
    let slice = bytes.get_mut(offset..end).ok_or(WavError::BufferTooSmall)?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) -> Result<(), WavError> {
    let end = offset.checked_add(4).ok_or(WavError::Overflow)?;
    let slice = bytes.get_mut(offset..end).ok_or(WavError::BufferTooSmall)?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

/// Parses and validates one PCM16 WAV container.
///
/// The complete RIFF container must be present. The declared RIFF size must
/// match the slice length exactly; trailing bytes are rejected so a truncated
/// or concatenated file cannot pass validation silently.
pub fn parse_wav(bytes: &[u8]) -> Result<WavInfo, WavError> {
    if bytes.len() < 12 {
        return Err(WavError::TooShort);
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::BadMagic);
    }

    let riff_size = read_u32(bytes, 4).ok_or(WavError::TooShort)?;
    let declared_total = (riff_size as usize)
        .checked_add(8)
        .ok_or(WavError::Overflow)?;
    if declared_total != bytes.len() || riff_size < 4 {
        return Err(WavError::BadRiffSize);
    }

    let mut offset = 12usize;
    let mut format: Option<(u16, u16, u32, u32, u16, u16)> = None;
    let mut data: Option<(usize, usize)> = None;

    while offset < declared_total {
        let header_end = offset.checked_add(8).ok_or(WavError::Overflow)?;
        if header_end > declared_total {
            return Err(WavError::IncompleteChunkHeader);
        }

        let id = &bytes[offset..offset + 4];
        let chunk_size = read_u32(bytes, offset + 4).ok_or(WavError::IncompleteChunkHeader)?;
        let body_start = header_end;
        let body_len = usize::try_from(chunk_size).map_err(|_| WavError::Overflow)?;
        let body_end = body_start.checked_add(body_len).ok_or(WavError::Overflow)?;
        if body_end > declared_total {
            return Err(WavError::TruncatedChunk);
        }

        match id {
            b"fmt " => {
                if format.is_some() {
                    return Err(WavError::DuplicateChunk);
                }
                if chunk_size < 16 {
                    return Err(WavError::ShortFmt);
                }
                let tag = read_u16(bytes, body_start).ok_or(WavError::ShortFmt)?;
                let channels = read_u16(bytes, body_start + 2).ok_or(WavError::ShortFmt)?;
                let sample_rate = read_u32(bytes, body_start + 4).ok_or(WavError::ShortFmt)?;
                let byte_rate = read_u32(bytes, body_start + 8).ok_or(WavError::ShortFmt)?;
                let block_align = read_u16(bytes, body_start + 12).ok_or(WavError::ShortFmt)?;
                let bits = read_u16(bytes, body_start + 14).ok_or(WavError::ShortFmt)?;
                format = Some((tag, channels, sample_rate, byte_rate, block_align, bits));
            }
            b"data" => {
                if data.is_some() {
                    return Err(WavError::DuplicateChunk);
                }
                data = Some((body_start, body_len));
            }
            _ => {}
        }

        let pad = if chunk_size & 1 == 1 { 1usize } else { 0usize };
        offset = body_end.checked_add(pad).ok_or(WavError::Overflow)?;
        if offset > declared_total {
            return Err(WavError::TruncatedChunk);
        }
    }

    let (tag, channels, sample_rate, byte_rate, block_align, bits) =
        format.ok_or(WavError::MissingFmt)?;
    let (data_offset, data_len) = data.ok_or(WavError::MissingData)?;

    if tag != WAVE_FORMAT_PCM {
        return Err(WavError::UnsupportedFormat);
    }
    if !(1..=2).contains(&channels) {
        return Err(WavError::UnsupportedChannels);
    }
    if sample_rate != TARGET_SAMPLE_RATE {
        return Err(WavError::UnsupportedSampleRate);
    }
    if bits != 16 {
        return Err(WavError::UnsupportedBits);
    }

    let expected_block_align = channels.checked_mul(2).ok_or(WavError::Overflow)?;
    if block_align != expected_block_align {
        return Err(WavError::InvalidBlockAlign);
    }
    let expected_byte_rate = sample_rate
        .checked_mul(u32::from(block_align))
        .ok_or(WavError::Overflow)?;
    if byte_rate != expected_byte_rate {
        return Err(WavError::InvalidByteRate);
    }
    if data_len % usize::from(block_align) != 0 {
        return Err(WavError::InvalidDataSize);
    }
    let frame_count = data_len / usize::from(block_align);
    if data_len > u32::MAX as usize {
        return Err(WavError::Overflow);
    }

    Ok(WavInfo {
        channels,
        sample_rate,
        byte_rate,
        block_align,
        bits_per_sample: bits,
        data_offset,
        data_len,
        frame_count,
    })
}

/// Writes a canonical 44-byte PCM16 48 kHz WAV header.
///
/// `data_len` is the payload length in bytes. It must be a whole number of
/// frames for `channels`. The output buffer must have room for all 44 bytes.
pub fn write_pcm16_header(
    out: &mut [u8],
    channels: u16,
    sample_rate: u32,
    data_len: usize,
) -> Result<usize, WavError> {
    if out.len() < PCM16_HEADER_BYTES {
        return Err(WavError::BufferTooSmall);
    }
    if !(1..=2).contains(&channels) {
        return Err(WavError::UnsupportedChannels);
    }
    if sample_rate != TARGET_SAMPLE_RATE {
        return Err(WavError::UnsupportedSampleRate);
    }
    let block_align = channels.checked_mul(2).ok_or(WavError::Overflow)?;
    let block_usize = usize::from(block_align);
    let data_len_u32 = u32::try_from(data_len).map_err(|_| WavError::Overflow)?;
    if !data_len.is_multiple_of(block_usize) {
        return Err(WavError::InvalidDataSize);
    }
    let byte_rate = sample_rate
        .checked_mul(u32::from(block_align))
        .ok_or(WavError::Overflow)?;
    let riff_size = data_len_u32.checked_add(36).ok_or(WavError::Overflow)?;

    out[0..4].copy_from_slice(b"RIFF");
    write_u32(out, 4, riff_size)?;
    out[8..12].copy_from_slice(b"WAVE");
    out[12..16].copy_from_slice(b"fmt ");
    write_u32(out, 16, 16)?;
    write_u16(out, 20, WAVE_FORMAT_PCM)?;
    write_u16(out, 22, channels)?;
    write_u32(out, 24, sample_rate)?;
    write_u32(out, 28, byte_rate)?;
    write_u16(out, 32, block_align)?;
    write_u16(out, 34, 16)?;
    out[36..40].copy_from_slice(b"data");
    write_u32(out, 40, data_len_u32)?;
    Ok(PCM16_HEADER_BYTES)
}

/// Encodes interleaved PCM16 samples as a complete 48 kHz WAV file.
///
/// Returns the total number of bytes written.
pub fn encode_pcm16_wav(out: &mut [u8], channels: u16, samples: &[i16]) -> Result<usize, WavError> {
    if channels == 0 || !samples.len().is_multiple_of(usize::from(channels)) {
        return Err(WavError::InvalidDataSize);
    }
    let data_len = samples.len().checked_mul(2).ok_or(WavError::Overflow)?;
    let total = PCM16_HEADER_BYTES
        .checked_add(data_len)
        .ok_or(WavError::Overflow)?;
    if out.len() < total {
        return Err(WavError::BufferTooSmall);
    }
    write_pcm16_header(out, channels, TARGET_SAMPLE_RATE, data_len)?;
    let mut offset = PCM16_HEADER_BYTES;
    for sample in samples {
        let bytes = sample.to_le_bytes();
        out[offset] = bytes[0];
        out[offset + 1] = bytes[1];
        offset += 2;
    }
    Ok(total)
}

/// Reads one PCM16 sample from a validated WAV by frame and channel.
pub fn read_pcm16_sample(
    bytes: &[u8],
    info: &WavInfo,
    frame: usize,
    channel: usize,
) -> Result<i16, WavError> {
    let channel_count = usize::from(info.channels);
    if frame >= info.frame_count || channel >= channel_count {
        return Err(WavError::OutOfRange);
    }
    let end = info
        .data_offset
        .checked_add(info.data_len)
        .ok_or(WavError::Overflow)?;
    if end > bytes.len() {
        return Err(WavError::TruncatedChunk);
    }
    let frame_offset = frame
        .checked_mul(usize::from(info.block_align))
        .ok_or(WavError::Overflow)?;
    let sample_offset = info
        .data_offset
        .checked_add(frame_offset)
        .and_then(|value| value.checked_add(channel.checked_mul(2)?))
        .ok_or(WavError::Overflow)?;
    read_u16(bytes, sample_offset)
        .map(|value| value as i16)
        .ok_or(WavError::OutOfRange)
}

/// Reads one stereo frame from a validated WAV. Mono is duplicated to both
/// channels.
pub fn read_pcm16_stereo_frame(
    bytes: &[u8],
    info: &WavInfo,
    frame: usize,
) -> Result<(i16, i16), WavError> {
    let left = read_pcm16_sample(bytes, info, frame, 0)?;
    if info.channels == 1 {
        Ok((left, left))
    } else {
        let right = read_pcm16_sample(bytes, info, frame, 1)?;
        Ok((left, right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn sample_stereo(frames: usize) -> Vec<i16> {
        let mut samples = Vec::new();
        for index in 0..frames {
            let value = (index as i16).wrapping_mul(137);
            samples.push(value);
            samples.push(value.wrapping_neg());
        }
        samples
    }

    fn valid_wav() -> Vec<u8> {
        let samples = sample_stereo(8);
        let mut bytes = vec![0u8; PCM16_HEADER_BYTES + samples.len() * 2];
        let written = encode_pcm16_wav(&mut bytes, 2, &samples).expect("encode");
        bytes.truncate(written);
        bytes
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn parses_a_canonical_stereo_wav() {
        let bytes = valid_wav();
        let info = parse_wav(&bytes).expect("valid WAV");
        assert_eq!(info.channels, 2);
        assert_eq!(info.sample_rate, 48_000);
        assert_eq!(info.byte_rate, 192_000);
        assert_eq!(info.block_align, 4);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.data_offset, 44);
        assert_eq!(info.data_len, 32);
        assert_eq!(info.frame_count, 8);
        assert_eq!(info.total_bytes(), Some(bytes.len()));
    }

    #[test]
    fn round_trip_encoding_and_sample_reads() {
        let samples = sample_stereo(6);
        let mut bytes = vec![0u8; PCM16_HEADER_BYTES + samples.len() * 2];
        let written = encode_pcm16_wav(&mut bytes, 2, &samples).expect("encode");
        assert_eq!(written, bytes.len());
        let info = parse_wav(&bytes).expect("parse");
        assert_eq!(info.frame_count, 6);
        for frame in 0..6 {
            let expected = (samples[frame * 2], samples[frame * 2 + 1]);
            assert_eq!(
                read_pcm16_stereo_frame(&bytes, &info, frame).expect("frame"),
                expected
            );
            assert_eq!(
                read_pcm16_sample(&bytes, &info, frame, 1).expect("sample"),
                expected.1
            );
        }
        assert_eq!(
            read_pcm16_stereo_frame(&bytes, &info, 6),
            Err(WavError::OutOfRange)
        );
    }

    #[test]
    fn mono_wav_duplicates_to_stereo() {
        let samples = [11i16, -22, 33, -44];
        let mut bytes = vec![0u8; PCM16_HEADER_BYTES + samples.len() * 2];
        let written = encode_pcm16_wav(&mut bytes, 1, &samples).expect("encode");
        bytes.truncate(written);
        let info = parse_wav(&bytes).expect("parse");
        assert_eq!(info.channels, 1);
        assert_eq!(info.block_align, 2);
        assert_eq!(info.frame_count, 4);
        assert_eq!(
            read_pcm16_stereo_frame(&bytes, &info, 2).expect("frame"),
            (33, 33)
        );
    }

    #[test]
    fn skips_unknown_chunks_and_odd_padding() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        // Odd-sized unknown chunk before fmt.
        bytes.extend_from_slice(b"JUNK");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&[1, 2, 3, 0]);
        let samples = [100i16, -100, 200, -200];
        let mut encoded = vec![0u8; PCM16_HEADER_BYTES + samples.len() * 2];
        encode_pcm16_wav(&mut encoded, 1, &samples).expect("encode");
        // Append the fmt/data chunks without the original RIFF header.
        bytes.extend_from_slice(&encoded[12..]);
        let total = bytes.len() as u32;
        put_u32(&mut bytes, 4, total - 8);
        let info = parse_wav(&bytes).expect("valid with junk");
        assert_eq!(info.frame_count, 4);
        assert_eq!(
            read_pcm16_stereo_frame(&bytes, &info, 0).expect("frame"),
            (100, 100)
        );
    }

    #[test]
    fn accepts_extra_fmt_bytes() {
        let mut bytes = Vec::new();
        let data = [1i16, -1, 2, -2];
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&18u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&48_000u32.to_le_bytes());
        bytes.extend_from_slice(&192_000u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(data.len() as u32 * 2).to_le_bytes());
        for sample in data {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let total = bytes.len() as u32;
        put_u32(&mut bytes, 4, total - 8);
        let info = parse_wav(&bytes).expect("fmt extension");
        assert_eq!(info.frame_count, 2);
        assert_eq!(info.data_offset, 12 + 8 + 18 + 8);
    }

    #[test]
    fn rejects_short_and_bad_magic_inputs() {
        assert_eq!(parse_wav(&[]), Err(WavError::TooShort));
        assert_eq!(parse_wav(&[0u8; 11]), Err(WavError::TooShort));
        let mut bytes = valid_wav();
        bytes[0] = b'X';
        assert_eq!(parse_wav(&bytes), Err(WavError::BadMagic));
    }

    #[test]
    fn rejects_bad_riff_size_and_trailing_bytes() {
        let bytes = valid_wav();
        let mut truncated = bytes.clone();
        truncated.pop();
        assert_eq!(parse_wav(&truncated), Err(WavError::BadRiffSize));
        let mut extended = bytes.clone();
        extended.push(0);
        assert_eq!(parse_wav(&extended), Err(WavError::BadRiffSize));
        let mut bad = bytes;
        put_u32(&mut bad, 4, 3);
        assert_eq!(parse_wav(&bad), Err(WavError::BadRiffSize));
    }

    #[test]
    fn rejects_truncated_chunks() {
        let mut bytes = valid_wav();
        // Shrink the declared RIFF size and truncate the data chunk body.
        let truncated_len = bytes.len() - 3;
        bytes.truncate(truncated_len);
        put_u32(&mut bytes, 4, (truncated_len - 8) as u32);
        assert_eq!(parse_wav(&bytes), Err(WavError::TruncatedChunk));
    }

    #[test]
    fn rejects_incomplete_chunk_header() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(&[0u8; 4]);
        assert_eq!(parse_wav(&bytes), Err(WavError::IncompleteChunkHeader));
    }

    #[test]
    fn rejects_missing_and_duplicate_chunks() {
        let mut no_data = Vec::new();
        no_data.extend_from_slice(b"RIFF");
        no_data.extend_from_slice(&0u32.to_le_bytes());
        no_data.extend_from_slice(b"WAVE");
        no_data.extend_from_slice(b"fmt ");
        no_data.extend_from_slice(&16u32.to_le_bytes());
        no_data.extend_from_slice(&[0u8; 16]);
        let total = no_data.len() as u32;
        put_u32(&mut no_data, 4, total - 8);
        assert_eq!(parse_wav(&no_data), Err(WavError::MissingData));

        let mut no_fmt = Vec::new();
        no_fmt.extend_from_slice(b"RIFF");
        no_fmt.extend_from_slice(&0u32.to_le_bytes());
        no_fmt.extend_from_slice(b"WAVE");
        no_fmt.extend_from_slice(b"data");
        no_fmt.extend_from_slice(&0u32.to_le_bytes());
        let total = no_fmt.len() as u32;
        put_u32(&mut no_fmt, 4, total - 8);
        assert_eq!(parse_wav(&no_fmt), Err(WavError::MissingFmt));

        let mut duplicate_fmt = valid_wav();
        let fmt_chunk = duplicate_fmt[12..36].to_vec();
        duplicate_fmt.extend_from_slice(&fmt_chunk);
        let total = duplicate_fmt.len() as u32;
        put_u32(&mut duplicate_fmt, 4, total - 8);
        assert_eq!(parse_wav(&duplicate_fmt), Err(WavError::DuplicateChunk));

        let mut duplicate_data = Vec::new();
        duplicate_data.extend_from_slice(b"RIFF");
        duplicate_data.extend_from_slice(&0u32.to_le_bytes());
        duplicate_data.extend_from_slice(b"WAVE");
        duplicate_data.extend_from_slice(&valid_wav()[12..36]);
        duplicate_data.extend_from_slice(b"data");
        duplicate_data.extend_from_slice(&0u32.to_le_bytes());
        duplicate_data.extend_from_slice(b"data");
        duplicate_data.extend_from_slice(&0u32.to_le_bytes());
        let total = duplicate_data.len() as u32;
        put_u32(&mut duplicate_data, 4, total - 8);
        assert_eq!(parse_wav(&duplicate_data), Err(WavError::DuplicateChunk));
    }

    #[test]
    fn rejects_short_fmt_chunk() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&12u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 12]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let total = bytes.len() as u32;
        put_u32(&mut bytes, 4, total - 8);
        assert_eq!(parse_wav(&bytes), Err(WavError::ShortFmt));
    }

    #[test]
    fn rejects_unsupported_fields() {
        let base = valid_wav();

        let mut tag = base.clone();
        put_u16(&mut tag, 20, 3);
        assert_eq!(parse_wav(&tag), Err(WavError::UnsupportedFormat));

        let mut channels = base.clone();
        put_u16(&mut channels, 22, 3);
        assert_eq!(parse_wav(&channels), Err(WavError::UnsupportedChannels));

        let mut rate = base.clone();
        put_u32(&mut rate, 24, 44_100);
        assert_eq!(parse_wav(&rate), Err(WavError::UnsupportedSampleRate));

        let mut bits = base.clone();
        put_u16(&mut bits, 34, 24);
        assert_eq!(parse_wav(&bits), Err(WavError::UnsupportedBits));

        let mut align = base.clone();
        put_u16(&mut align, 32, 2);
        assert_eq!(parse_wav(&align), Err(WavError::InvalidBlockAlign));

        let mut byte_rate = base.clone();
        put_u32(&mut byte_rate, 28, 48_000);
        assert_eq!(parse_wav(&byte_rate), Err(WavError::InvalidByteRate));

        let mut data_size = base;
        data_size.truncate(44);
        put_u32(&mut data_size, 40, 30);
        put_u32(&mut data_size, 4, 36 + 30);
        data_size.extend_from_slice(&[0u8; 30]);
        assert_eq!(parse_wav(&data_size), Err(WavError::InvalidDataSize));
    }

    #[test]
    fn rejects_odd_data_size_for_stereo() {
        let mut bytes = Vec::new();
        let data_len = 5u32;
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len + 1).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&48_000u32.to_le_bytes());
        bytes.extend_from_slice(&192_000u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 5]);
        bytes.push(0); // pad byte
        assert_eq!(parse_wav(&bytes), Err(WavError::InvalidDataSize));
    }

    #[test]
    fn header_encoder_rejects_bad_inputs_and_small_buffers() {
        let mut small = [0u8; 43];
        assert_eq!(
            write_pcm16_header(&mut small, 2, 48_000, 4),
            Err(WavError::BufferTooSmall)
        );
        let mut buffer = [0u8; PCM16_HEADER_BYTES];
        assert_eq!(
            write_pcm16_header(&mut buffer, 0, 48_000, 4),
            Err(WavError::UnsupportedChannels)
        );
        assert_eq!(
            write_pcm16_header(&mut buffer, 2, 44_100, 4),
            Err(WavError::UnsupportedSampleRate)
        );
        assert_eq!(
            write_pcm16_header(&mut buffer, 2, 48_000, 3),
            Err(WavError::InvalidDataSize)
        );
        assert_eq!(
            write_pcm16_header(&mut buffer, 2, 48_000, usize::MAX),
            Err(WavError::Overflow)
        );
    }

    #[test]
    fn encoder_rejects_bad_sample_counts_and_small_output() {
        let samples = [1i16, 2, 3];
        let mut out = [0u8; 64];
        assert_eq!(
            encode_pcm16_wav(&mut out, 2, &samples),
            Err(WavError::InvalidDataSize)
        );
        let too_many = [0i16; 40];
        assert_eq!(
            encode_pcm16_wav(&mut out, 2, &too_many),
            Err(WavError::BufferTooSmall)
        );
    }

    #[test]
    fn sample_read_rejects_invalid_channel_and_truncated_data() {
        let bytes = valid_wav();
        let info = parse_wav(&bytes).expect("parse");
        assert_eq!(
            read_pcm16_sample(&bytes, &info, 0, 2),
            Err(WavError::OutOfRange)
        );
        let mut truncated = bytes;
        truncated.truncate(50);
        assert_eq!(
            read_pcm16_sample(&truncated, &info, 0, 0),
            Err(WavError::TruncatedChunk)
        );
    }

    #[test]
    fn checked_in_startup_chime_is_valid_pcm16_48k_stereo() {
        let asset = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/audio/startup/startup-chime.wav"
        ));
        let info = parse_wav(asset).expect("startup chime must be valid PCM16 WAV");
        assert_eq!(info.channels, 2);
        assert_eq!(info.sample_rate, 48_000);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.block_align, 4);
        assert_eq!(info.data_len, asset.len() - PCM16_HEADER_BYTES);
        // About 10.0 seconds: the original NOVA startup composition.
        assert!(
            (470_400..=489_600).contains(&info.frame_count),
            "unexpected chime duration: {} frames",
            info.frame_count
        );
        let mut peak: i32 = 0;
        let mut non_silent = 0usize;
        let mut clipped = 0usize;
        let mut trailing_peak: i32 = 0;
        let mut sum_squares: i64 = 0;
        let mut sample_count: i64 = 0;
        // Four structural sections: opening, development, resolution, tail.
        let mut section_energy = [0i64; 4];
        let section_bounds = [0usize, 96_000, 312_000, 403_200, info.frame_count];
        let (first_left, first_right) =
            read_pcm16_stereo_frame(asset, &info, 0).expect("first frame");
        let (last_left, last_right) =
            read_pcm16_stereo_frame(asset, &info, info.frame_count - 1).expect("last frame");
        for frame in 0..info.frame_count {
            let (left, right) = read_pcm16_stereo_frame(asset, &info, frame).expect("frame");
            for sample in [left, right] {
                let magnitude = i32::from(sample).unsigned_abs() as i32;
                if magnitude > peak {
                    peak = magnitude;
                }
                if sample != 0 {
                    non_silent += 1;
                }
                if sample == i16::MIN || sample == i16::MAX {
                    clipped += 1;
                }
                let energy = i64::from(sample) * i64::from(sample);
                sum_squares += energy;
                sample_count += 1;
                for section in 0..section_energy.len() {
                    if frame >= section_bounds[section] && frame < section_bounds[section + 1] {
                        section_energy[section] += energy;
                    }
                }
                if frame + 480 >= info.frame_count && magnitude > trailing_peak {
                    trailing_peak = magnitude;
                }
            }
        }
        assert!(non_silent > info.frame_count, "chime is silent");
        assert_eq!(clipped, 0, "chime contains clipped samples");
        assert_eq!(
            (first_left, first_right),
            (0, 0),
            "chime does not start at silence"
        );
        assert_eq!(
            (last_left, last_right),
            (0, 0),
            "chime does not end at silence"
        );
        assert!(
            trailing_peak <= 64,
            "chime does not fade smoothly to silence: trailing peak {trailing_peak}"
        );
        // Overall RMS above 2,000 (mean square above 4,000,000) proves the
        // composition is a full musical passage rather than isolated beeps.
        assert!(
            sum_squares > 4_000_000 * sample_count,
            "chime overall level is too low"
        );
        // Every named structural section must carry real energy (RMS above
        // 1,000): recognizable opening, warm development, short resolution
        // and audible decaying tail.
        for (section, energy) in section_energy.iter().enumerate() {
            let section_samples =
                ((section_bounds[section + 1] - section_bounds[section]) * 2) as i64;
            assert!(
                *energy > 1_000_000 * section_samples,
                "chime section {section} is unexpectedly quiet"
            );
        }
        // Original warm NOVA composition around 42% full scale; bounded to 30-50%.
        assert!(peak >= 9_830, "chime peak is too quiet: {peak}");
        assert!(peak <= 16_400, "chime peak exceeds 50% full scale: {peak}");
    }
}
