//! Zero-dependency universal WAV decoder & normalizer for TBD-16 Rompler user sample loading.
//! Accepts 8/16/24/32-bit PCM or 32-bit IEEE float WAV files, mono or multi-channel,
//! at 1 kHz..384 kHz, and converts to canonical 44.1 kHz 16-bit mono PCM WAV for `ctagSampleRom`.
//!
//! All inputs are treated as untrusted: header values are validated, the decoded length is
//! capped *before* resampling, and truncated/odd chunks never panic.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

pub const TARGET_SAMPLE_RATE: u32 = 44_100;
/// Cap individual user WAV sample to ~20 seconds at 44.1 kHz (~1.7 MB) so PSRAM budget stays safe
pub const MAX_USER_SAMPLES: usize = 44_100 * 20;
/// Lowest accepted source sample rate in a WAV header.
pub const MIN_SOURCE_SAMPLE_RATE: u32 = 1_000;
/// Highest accepted source sample rate in a WAV header.
pub const MAX_SOURCE_SAMPLE_RATE: u32 = 384_000;
/// Highest accepted channel count.
pub const MAX_WAV_CHANNELS: u16 = 32;
/// At most this many bytes of a WAV file are read (longer files are truncated).
pub const MAX_WAV_FILE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PreparedUserWav {
    pub normalized_path: PathBuf,
    pub display_name: String,
    pub nsamples: u32,
    pub data_offset: u32,
}

/// Per-process private cache directory for normalized user WAVs (created once, mode 0700 on Unix).
pub fn user_sample_cache_dir() -> Result<PathBuf, String> {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "tbd16_user_samples_{}_{:08x}",
            std::process::id(),
            nanos
        ))
    });
    create_private_dir(dir).map_err(|e| format!("Failed to create sample cache: {e}"))?;
    Ok(dir.clone())
}

/// Creates `dir` (and parents); the leaf directory is private to the user on Unix.
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

fn sanitize_stem(stem: &str) -> String {
    stem.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect()
}

