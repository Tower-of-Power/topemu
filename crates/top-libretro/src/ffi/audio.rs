// SPDX-License-Identifier: MPL-2.0
use top_host_api::{AudioSink, PcmBatch};
use top_libretro_abi as abi;

#[derive(Clone, Copy)]
pub enum Delivery {
    Batch(abi::AudioSampleBatch),
    Single(abi::AudioSample),
    Silent,
}

impl Delivery {
    pub fn choose(batch: Option<abi::AudioSampleBatch>, single: Option<abi::AudioSample>) -> Self {
        if let Some(batch) = batch {
            Self::Batch(batch)
        } else {
            single.map_or(Self::Silent, Self::Single)
        }
    }
}

pub struct Audio {
    pub delivery: Delivery,
    pub dropped: u64,
    pub calls_left: usize,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        match self.delivery {
            Delivery::Batch(callback) => {
                let mut remaining = batch.frames;
                while self.calls_left != 0 && !remaining.is_empty() {
                    self.calls_left -= 1;
                    // SAFETY: pairs are contiguous native-endian interleaved
                    // i16 samples and remain borrowed for the synchronous call.
                    let accepted = unsafe { callback(remaining.as_ptr().cast(), remaining.len()) };
                    if accepted == 0 {
                        self.calls_left = 0;
                    }
                    remaining = &remaining[accepted.min(remaining.len())..];
                }
                self.dropped += remaining.len() as u64;
            }
            Delivery::Single(callback) => {
                for &[left, right] in batch.frames {
                    // SAFETY: the frontend supplied the callback for this session.
                    unsafe { callback(left, right) };
                }
            }
            Delivery::Silent => {}
        }
    }
}
