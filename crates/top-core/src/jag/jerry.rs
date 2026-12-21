// SPDX-License-Identifier: MPL-2.0
//! Jerry adapter for #635. Install the DSP behind the host aperture and use
//! DSP for external traffic. Sample timers and SSI here, feed DSP IRQ1 for
//! SSI, and return DINT for Tom source 4 and GPU IRQ1. The board supplies
//! the separately resolved wave ROM through Jerry's wave aperture.

use super::{bus::Beat, device::Device, machine::DSP};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JJRY", [4, 0, 0, 0]);
pub(super) const DSP_CHUNK: ([u8; 4], [u8; 4]) = (*b"JRIS", [4, 1, 0, 0]);
pub(super) const AUDIO_CHUNK: ([u8; 4], [u8; 4]) = (*b"JAUD", [8, 0, 0, 0]);

#[derive(Default)]
pub(super) struct Jerry;

impl Device for Jerry {
    fn mmio(&mut self, beat: Beat, write: bool, _: u64) -> Option<u64> {
        if write {
            return None;
        }
        let reset = match beat.addr & !1 {
            0xf1_0020 | 0xf1_a148 | 0xf1_a14c | 0xf1_a150 => 0,
            0xf1_0032 => 0x2100,
            _ => return None,
        };
        Some(beat.select_word(reset))
    }
}

impl Jerry {
    pub const MASTER: u8 = DSP;
    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn dma_enabled(&self) -> bool {
        false
    }
    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn settle(&mut self, _sources: u8) -> bool {
        false
    }
    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn close_audio(&mut self, _at: u64) {}
}