/// Reads at most `cap` bytes of `path`.
pub(crate) fn read_file_capped(path: &Path, cap: u64) -> std::io::Result<Vec<u8>> {
    let f = fs::File::open(path)?;
    let mut buf = Vec::new();
    f.take(cap).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Decodes, resamples and writes `src_path` as a canonical WAV in the private sample cache.
///
/// Does not touch the engine, so it can run on any thread. The output file name is unique per
/// call; `slot_index` is only used for the fallback display name.
pub fn prepare_wav_for_rompler(
    src_path: &Path,
    slot_index: u32,
) -> Result<PreparedUserWav, String> {
    let bytes = read_file_capped(src_path, MAX_WAV_FILE_BYTES)
        .map_err(|e| format!("Failed to read WAV: {e}"))?;
    let (mono_f32, src_sr) = decode_wav_to_mono_f32(&bytes)?;
    drop(bytes);

    let resampled = resample_linear(&mono_f32, src_sr, TARGET_SAMPLE_RATE, MAX_USER_SAMPLES);
    let pcm16: Vec<i16> = resampled
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect();

    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let cache_dir = user_sample_cache_dir()?;
    let stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sample");
    let safe_stem = sanitize_stem(stem);
    let out_path = cache_dir.join(format!("wav_{n:05}_{safe_stem}.wav"));
    write_canonical_pcm16_wav(&out_path, &pcm16, TARGET_SAMPLE_RATE)?;

    Ok(PreparedUserWav {
        normalized_path: out_path,
        display_name: if safe_stem.is_empty() {
            format!("USER_{slot_index}")
        } else {
            safe_stem
        },
        nsamples: pcm16.len() as u32,
        data_offset: 44,
    })
}

/// Converts live-recorded Track 16 mono float samples at `src_sr` into a canonical
/// 44.1 kHz 16-bit mono PCM WAV stored in `out_dir` (or the private cache) ready for `ctagSampleRom`.
pub fn prepare_recorded_audio_for_rompler(
    mono_f32: &[f32],
    src_sr: u32,
    slot_index: u32,
    display_name: &str,
    out_dir: Option<&Path>,
) -> Result<PreparedUserWav, String> {
    if mono_f32.len() < 64 {
        return Err("Recorded buffer too short".to_string());
    }
    let src_sr = src_sr.clamp(8_000, MAX_SOURCE_SAMPLE_RATE);
    let max_src = max_source_frames(src_sr);
    let input = &mono_f32[..mono_f32.len().min(max_src)];
    let resampled = resample_linear(input, src_sr, TARGET_SAMPLE_RATE, MAX_USER_SAMPLES);
    // Gentle peak normalize if recording is quiet (but never amplify pure noise floor)
    let peak = resampled.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    let gain = if peak > 0.01 && peak < 0.85 {
        (0.88 / peak).min(6.0)
    } else {
        1.0
    };
    let pcm16: Vec<i16> = resampled
        .iter()
        .map(|&s| ((s * gain).clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect();

    let dir = match out_dir {
        Some(d) => {
            create_private_dir(d).map_err(|e| format!("Failed to create sample dir: {e}"))?;
            d.to_path_buf()
        }
        None => user_sample_cache_dir()?,
    };
    let safe_name = sanitize_stem(display_name);
    let final_name = if safe_name.is_empty() {
        format!("REC_{slot_index:02}")
    } else {
        safe_name
    };
    let out_path = dir.join(format!("{final_name}.wav"));
    write_canonical_pcm16_wav(&out_path, &pcm16, TARGET_SAMPLE_RATE)?;

    Ok(PreparedUserWav {
        normalized_path: out_path,
        display_name: final_name,
        nsamples: pcm16.len() as u32,
        data_offset: 44,
    })
}

/// Number of source frames needed to produce `MAX_USER_SAMPLES` output frames at `src_sr`.
fn max_source_frames(src_sr: u32) -> usize {
    let num = MAX_USER_SAMPLES as u64 * src_sr as u64;
    (num.div_ceil(TARGET_SAMPLE_RATE as u64) + 2) as usize
}

/// Decodes a RIFF/WAVE byte buffer to mono f32 (averaging channels) plus its sample rate.
///
/// Rejects sample rates outside `MIN_SOURCE_SAMPLE_RATE..=MAX_SOURCE_SAMPLE_RATE`, channel
/// counts outside `1..=MAX_WAV_CHANNELS`, unsupported formats/bit depths and empty data, and
/// decodes at most the source frames needed for `MAX_USER_SAMPLES` output samples.
pub fn decode_wav_to_mono_f32(data: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file".to_string());
    }

    let mut pos = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut pcm_data: Option<&[u8]> = None;

    while pos.saturating_add(8) <= data.len() {
        let id = &data[pos..pos + 4];
        let chunk_sz =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;
        pos += 8;
        let end = pos.saturating_add(chunk_sz).min(data.len());
        let chunk = &data[pos..end];

        if id == b"fmt " && chunk.len() >= 16 && fmt.is_none() {
            let mut audio_format = u16::from_le_bytes([chunk[0], chunk[1]]);
            let num_channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            let sample_rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
            // Handle WAVE_FORMAT_EXTENSIBLE (0xFFFE)
            if audio_format == 0xFFFE && chunk.len() >= 26 {
                audio_format = u16::from_le_bytes([chunk[24], chunk[25]]);
            }
            fmt = Some((audio_format, num_channels, sample_rate, bits_per_sample));
        } else if id == b"data" && pcm_data.is_none() {
            pcm_data = Some(chunk);
        }

        if end >= data.len() {
            break;
        }
        pos = end.saturating_add(chunk_sz & 1); // RIFF word-alignment padding
    }

    let (audio_format, num_channels, sample_rate, bits_per_sample) =
        fmt.ok_or_else(|| "WAV missing valid 'fmt ' chunk".to_string())?;
    let raw = pcm_data.ok_or_else(|| "WAV missing 'data' chunk".to_string())?;
    if num_channels == 0 || num_channels > MAX_WAV_CHANNELS {
        return Err(format!("Unsupported WAV channel count {num_channels}"));
    }
    if !(MIN_SOURCE_SAMPLE_RATE..=MAX_SOURCE_SAMPLE_RATE).contains(&sample_rate) {
        return Err(format!("Unsupported WAV sample rate {sample_rate} Hz"));
    }
    let bytes_per_sample = match (audio_format, bits_per_sample) {
        (1, 8) => 1usize,
        (1, 16) => 2,
        (1, 24) => 3,
        (1, 32) | (3, 32) => 4,
        _ => {
            return Err(format!(
                "Unsupported WAV format={audio_format}, bits={bits_per_sample}"
            ))
        }
    };

    let ch = num_channels as usize;
    let frame_bytes = ch * bytes_per_sample;
    let num_frames = (raw.len() / frame_bytes).min(max_source_frames(sample_rate));
    if num_frames == 0 {
        return Err("WAV file contains 0 audio samples".to_string());
    }

    let decode_one = |o: usize| -> f32 {
        match (audio_format, bits_per_sample) {
            (1, 8) => (raw[o] as f32 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([raw[o], raw[o + 1]]) as f32 / 32768.0,
            (1, 24) => {
                let b0 = raw[o] as i32;
                let b1 = (raw[o + 1] as i32) << 8;
                let b2 = (raw[o + 2] as i8 as i32) << 16;
                (b0 | b1 | b2) as f32 / 8_388_608.0
            }
            (1, 32) => {
                i32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]) as f32
                    / 2_147_483_648.0
            }
            _ => {
                let v = f32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
                if v.is_finite() {
                    v.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }
        }
    };

    let mut mono = Vec::with_capacity(num_frames);
    let inv_ch = 1.0 / ch as f32;
    for f in 0..num_frames {
        let base = f * frame_bytes;
        let mut sum = 0.0f32;
        for c in 0..ch {
            sum += decode_one(base + c * bytes_per_sample);
        }
        mono.push(sum * inv_ch);
    }

    Ok((mono, sample_rate))
}

/// Linear resampler producing at most `max_out` samples.
fn resample_linear(input: &[f32], src_sr: u32, dst_sr: u32, max_out: usize) -> Vec<f32> {
    if input.is_empty() || src_sr == 0 || dst_sr == 0 {
        return Vec::new();
    }
    if src_sr == dst_sr || input.len() < 2 {
        return input[..input.len().min(max_out)].to_vec();
    }
    let ratio = (src_sr as f64) / (dst_sr as f64);
    let out_len = ((input.len() as f64) / ratio)
        .round()
        .max(1.0)
        .min(max_out as f64) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos.floor() as usize).min(input.len() - 1);
        let next = (idx + 1).min(input.len() - 1);
        let frac = (pos - idx as f64).clamp(0.0, 1.0) as f32;
        out.push(input[idx] + (input[next] - input[idx]) * frac);
    }
    out
}

