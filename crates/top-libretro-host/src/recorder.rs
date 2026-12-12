// SPDX-License-Identifier: MPL-2.0

use top_host_api::{AudioSink, PcmBatch, PixelFormat, VideoOut};
use xxhash_rust::xxh64::Xxh64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoDigest {
    None,
    Duplicate,
    Software(u64),
    Hardware,
}

/// Hashes delivered callback data. A surface hash covers dimensions, format
/// and visible pixel words in big-endian order, excluding pitch padding.
/// AUD1 covers the accepted PCM using the ADR-0005 §6 encoding.
#[derive(Default)]
pub struct DigestRecorder {
    pub video: Vec<VideoDigest>,
    pub audio: Vec<u64>,
}

impl DigestRecorder {
    pub fn record_video(&mut self, video: &VideoOut<'_>) {
        self.video.push(match video {
            VideoOut::None => VideoDigest::None,
            VideoOut::Duplicate => VideoDigest::Duplicate,
            VideoOut::Hardware(_) => VideoDigest::Hardware,
            VideoOut::Software(frame) => {
                let mut hash = Xxh64::new(0);
                hash.update(&frame.width.to_be_bytes());
                hash.update(&frame.height.to_be_bytes());
                hash.update(&(frame.format as u32).to_be_bytes());
                let bpp = if frame.format == PixelFormat::Xrgb8888 {
                    4
                } else {
                    2
                };
                let row_bytes = (frame.width as usize).saturating_mul(bpp);
                let pitch = frame.pitch as usize;
                if pitch >= row_bytes && pitch != 0 {
                    for row in frame.pixels.chunks(pitch).take(frame.height as usize) {
                        if let Some(visible) = row.get(..row_bytes) {
                            for pixel in visible.chunks_exact(bpp) {
                                if cfg!(target_endian = "big") {
                                    hash.update(pixel);
                                } else {
                                    let mut bytes = [0; 4];
                                    for (out, byte) in bytes.iter_mut().zip(pixel.iter().rev()) {
                                        *out = *byte;
                                    }
                                    hash.update(&bytes[..bpp]);
                                }
                            }
                        }
                    }
                }
                VideoDigest::Software(hash.digest())
            }
        });
    }
}

impl AudioSink for DigestRecorder {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let Ok(count) = u32::try_from(batch.frames.len()) else {
            return;
        };
        let mut hash = Xxh64::new(0);
        hash.update(b"AUD1");
        hash.update(&batch.first.to_be_bytes());
        hash.update(&count.to_be_bytes());
        for frame in batch.frames {
            for sample in frame {
                hash.update(&sample.to_be_bytes());
            }
        }
        self.audio.push(hash.digest());
    }
}
