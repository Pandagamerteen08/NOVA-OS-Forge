//! Deterministic composer for the original NOVA OS startup sound.
//!
//! The composition is original NOVA material: a warm D-major chime with a
//! recognizable opening gesture (A4-D5-F#5-E5), a soft developing chord and
//! arpeggio middle, a short dominant-to-tonic resolution, and a natural tail.
//! Synthesis uses only deterministic floating-point arithmetic so rebuilding
//! the asset from source produces identical samples.

use std::f64::consts::TAU;

/// Output sample rate in hertz (matches the NOVA mixer and `nova-audio`).
pub const CHIME_SAMPLE_RATE: u32 = 48_000;
/// Output channel count (stereo PCM16).
pub const CHIME_CHANNELS: u16 = 2;
/// Composition length in milliseconds (10 seconds).
pub const CHIME_DURATION_MS: u32 = 10_000;
/// Number of stereo sample frames in one complete composition.
pub const CHIME_FRAMES: usize = (CHIME_SAMPLE_RATE as usize * CHIME_DURATION_MS as usize) / 1_000;
/// Peak target as a fraction of full scale (about 42 percent).
const PEAK_TARGET: f64 = 0.42;

/// A small stereo floating-point mix buffer used before PCM16 conversion.
struct Track {
    left: Vec<f64>,
    right: Vec<f64>,
}

impl Track {
    fn new(frames: usize) -> Self {
        Self {
            left: vec![0.0; frames],
            right: vec![0.0; frames],
        }
    }

    fn add(&mut self, frame: usize, left: f64, right: f64) {
        if frame < self.left.len() {
            self.left[frame] += left;
            self.right[frame] += right;
        }
    }

    fn peak(&self) -> f64 {
        self.left
            .iter()
            .chain(self.right.iter())
            .fold(0.0f64, |peak, sample| peak.max(sample.abs()))
    }
}