pub fn write_canonical_pcm16_wav(path: &Path, samples: &[i16], sr: u32) -> Result<(), String> {
    let samples = &samples[..samples.len().min(MAX_USER_SAMPLES * 4)];
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // Mono
    buf.extend_from_slice(&sr.to_le_bytes());
    buf.extend_from_slice(&sr.saturating_mul(2).to_le_bytes()); // byte rate
    buf.extend_from_slice(&2u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    fs::write(path, buf).map_err(|e| format!("Failed to write normalized WAV: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_header(format: u16, channels: u16, sr: u32, bits: u16, data_len_field: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len_field).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sr.to_le_bytes());
        let block = channels.max(1) as u32 * (bits as u32 / 8).max(1);
        out.extend_from_slice(&(sr.wrapping_mul(block)).to_le_bytes());
        out.extend_from_slice(&(block as u16).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len_field.to_le_bytes());
        out
    }

    #[test]
    fn rejects_absurd_sample_rates_without_allocating() {
        for sr in [0u32, 1, 999, 384_001, u32::MAX] {
            let mut wav = wav_header(1, 1, sr, 16, 2000);
            wav.extend(std::iter::repeat_n(0u8, 2000));
            let err = decode_wav_to_mono_f32(&wav).expect_err("bad sample rate must be rejected");
            assert!(err.contains("sample rate"), "{err}");
        }
    }

    #[test]
    fn rejects_zero_channels_and_unsupported_depths() {
        let mut wav = wav_header(1, 0, 44_100, 16, 64);
        wav.extend(std::iter::repeat_n(0u8, 64));
        assert!(decode_wav_to_mono_f32(&wav).is_err());

        let mut wav = wav_header(1, 1000, 44_100, 16, 64);
        wav.extend(std::iter::repeat_n(0u8, 64));
        assert!(decode_wav_to_mono_f32(&wav).is_err());

        for (fmt, bits) in [(1u16, 0u16), (1, 12), (1, 64), (3, 64), (3, 16), (2, 16)] {
            let mut wav = wav_header(fmt, 1, 44_100, bits, 64);
            wav.extend(std::iter::repeat_n(0u8, 64));
            assert!(
                decode_wav_to_mono_f32(&wav).is_err(),
                "format {fmt} bits {bits} must be rejected"
            );
        }
    }

    #[test]
    fn truncated_data_chunk_decodes_what_is_present() {
        // Header claims 1 GB of data but only 1001 bytes (500.5 frames) follow
        let mut wav = wav_header(1, 1, 48_000, 16, 1 << 30);
        wav.extend(std::iter::repeat_n(0x10u8, 1001));
        let (mono, sr) = decode_wav_to_mono_f32(&wav).expect("truncated data still decodes");
        assert_eq!(sr, 48_000);
        assert_eq!(mono.len(), 500);

        // Chunk header cut off mid-way and a data chunk with zero frames
        let wav = wav_header(1, 2, 48_000, 24, 4);
        assert!(decode_wav_to_mono_f32(&wav).is_err());
        let mut short = wav_header(1, 1, 48_000, 16, 0);
        short.truncate(40);
        assert!(decode_wav_to_mono_f32(&short).is_err());
        assert!(decode_wav_to_mono_f32(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(decode_wav_to_mono_f32(b"RIFF").is_err());
    }

    #[test]
    fn long_input_is_truncated_before_resampling() {
        // 60 s of 8 kHz audio: decode must stop after the ~20 s worth of source frames
        let frames = 8_000 * 60;
        let mut wav = wav_header(1, 1, 8_000, 8, frames as u32);
        wav.extend(std::iter::repeat_n(200u8, frames));
        let (mono, sr) = decode_wav_to_mono_f32(&wav).unwrap();
        assert!(mono.len() <= max_source_frames(sr));
        let out = resample_linear(&mono, sr, TARGET_SAMPLE_RATE, MAX_USER_SAMPLES);
        assert!(out.len() <= MAX_USER_SAMPLES);
        assert!(out.len() >= MAX_USER_SAMPLES - 8);

        // Lowest accepted rate cannot blow up the output size either
        let out = resample_linear(
            &vec![0.1; 40_000],
            MIN_SOURCE_SAMPLE_RATE,
            TARGET_SAMPLE_RATE,
            MAX_USER_SAMPLES,
        );
        assert_eq!(out.len(), MAX_USER_SAMPLES);
    }

    #[test]
    fn prepare_rejects_malformed_file_on_disk() {
        let dir = user_sample_cache_dir().unwrap();
        let p = dir.join(format!("bad_rate_{}.wav", std::process::id()));
        let mut wav = wav_header(1, 1, 1, 16, 4000);
        wav.extend(std::iter::repeat_n(1u8, 4000));
        std::fs::write(&p, &wav).unwrap();
        assert!(prepare_wav_for_rompler(&p, 3).is_err());
        let _ = std::fs::remove_file(&p);
    }
}
