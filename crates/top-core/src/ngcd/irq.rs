// SPDX-License-Identifier: MPL-2.0
//! Board request, status and acknowledge latches (S-NGCD-SYS §3).
use top_state::pod_struct;

const VBLANK: u8 = 0x01;
const TIMER: u8 = 0x02;
const COMM: u8 = 0x10;
const DECODER: u8 = 0x20;

#[derive(Clone, Copy, Default)]
pub(super) struct Irq {
    pub(super) cd_mask: u16,
    vblank_mask: u16,
    vblank_latched: bool,
    pub(super) comm_enabled: bool,
    pub(super) status: u8,
    pending: u8,
}

pod_struct!(Irq {
    1 => cd_mask: u16, 2 => vblank_mask: u16, 3 => vblank_latched: bool,
    4 => comm_enabled: bool, 5 => status: u8, 6 => pending: u8,
});

impl Irq {
    pub(super) const fn vblank_mask(self) -> u16 {
        self.vblank_mask
    }

    pub(super) fn set_vblank_mask(&mut self, value: u16) {
        self.vblank_mask = value;
        if value & 0x30 == 0x30 && core::mem::take(&mut self.vblank_latched) {
            self.pending |= VBLANK;
        }
    }

    pub(super) fn vblank(&mut self) {
        if self.vblank_mask & 0x30 == 0x30 {
            self.pending |= VBLANK;
        } else {
            self.vblank_latched = true;
        }
    }

    pub(super) fn timer(&mut self) {
        self.pending |= TIMER;
    }

    pub(super) const fn communication_unmasked(self) -> bool {
        self.cd_mask & 0x0050 == 0x0050
    }

    pub(super) fn communication(&mut self) {
        if self.comm_enabled && self.communication_unmasked() {
            self.assert_cd(COMM);
        }
    }

    pub(super) const fn decoder_enabled(self) -> bool {
        self.cd_mask & 0x0500 == 0x0500
    }

    pub(super) const fn decoder_pending(self) -> bool {
        self.status & DECODER != 0
    }

    pub(super) fn decoder(&mut self) {
        if self.decoder_enabled() {
            self.assert_cd(DECODER);
        }
    }

    fn assert_cd(&mut self, source: u8) {
        self.status |= source;
        self.pending |= source;
    }

    pub(super) const fn level(self) -> u8 {
        if self.pending & TIMER != 0 {
            3
        } else if self.pending & (DECODER | COMM) != 0 {
            2
        } else if self.pending & VBLANK != 0 {
            1
        } else {
            0
        }
    }

    pub(super) fn acknowledge(&mut self, level: u8) -> Option<u8> {
        let (source, vector) = match level {
            3 => (TIMER, 0x19),
            2 if self.pending & DECODER != 0 => (DECODER, 0x15),
            2 => (COMM, 0x16),
            1 => (VBLANK, 0x1a),
            _ => return None,
        };
        if self.pending & source == 0 {
            return None;
        }
        self.pending &= !source;
        Some(vector)
    }

    pub(super) fn acknowledge_cd(&mut self, bits: u8) {
        let clear = bits & (DECODER | COMM);
        self.status &= !clear;
        self.pending &= !clear;
    }

    pub(super) fn acknowledge_video(&mut self, bits: u16) {
        if bits & 3 != 0 {
            self.pending &= !TIMER;
        }
        if bits & 4 != 0 {
            self.pending &= !VBLANK;
            self.vblank_latched = false;
        }
    }

    pub(super) const fn valid(self) -> bool {
        self.status & !(COMM | DECODER) == 0
            && self.pending & !(VBLANK | TIMER | self.status) == 0
            && (!self.vblank_latched || self.vblank_mask & 0x30 != 0x30)
    }
}
