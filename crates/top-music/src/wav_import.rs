// SPDX-License-Identifier: MPL-2.0
//! Deterministic RIFF PCM import for the MD DAC. Stereo is averaged in signed
//! 16-bit space toward zero, then quantized to unsigned bytes. Resampling picks
//! the source frame at or immediately before each destination frame.
use std::io;

use crate::Sample;

const MAX_FRAMES: usize = 1_048_576;
const MAX_WAV_BYTES: u64 = 16 * 1024 * 1024;
const RATE: std::ops::RangeInclusive<u32> = 1000..=48_000;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Import a PCM WAV at the requested stored rate or the closest legal rate
/// to the WAV's native rate if none is supplied.
///
/// # Errors
/// Returns an error for unsupported PCM, truncated input or DAC size limits.
pub fn read(reader: impl io::Read, rate: Option<u32>) -> io::Result<Sample> {
    use io::Read as _;
    let mut bytes = Vec::new();
    reader.take(MAX_WAV_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_WAV_BYTES {
        return Err(invalid("WAV exceeds 16 MiB"));
    }
    decode(&bytes, rate)
}

fn decode(bytes: &[u8], rate: Option<u32>) -> io::Result<Sample> {
    let le32 = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap());
    let le16 = |bytes: &[u8]| u16::from_le_bytes(bytes.try_into().unwrap());
    let header = bytes
        .get(..12)
        .ok_or_else(|| invalid("Missing WAV header"))?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err(invalid("Expected RIFF/WAVE PCM"));
    }
    let end = u64::from(le32(&header[4..8])) + 8;
    if !(12..=bytes.len() as u64 + 1).contains(&end) {
        return Err(invalid("Invalid RIFF chunk length"));
    }
    let end = usize::try_from(end).unwrap();
    let mut chunks = &bytes[12..end.min(bytes.len())];
    let mut unpadded_final_chunk = false;
    let (mut format, mut data) = (None, None);
    while !chunks.is_empty() {
        let header = chunks
            .get(..8)
            .ok_or_else(|| invalid("Truncated WAV chunk header"))?;
        let size = usize::try_from(le32(&header[4..])).unwrap();
        let body = &chunks[8..];
        let payload = body
            .get(..size)
            .ok_or_else(|| invalid("Truncated WAV chunk"))?;
        match &header[..4] {
            b"fmt " if format.is_none() => format = Some(payload),
            b"data" if data.is_none() => data = Some(payload),
            _ => {}
        }
        chunks = body.get(size..).unwrap();
        if size % 2 == 1 {
            if chunks.is_empty() {
                unpadded_final_chunk = true;
            } else {
                chunks = &chunks[1..];
            }
        }
    }
    if end > bytes.len() && !unpadded_final_chunk {
        return Err(invalid("Invalid RIFF chunk length"));
    }
    let fmt = format
        .and_then(|fmt| fmt.get(..16))
        .ok_or_else(|| invalid("Missing PCM format"))?;
    let channels = usize::from(le16(&fmt[2..4]));
    let source_rate = le32(&fmt[4..8]);
    let bits = le16(&fmt[14..16]);
    if le16(&fmt[..2]) != 1
        || !matches!(channels, 1 | 2)
        || !matches!(bits, 8 | 16)
        || source_rate == 0
    {
        return Err(invalid(
            "Expected mono or stereo 8-bit or 16-bit integer PCM",
        ));
    }
    let width = usize::from(bits / 8);
    let stride = channels * width;
    let data = data.ok_or_else(|| invalid("Missing WAV data"))?;
    if data.is_empty() || data.len() % stride != 0 || usize::from(le16(&fmt[12..14])) != stride {
        return Err(invalid("Invalid PCM frame alignment or empty WAV"));
    }
    let rate = rate.unwrap_or(source_rate.clamp(*RATE.start(), *RATE.end()));
    if !RATE.contains(&rate) {
        return Err(invalid("DAC rate must be 1000–48000 Hz"));
    }
    let length = ((data.len() / stride) as u64 * u64::from(rate)).div_ceil(u64::from(source_rate));
    if length > MAX_FRAMES as u64 {
        return Err(invalid("Converted WAV exceeds 1,048,576 DAC frames"));
    }
    let pcm = (0..length)
        .map(|i| {
            let index =
                usize::try_from(i * u64::from(source_rate) / u64::from(rate)).unwrap() * stride;
            let sum: i32 = data[index..index + stride]
                .chunks_exact(width)
                .map(|value| {
                    if width == 1 {
                        (i32::from(value[0]) - 128) * 256
                    } else {
                        i32::from(i16::from_le_bytes(value.try_into().unwrap()))
                    }
                })
                .sum();
            u8::try_from((sum / i32::try_from(channels).unwrap() + 32768) / 256).unwrap()
        })
        .collect();
    Ok(Sample {
        rate,
        pcm,
        loop_bounds: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn accepts_missing_padding_after_final_odd_chunk() {
        let mut bytes = wav(8000, 8, 1, &[128, 10, 255]);
        let declared = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(bytes.pop(), Some(0));
        assert_eq!(decode(&bytes, None).unwrap().pcm, [128, 10, 255]);
        bytes[4..8].copy_from_slice(&(declared - 1).to_le_bytes());
        assert_eq!(decode(&bytes, None).unwrap().pcm, [128, 10, 255]);
    }

    fn wav(rate: u32, bits: u16, channels: u16, payload: &[u8]) -> Vec<u8> {
        let align = channels * (bits / 8);
        let size = u32::try_from(payload.len()).unwrap();
        let padded = size + size % 2;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + padded).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        wav.extend(channels.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * u32::from(align)).to_le_bytes());
        wav.extend(align.to_le_bytes());
        wav.extend(bits.to_le_bytes());
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        wav.extend(payload);
        if padded != size {
            wav.push(0);
        }
        wav
    }

    #[test]
    fn mono_u8_and_resampled_stereo_i16_have_stable_bytes() {
        let mono = wav(8000, 8, 1, &[0, 128, 255]);
        let sample = read(&mono[..], None).unwrap();
        assert_eq!(sample.pcm, [0, 128, 255]);
        assert_eq!(sample.rate, 8000);
        let payload: Vec<_> = [-32768_i16, 32767, -32768, -32768, 32767, 32767, 8192, 0]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();
        let stereo = wav(8000, 16, 2, &payload);
        let sample = read(&stereo[..], Some(12000)).unwrap();
        assert_eq!(sample.rate, 12000);
        assert_eq!(sample.pcm, [128, 128, 0, 255, 255, 144]);
        assert_eq!(
            format!("{:x}", Sha256::digest(&sample.pcm)),
            "3f2f82596f0178526dfd9be1329b3370a3a79101d875b3c2dbead2043cc25106"
        );
        assert!(read(&mono[..mono.len() - 2], None).is_err());
    }
}