fn smoothstep(progress: f64) -> f64 {
    let t = progress.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn window_envelope(t: f64, start: f64, end: f64, attack: f64, release: f64) -> f64 {
    if t < start || t >= end {
        return 0.0;
    }
    let attack_gain = if attack > 0.0 {
        smoothstep((t - start) / attack)
    } else {
        1.0
    };
    let release_gain = if release > 0.0 {
        smoothstep((end - t) / release)
    } else {
        1.0
    };
    attack_gain.min(release_gain)
}

/// Adds a soft, chorused pad chord voice for `[start, end)` seconds.
fn add_pad(track: &mut Track, start: f64, end: f64, frequencies: &[f64], gain: f64) {
    let first = (start * f64::from(CHIME_SAMPLE_RATE)).floor().max(0.0) as usize;
    let last = ((end * f64::from(CHIME_SAMPLE_RATE)).ceil() as usize).min(track.left.len());
    for frame in first..last {
        let t = frame as f64 / f64::from(CHIME_SAMPLE_RATE);
        let envelope = window_envelope(t, start, end, 0.65, 0.9);
        if envelope <= 0.0 {
            continue;
        }
        let mut left = 0.0;
        let mut right = 0.0;
        for (voice, &freq) in frequencies.iter().enumerate() {
            // Slight opposite detune plus phase offset gives a warm stereo bed
            // while keeping both channels musically aligned.
            let phase_shift = 0.37 * (voice as f64 + 1.0);
            let left_phase = TAU * (freq * 0.9985) * t + phase_shift;
            let right_phase = TAU * (freq * 1.0015) * t + phase_shift + 0.21;
            let left_wave = left_phase.sin() + 0.16 * (2.0 * left_phase).sin();
            let right_wave = right_phase.sin() + 0.14 * (2.0 * right_phase).sin();
            left += left_wave;
            right += right_wave;
        }
        let scale = gain * envelope / frequencies.len().max(1) as f64;
        track.add(frame, left * scale, right * scale);
    }
}

/// Adds a warm synthesized bell tone with decaying partials and stereo pan.
fn add_bell(track: &mut Track, start: f64, freq: f64, gain: f64, pan: f64, decay: f64) {
    let first = (start * f64::from(CHIME_SAMPLE_RATE)).floor().max(0.0) as usize;
    let left_pan = ((1.0 - pan.clamp(-1.0, 1.0)) * 0.5).sqrt();
    let right_pan = ((1.0 + pan.clamp(-1.0, 1.0)) * 0.5).sqrt();
    let partials = [
        (1.0, 1.0, 1.0),
        (2.0, 0.27, 1.7),
        (3.0, 0.11, 2.4),
        (4.2, 0.035, 3.0),
    ];
    for frame in first..track.left.len() {
        let t = frame as f64 / f64::from(CHIME_SAMPLE_RATE) - start;
        if t < 0.0 || t > 4.5 {
            continue;
        }
        let attack = smoothstep(t / 0.018);
        let master = (-t * decay).exp();
        if master < 0.0002 {
            continue;
        }
        let mut voice_left = 0.0;
        let mut voice_right = 0.0;
        for &(ratio, amplitude, partial_decay) in &partials {
            let partial_freq = freq * ratio;
            let partial_env = (-t * decay * partial_decay).exp();
            let left_phase = TAU * partial_freq * t;
            let right_phase = TAU * partial_freq * (t - 0.004);
            voice_left += amplitude * partial_env * left_phase.sin();
            voice_right += amplitude * partial_env * right_phase.sin();
        }
        let scale = gain * attack * master;
        track.add(
            frame,
            voice_left * scale * left_pan,
            voice_right * scale * right_pan,
        );
    }
}

/// Adds a soft rounded bass note.
fn add_bass(track: &mut Track, start: f64, end: f64, freq: f64, gain: f64) {
    let first = (start * f64::from(CHIME_SAMPLE_RATE)).floor().max(0.0) as usize;
    let last = ((end * f64::from(CHIME_SAMPLE_RATE)).ceil() as usize).min(track.left.len());
    for frame in first..last {
        let t = frame as f64 / f64::from(CHIME_SAMPLE_RATE);
        let envelope = window_envelope(t, start, end, 0.18, 0.55);
        let local = t - start;
        let phase = TAU * freq * local;
        let wave = phase.sin() + 0.12 * (2.0 * phase).sin();
        let sample = gain * envelope * wave;
        track.add(frame, sample, sample);
    }
}

fn add_final_fade(track: &mut Track) {
    let frames = track.left.len();
    for frame in 0..frames {
        let t = frame as f64 / f64::from(CHIME_SAMPLE_RATE);
        let fade_in = smoothstep(t / 0.04);
        // Smooth release over the final 1.6 seconds, reaching exact silence
        // before the last sample. The curve is gentle and non-linear so the
        // reverb-like pad tail decays naturally.
        let fade_out_progress = ((t - 8.4) / 1.55).clamp(0.0, 1.0);
        let fade_out = if t < 8.4 {
            1.0
        } else if fade_out_progress >= 1.0 {
            0.0
        } else {
            let eased = smoothstep(fade_out_progress);
            (1.0 - eased).powf(1.35)
        };
        let gain = fade_in * fade_out;
        track.left[frame] *= gain;
        track.right[frame] *= gain;
    }
    if frames > 0 {
        track.left[0] = 0.0;
        track.right[0] = 0.0;
        track.left[frames - 1] = 0.0;
        track.right[frames - 1] = 0.0;
    }
}

/// Composes the original NOVA startup sound and returns a complete canonical
/// 48 kHz stereo PCM16 RIFF/WAVE file.
pub fn compose_startup_chime_wav() -> Vec<u8> {
    let mut track = Track::new(CHIME_FRAMES);

    // Warm D-major harmonic bed. Overlapping chords keep transitions legato.
    add_pad(
        &mut track,
        0.0,
        2.6,
        &[146.83, 220.00, 293.66, 369.99, 440.00],
        0.26,
    );
    add_pad(
        &mut track,
        1.9,
        4.0,
        &[123.47, 185.00, 246.94, 293.66, 440.00],
        0.25,
    );
    add_pad(
        &mut track,
        3.3,
        5.4,
        &[98.00, 146.83, 196.00, 246.94, 369.99],
        0.24,
    );
    add_pad(
        &mut track,
        4.8,
        6.9,
        &[92.50, 146.83, 220.00, 293.66, 369.99],
        0.25,
    );
    add_pad(
        &mut track,
        6.3,
        8.0,
        &[110.00, 164.81, 220.00, 293.66, 392.00],
        0.23,
    );
    add_pad(
        &mut track,
        7.2,
        10.0,
        &[146.83, 220.00, 293.66, 329.63, 369.99, 440.00],
        0.28,
    );

    // Soft bass foundation.
    add_bass(&mut track, 0.08, 2.05, 73.42, 0.150); // D2
    add_bass(&mut track, 1.90, 3.70, 61.74, 0.140); // B1
    add_bass(&mut track, 3.35, 5.20, 98.00, 0.120); // G2
    add_bass(&mut track, 4.85, 6.65, 92.50, 0.120); // F#2
    add_bass(&mut track, 6.35, 7.55, 55.00, 0.135); // A1
    add_bass(&mut track, 7.25, 9.60, 73.42, 0.150); // D2

    // Recognizable opening motif: A4 - D5 - F#5 - E5 (5-1-3-2 in D major).
    add_bell(&mut track, 0.22, 440.00, 0.210, -0.25, 1.50);
    add_bell(&mut track, 0.66, 587.33, 0.230, 0.12, 1.45);
    add_bell(&mut track, 1.10, 739.99, 0.190, -0.08, 1.55);
    add_bell(&mut track, 1.54, 659.25, 0.250, 0.18, 1.40);

    // Gentle arpeggio development moving through Bm7, Gmaj7 and D/F#.
    let arpeggio = [
        (2.12, 369.99, 0.105, -0.30),
        (2.45, 493.88, 0.100, 0.20),
        (2.78, 587.33, 0.105, -0.12),
        (3.11, 739.99, 0.090, 0.28),
        (3.58, 392.00, 0.105, -0.22),
        (3.91, 493.88, 0.100, 0.16),
        (4.24, 587.33, 0.105, -0.10),
        (4.57, 739.99, 0.095, 0.25),
        (5.05, 440.00, 0.110, -0.26),
        (5.38, 587.33, 0.105, 0.12),
        (5.71, 739.99, 0.100, -0.14),
        (6.04, 880.00, 0.085, 0.24),
    ];
    for (start, freq, gain, pan) in arpeggio {
        add_bell(&mut track, start, freq, gain, pan, 4.4);
    }

    // Short dominant suspension resolution to the Dadd9 home chord.
    add_bell(&mut track, 6.55, 659.25, 0.115, -0.18, 2.6);
    add_bell(&mut track, 7.08, 739.99, 0.115, 0.22, 2.4);
    add_bell(&mut track, 7.52, 659.25, 0.235, -0.08, 1.35);
    add_bell(&mut track, 8.08, 587.33, 0.270, 0.10, 1.25);

    // Gentle high shimmer supporting the final resolution without brightness.
    add_bell(&mut track, 8.08, 1174.66, 0.035, -0.35, 2.6);
    add_bell(&mut track, 8.42, 880.00, 0.045, 0.35, 2.2);

    add_final_fade(&mut track);

    let peak = track.peak();
    let scale = if peak > 0.0 {
        (PEAK_TARGET * f64::from(i16::MAX)) / peak
    } else {
        0.0
    };

    let data_len = CHIME_FRAMES * usize::from(CHIME_CHANNELS) * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&CHIME_CHANNELS.to_le_bytes());
    out.extend_from_slice(&CHIME_SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(CHIME_SAMPLE_RATE * u32::from(CHIME_CHANNELS) * 2).to_le_bytes());
    out.extend_from_slice(&(CHIME_CHANNELS * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());

    for frame in 0..CHIME_FRAMES {
        let left = (track.left[frame] * scale)
            .round()
            .clamp(-f64::from(i16::MAX), f64::from(i16::MAX)) as i16;
        let right = (track.right[frame] * scale)
            .round()
            .clamp(-f64::from(i16::MAX), f64::from(i16::MAX)) as i16;
        out.extend_from_slice(&left.to_le_bytes());
        out.extend_from_slice(&right.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_has_canonical_header_and_ten_second_length() {
        let wav = compose_startup_chime_wav();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1);
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 2);
        assert_eq!(
            u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
            48_000
        );
        assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16);
        let data_len = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize;
        assert_eq!(data_len, CHIME_FRAMES * 4);
        assert_eq!(wav.len(), 44 + data_len);
        assert_eq!(CHIME_FRAMES, 480_000);
    }

    #[test]
    fn composition_is_deterministic_original_and_well_leveled() {
        let first = compose_startup_chime_wav();
        let second = compose_startup_chime_wav();
        assert_eq!(first, second);
        let mut peak = 0i32;
        let mut clipped = 0usize;
        let mut sum_squares = 0f64;
        let mut count = 0usize;
        let mut section_energy = [0f64; 4];
        let section_bounds = [
            0usize,
            2 * 48_000,
            6 * 48_000 + 24_000,
            8 * 48_000 + 19_200,
            480_000,
        ];
        for frame in 0..CHIME_FRAMES {
            let offset = 44 + frame * 4;
            let left = i16::from_le_bytes([first[offset], first[offset + 1]]);
            let right = i16::from_le_bytes([first[offset + 2], first[offset + 3]]);
            for sample in [left, right] {
                let magnitude = i32::from(sample).unsigned_abs() as i32;
                peak = peak.max(magnitude);
                if sample == i16::MIN || sample == i16::MAX {
                    clipped += 1;
                }
                let value = f64::from(sample);
                sum_squares += value * value;
                count += 1;
                for (section, energy) in section_energy.iter_mut().enumerate() {
                    if frame >= section_bounds[section] && frame < section_bounds[section + 1] {
                        *energy += value * value;
                    }
                }
            }
        }
        assert_eq!(clipped, 0);
        // About 42 percent full scale.
        assert!((9_800..=16_400).contains(&peak), "peak {peak}");
        let rms = (sum_squares / count as f64).sqrt();
        assert!(rms > 900.0, "composition too quiet: RMS {rms}");
        for (section, energy) in section_energy.iter().enumerate() {
            assert!(*energy > 0.0, "section {section} unexpectedly silent");
        }
        let first_frame =
            i16::from_le_bytes([first[44], first[45]]) | i16::from_le_bytes([first[46], first[47]]);
        let last = 44 + (CHIME_FRAMES - 1) * 4;
        let last_frame = i16::from_le_bytes([first[last], first[last + 1]])
            | i16::from_le_bytes([first[last + 2], first[last + 3]]);
        assert_eq!(first_frame, 0);
        assert_eq!(last_frame, 0);
    }
}
