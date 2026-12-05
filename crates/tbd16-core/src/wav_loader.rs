//! Zero-dependency universal WAV decoder & normalizer for TBD-16 Rompler user sample loading.
//! Accepts 8/16/24/32-bit PCM or 32-bit IEEE float WAV files, mono or multi-channel,
//! at any sample rate, and converts to canonical 44.1 kHz 16-bit mono PCM WAV for `ctagSampleRom`.

use std::fs;
use std::path::{Path, PathBuf};

pub const TARGET_SAMPLE_RATE: u32 = 44_100;
/// Cap individual user WAV sample to ~20 seconds at 44.1 kHz (~1.7 MB) so PSRAM budget stays safe
pub const MAX_USER_SAMPLES: usize = 44_100 * 20;

#[derive(Debug, Clone)]
pub struct PreparedUserWav {
    pub normalized_path: PathBuf,
    pub display_name: String,
    pub nsamples: u32,
    pub data_offset: u32,
}

pub fn prepare_wav_for_rompler(src_path: &Path, slot_index: u32) -> Result<PreparedUserWav, String> {
    let bytes = fs::read(src_path).map_err(|e| format!("Failed to read WAV: {e}"))?;
    let (mono_f32, src_sr) = decode_wav_to_mono_f32(&bytes)?;
    if mono_f32.is_empty() {
        return Err("WAV file contains 0 audio samples".to_string());
    }

    let resampled = resample_linear(&mono_f32, src_sr, TARGET_SAMPLE_RATE);
    let clamped_len = resampled.len().min(MAX_USER_SAMPLES);
    let mut pcm16: Vec<i16> = Vec::with_capacity(clamped_len);
    for &s in &resampled[..clamped_len] {
        pcm16.push((s.clamp(-1.0, 1.0) * 32767.0).round() as i16);
    }

    let cache_dir = std::env::temp_dir().join("tbd16_user_samples");
    fs::create_dir_all(&cache_dir).map_err(|e| format!("Failed to create sample cache: {e}"))?;
    let stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sample");
    let safe_stem: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
    let out_path = cache_dir.join(format!("slot_{slot_index:03}_{safe_stem}.wav"));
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
/// 44.1 kHz 16-bit mono PCM WAV stored in `out_dir` (or temp cache) ready for `ctagSampleRom`.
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
    let resampled = resample_linear(mono_f32, src_sr.max(8_000), TARGET_SAMPLE_RATE);
    let clamped_len = resampled.len().min(MAX_USER_SAMPLES);
    // Gentle peak normalize if recording is quiet (but never amplify pure noise floor)
    let peak = resampled[..clamped_len]
        .iter()
        .fold(0.0f32, |a, &b| a.max(b.abs()));
    let gain = if peak > 0.01 && peak < 0.85 {
        (0.88 / peak).min(6.0)
    } else {
        1.0
    };
    let mut pcm16: Vec<i16> = Vec::with_capacity(clamped_len);
    for &s in &resampled[..clamped_len] {
        pcm16.push(((s * gain).clamp(-1.0, 1.0) * 32767.0).round() as i16);
    }

    let dir = out_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("tbd16_user_samples"));
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create sample dir: {e}"))?;
    let safe_name: String = display_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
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

fn decode_wav_to_mono_f32(data: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file".to_string());
    }

    let mut pos = 12usize;
    let mut audio_format: u16 = 0;
    let mut num_channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut pcm_data: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let chunk_sz = u32::from_le_bytes([
            data[pos + 4],
            data[pos + 5],
            data[pos + 6],
            data[pos + 7],
        ]) as usize;
        pos += 8;
        let end = (pos + chunk_sz).min(data.len());
        let chunk = &data[pos..end];

        if id == b"fmt " && chunk.len() >= 16 {
            audio_format = u16::from_le_bytes([chunk[0], chunk[1]]);
            num_channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            sample_rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
            // Handle WAVE_FORMAT_EXTENSIBLE (0xFFFE)
            if audio_format == 0xFFFE && chunk.len() >= 26 {
                audio_format = u16::from_le_bytes([chunk[24], chunk[25]]);
            }
        } else if id == b"data" {
            pcm_data = Some(chunk);
        }

        pos = end + (chunk_sz & 1); // RIFF word-alignment padding
    }

    let raw = pcm_data.ok_or_else(|| "WAV missing 'data' chunk".to_string())?;
    if num_channels == 0 || sample_rate == 0 {
        return Err("WAV missing valid 'fmt ' chunk".to_string());
    }

    let ch = num_channels as usize;
    let bytes_per_sample = (bits_per_sample as usize) / 8;
    if bytes_per_sample == 0 {
        return Err("Unsupported WAV bit depth".to_string());
    }
    let frame_bytes = ch * bytes_per_sample;
    let num_frames = raw.len() / frame_bytes;
    let mut mono = Vec::with_capacity(num_frames);

    for f in 0..num_frames {
        let mut sum = 0.0f32;
        for c in 0..ch {
            let o = f * frame_bytes + c * bytes_per_sample;
            let sample = match (audio_format, bits_per_sample) {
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
                (3, 32) => f32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]),
                _ => {
                    return Err(format!(
                        "Unsupported WAV format={audio_format}, bits={bits_per_sample}"
                    ))
                }
            };
            sum += sample;
        }
        mono.push(sum / ch as f32);
    }

    Ok((mono, sample_rate))
}

fn resample_linear(input: &[f32], src_sr: u32, dst_sr: u32) -> Vec<f32> {
    if src_sr == dst_sr || input.len() < 2 {
        return input.to_vec();
    }
    let ratio = (src_sr as f64) / (dst_sr as f64);
    let out_len = ((input.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos.floor() as usize).min(input.len() - 1);
        let next = (idx + 1).min(input.len() - 1);
        let frac = (pos - idx as f64) as f32;
        out.push(input[idx] + (input[next] - input[idx]) * frac);
    }
    out
}

pub fn write_canonical_pcm16_wav(path: &Path, samples: &[i16], sr: u32) -> Result<(), String> {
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
    buf.extend_from_slice(&(sr * 2).to_le_bytes()); // byte rate
    buf.extend_from_slice(&2u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    fs::write(path, buf).map_err(|e| format!("Failed to write normalized WAV: {e}"))
}
