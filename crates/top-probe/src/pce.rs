// SPDX-License-Identifier: MPL-2.0
//! PC Engine video debugger data and storage attribution.

use top_core::Time;
use top_core::{
    Event,
    pce::{PceFact, PceObservation, StorageByte, TransferPhase},
};

pub use top_core::pce::{PceRasterView, PceSpace, PceVideoByte, PceVideoView, VideoOwner};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoWrite {
    pub at: Time,
    /// First written byte in the underlying block.
    pub storage: StorageByte,
    /// Byte count, with both lanes present for VDC memory.
    pub bytes: u8,
    /// Value written, in native word order for VDC memory.
    pub value: u16,
}

/// Translate an admitted video write into its native debugger storage range.
#[must_use]
pub fn video_write(event: &Event) -> Option<VideoWrite> {
    let Event::Pce(PceObservation { at, fact }) = *event else {
        return None;
    };
    match fact {
        PceFact::VideoBus {
            address,
            word,
            write: true,
            storage: Some(id),
            ..
        } => Some(VideoWrite {
            at,
            storage: StorageByte {
                id,
                offset: u32::from(address) * 2,
                lane: 0,
            },
            bytes: 2,
            value: word,
        }),
        PceFact::Transfer {
            address:
                top_core::pce::PceAddress::Mapped {
                    physical: 0x1f_e400..=0x1f_e7ff,
                    ..
                },
            write: true,
            phase:
                TransferPhase::Strobe {
                    data,
                    storage: Some(storage),
                    ..
                },
            ..
        } => Some(VideoWrite {
            at,
            storage,
            bytes: 1,
            value: u16::from(if storage.lane == 1 { data & 1 } else { data }),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_bus_write_reports_both_lanes_at_the_native_word() {
        let at = Time::pce(1024);
        let id = top_state_id();
        let event = Event::Pce(PceObservation {
            at,
            fact: PceFact::VideoBus {
                owner: VideoOwner::SatbDma,
                address: 0xff,
                word: 0x1234,
                write: true,
                storage: Some(id),
            },
        });
        let write = video_write(&event).unwrap();
        assert_eq!(
            write.storage,
            StorageByte {
                id,
                offset: 510,
                lane: 0
            }
        );
        assert_eq!((write.at, write.bytes, write.value), (at, 2, 0x1234));
    }

    fn top_state_id() -> top_core::MemId {
        top_core::MemId {
            path: *b"VDC0",
            key: 2,
        }
    }
}
