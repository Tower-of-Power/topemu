// SPDX-License-Identifier: MPL-2.0
//! MADAM `0x0000..=0x07FC` register decode, abort latching, fences and wait states.

use crate::Madam;
use crate::audio_dma::AUDIO_DMA_IDLE;
use crate::state::{
    ABORT_MASK, DMA_PBUS_LEN_INDEX, DMA_VDL_HEAD_INDEX, HCNT_MASK, MATRIX_CTRL_MASK,
    MATRIX_STATUS_MASK, STATUS_MASK,
};

/// MADAM `ABORT` (`0x0020`) cause bit masks (spec register map).
pub mod abort {
    /// Bit 0: ROM fault.
    pub const ROM_FAULT: u32 = 1 << 0;
    /// Bit 1: ROM write.
    pub const ROM_WRITE: u32 = 1 << 1;
    /// Bit 2: CLIO / XBUS ready timeout (`CLIOT`).
    pub const CLIOT: u32 = 1 << 2;
    /// Bit 3: User-mode MMIO access.
    pub const USER_MMIO: u32 = 1 << 3;
    /// Bit 5: User-mode write blocked by RAM fence.
    pub const FENCE: u32 = 1 << 5;
    /// Bit 6: Virtual page fault.
    pub const VIRT_PAGE: u32 = 1 << 6;
    /// Bit 7: Address range fault.
    pub const ADDR_RANGE: u32 = 1 << 7;
    /// Bit 8: CPU SPORT access while serial clocks run.
    pub const SPORT_SERIAL: u32 = 1 << 8;
    /// Bit 9: Byte write to MMIO aperture (`BITE`).
    pub const BITE: u32 = 1 << 9;
    /// Bit 10: Bad address decode.
    pub const BAD_DECODE: u32 = 1 << 10;
    /// Bit 11: Live CEL shape/PIP access.
    pub const LIVE_CEL: u32 = 1 << 11;
    /// Bit 12: Word access at an unaligned byte address (`BWACC`).
    pub const BWACC: u32 = 1 << 12;
}

/// `MCTL` (`0x0008`) control bit masks.
pub mod mctl {
    /// Bit 13: CLUT DMA gate.
    pub const CLUT_DMA: u32 = 1 << 13;
    /// Bit 14: Video transfer gate (`VSCTXEN`).
    pub const VIDEO_DMA: u32 = 1 << 14;
    /// Bit 15: Player-bus DMA gate (`PLAYXEN`).
    pub const PBUS_DMA: u32 = 1 << 15;
    /// Bit 16: RAM user-write fence enable.
    pub const FENCE_EN: u32 = 1 << 16;
    /// Bit 17: `SlipStream` gate.
    pub const SLIPSTREAM: u32 = 1 << 17;
    /// Bit 19: Fence layout select.
    pub const FENCE_LAYOUT: u32 = 1 << 19;
    /// Bit 20: Video standard select on Preen.
    pub const PREEN_STANDARD: u32 = 1 << 20;
    /// Bit 21: Horizontal counter (`HCNT`) write enable.
    pub const HCNT_WRITE_EN: u32 = 1 << 21;
}

const STATUS_CEL_ON: u32 = 1 << 4;
const STATUS_CEL_PAUSED: u32 = 1 << 5;
const STATUS_CEL_END: u32 = 1 << 6;
const STATUS_PAUSE_REQ: u32 = 1 << 7;

const PRIV_SYSRAM_BITS: u32 = 0x0000_0007;

/// Bus region classified for MADAM wait-state calculation (spec note 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadamBusRegion {
    /// ARM60 internal cycle (`nMREQ = 1`).
    Internal,
    /// Fitted DRAM (`0x0000_0000..=0x001F_FFFF`) or VRAM (`0x0020_0000..=0x002F_FFFF`).
    Ram,
    /// MADAM register aperture (`0x0330_0000..=0x0330_07FF`).
    Madam,
    /// CLIO register aperture (`0x0340_0000..=0x0340_3FFF`).
    Clio,
    /// ROM1, ROM2, reset shadow, or high ROM alias.
    Rom,
    /// SPORT VRAM serial transfer read.
    SportRead,
    /// SPORT VRAM serial transfer write.
    SportWrite,
    /// Short `SlowBus` cycle (e.g. NVRAM / short peripheral).
    SlowBusShort,
    /// Long `SlowBus` cycle.
    SlowBusLong,
}

impl Madam {
    /// Side-effect-free word read from a byte offset within `0x0000..=0x07FC`.
    /// Unaligned or unmapped offsets return `0`.
    #[must_use]
    pub fn peek_word(&self, offset: u32) -> u32 {
        if offset & 3 != 0 || offset >= crate::WINDOW_SIZE {
            return 0;
        }
        let s = &self.state;
        match offset {
            0x0000 => s.rev_reg,
            0x0004 => s.msysbits,
            0x0008 => s.mctl,
            0x000C => s.sltime,
            0x0020 => s.abort,
            0x0024 => s.priv_fault,
            0x0028 => s.status,
            0x0040 => u32::from(s.hcnt),
            0x0044 => s.anvil_feature,
            0x0110 => s.cel_ctl0,
            0x0120 => s.ppmpc,
            0x0130..=0x013C => s.regctl[((offset - 0x0130) / 4) as usize],
            0x0140..=0x015C => s.cel_geom[((offset - 0x0140) / 4) as usize],
            0x0180..=0x01FC => u32::from(s.plut[((offset - 0x0180) / 4) as usize]),
            0x0230 => s.fence[0] >> 16,
            0x0234 => s.fence[0] & 0xFFFF,
            0x0238 => s.fence[1] >> 16,
            0x023C => s.fence[1] & 0xFFFF,
            0x0270 => s.fence[2] >> 16,
            0x0274 => s.fence[2] & 0xFFFF,
            0x0278 => s.fence[3] >> 16,
            0x027C => s.fence[3] & 0xFFFF,
            0x0300..=0x03FC => s.mmu_slots[((offset - 0x0300) / 4) as usize],
            0x0400..=0x05FC => s.dma_stack[((offset - 0x0400) / 4) as usize],
            0x0600..=0x069C => s.matrix_stack[((offset - 0x0600) / 4) as usize],
            0x07F0 | 0x07F4 => s.matrix_ctrl,
            0x07F8 => s.matrix_status,
            _ => 0,
        }
    }

    /// Reads a word from the MADAM register file.
    #[must_use]
    pub fn read_word(&mut self, offset: u32) -> u32 {
        self.peek_word(offset)
    }

    /// Writes a word to the MADAM register file at `offset` (`0x0000..=0x07FC`).
    pub fn write_word(&mut self, offset: u32, value: u32) {
        if offset & 3 != 0 || offset >= crate::WINDOW_SIZE {
            return;
        }
        match offset {
            0x0000 => self.state.rev_reg = value,
            0x0004 => self.state.msysbits = value,
            0x0008 => {
                self.state.mctl = value;
                if value & mctl::PBUS_DMA == 0 {
                    self.state.pbus_effect = None;
                }
            }
            0x000C => self.state.sltime = value,
            0x0020 => self.state.abort = 0,
            0x0024 => {
                // Clearing write resets latched DMA privilege fault bits [6:3]
                // while writing legacy SYSRAM bits [2:0].
                self.state.priv_fault = value & PRIV_SYSRAM_BITS;
            }
            0x0028 => self.state.status = value & STATUS_MASK,
            0x0040 => {
                if self.state.mctl & mctl::HCNT_WRITE_EN != 0 {
                    self.state.hcnt = low_half(value) & HCNT_MASK;
                }
            }
            0x0044 => self.state.anvil_feature = value,
            0x0100 => {
                // CORE1 stub (full CEL execution lands in #614): complete cleanly
                // so firmware polling CEL-on does not spin indefinitely.
                self.state.status &= !(STATUS_CEL_ON | STATUS_CEL_PAUSED | STATUS_PAUSE_REQ);
                self.state.status |= STATUS_CEL_END;
            }
            0x0104 => {
                // SPRSTOP discards in-flight CEL work and clears busy/pause flags.
                self.state.status &= !(STATUS_CEL_ON | STATUS_CEL_PAUSED | STATUS_PAUSE_REQ);
            }
            0x0108 => {
                // SPRCNTU clears pause flags and resumes.
                self.state.status &= !(STATUS_CEL_PAUSED | STATUS_PAUSE_REQ);
            }
            0x010C => {
                // SPRPAUS latches pause request when CEL is active.
                if self.state.status & STATUS_CEL_ON != 0 {
                    self.state.status |= STATUS_PAUSE_REQ | STATUS_CEL_PAUSED;
                }
            }
            0x0110 => self.state.cel_ctl0 = value,
            0x0120 => self.state.ppmpc = value,
            0x0130..=0x013C => self.state.regctl[((offset - 0x0130) / 4) as usize] = value,
            0x0140..=0x015C => self.state.cel_geom[((offset - 0x0140) / 4) as usize] = value,
            0x0180..=0x01BC => {
                let pair = ((offset - 0x0180) / 4) as usize;
                let [b3, b2, b1, b0] = value.to_be_bytes();
                self.state.plut[pair * 2] = u16::from_be_bytes([b3, b2]);
                self.state.plut[pair * 2 + 1] = u16::from_be_bytes([b1, b0]);
            }
            0x0218 => self.state.fence[0] = value,
            0x021C => self.state.fence[1] = value,
            0x0238 => self.state.fence[2] = value,
            0x023C => self.state.fence[3] = value,
            0x0300..=0x03FC => self.state.mmu_slots[((offset - 0x0300) / 4) as usize] = value,
            0x0400..=0x04CC | 0x0500..=0x053C => self.write_audio_dma_word(offset, value),
            0x0570..=0x057C => self.write_pbus_word(offset, value),
            0x04D0..=0x04FC | 0x0540..=0x056C | 0x0580..=0x05FC => {
                self.state.dma_stack[((offset - 0x0400) / 4) as usize] = value;
            }
            0x0600..=0x069C => self.state.matrix_stack[((offset - 0x0600) / 4) as usize] = value,
            0x07F0 => self.state.matrix_ctrl |= value & MATRIX_CTRL_MASK,
            0x07F4 => self.state.matrix_ctrl &= !(value & MATRIX_CTRL_MASK),
            0x07FC => {
                // CORE1 stub (full matrix math lands in #654): record op nibble
                // with busy bits [1:0] clear so status polling completes.
                let op = (value & 0x0F) << 4;
                self.state.matrix_status = op & MATRIX_STATUS_MASK;
            }
            _ => {}
        }
    }

    /// Latches the first bus abort fault until cleared by a write to `0x0020`.
    pub fn record_abort(&mut self, bit: u32) {
        let masked = bit & ABORT_MASK;
        if self.state.abort == 0 && masked != 0 {
            self.state.abort = masked;
        }
    }

    /// Latches DMA / SPORT privilege fault bits in `0x0024` until cleared by software.
    pub fn record_priv_fault(&mut self, bit: u32) {
        self.state.priv_fault |= bit & crate::state::PRIV_MASK;
    }

    /// Resynchronizes MADAM's horizontal counter to `1` on CLIO's `PCSC` pulse
    /// (ADR-0026 cross-spec reconciliations, CLIO lines 366–369).
    pub fn on_pcsc(&mut self) {
        self.state.hcnt = 1;
    }

    /// Returns whether a CPU user-mode write to `addr` is allowed by the Green
    /// RAM protection fence (`MCTL` bit 16 and fence words `0..4`, spec note 1).
    ///
    /// When `MCTL` bit 16 is clear, fences are disabled and every RAM write is
    /// permitted. When enabled, a set fence bit allows user writes to its block
    /// (32 KiB per bit across 2 MiB DRAM in words 0–1; 16 KiB per bit across
    /// 1 MiB VRAM in words 2–3) and a clear bit blocks the write.
    #[must_use]
    pub const fn fence_allows_user_write(&self, addr: u32) -> bool {
        if self.state.mctl & mctl::FENCE_EN == 0 {
            return true;
        }
        if addr < 0x0020_0000 {
            let block = (addr >> 15) & 63;
            let word = (block >> 5) as usize;
            let bit = block & 31;
            (self.state.fence[word] >> bit) & 1 != 0
        } else if addr < 0x0030_0000 {
            let block = ((addr - 0x0020_0000) >> 14) & 63;
            let word = 2 + ((block >> 5) as usize);
            let bit = block & 31;
            (self.state.fence[word] >> bit) & 1 != 0
        } else {
            true
        }
    }

    /// Returns the CPU cycle duration in 25 MHz B-ticks (40 ns system ticks at
    /// stock) matching the official wait-state baseline (spec note 2).
    #[must_use]
    pub const fn cpu_cycle_b_ticks(
        &self,
        region: MadamBusRegion,
        sequential: bool,
        after_internal: bool,
    ) -> u32 {
        match region {
            MadamBusRegion::Internal => 2,
            MadamBusRegion::Ram => {
                if sequential {
                    2
                } else if after_internal {
                    3
                } else {
                    5
                }
            }
            MadamBusRegion::Madam => {
                if sequential {
                    2
                } else {
                    5
                }
            }
            MadamBusRegion::Clio => {
                if sequential {
                    3
                } else {
                    5
                }
            }
            MadamBusRegion::Rom => {
                let rom_field = self.state.sltime & 0x1F;
                if rom_field == 0 {
                    35
                } else {
                    4 * (rom_field + 2)
                }
            }
            MadamBusRegion::SportRead => 7,
            MadamBusRegion::SportWrite => 6,
            MadamBusRegion::SlowBusShort => {
                let field = (self.state.sltime >> 10) & 0x1F;
                if field == 0 { 7 } else { field + 2 }
            }
            MadamBusRegion::SlowBusLong => {
                let field = (self.state.sltime >> 5) & 0x1F;
                if field == 0 { 13 } else { field + 2 }
            }
        }
    }

    /// Current `MCTL` (`0x0008`) register value.
    #[must_use]
    pub const fn mctl(&self) -> u32 {
        self.state.mctl
    }

    /// Current `ABORT` (`0x0020`) register value.
    #[must_use]
    pub const fn abort(&self) -> u32 {
        self.state.abort
    }

    /// Current `HCNT` (`0x0040`) register value.
    #[must_use]
    pub const fn hcnt(&self) -> u16 {
        self.state.hcnt
    }

    /// Current `AnvilFeature` (`0x0044`) register value.
    #[must_use]
    pub const fn anvil_feature(&self) -> u32 {
        self.state.anvil_feature
    }

    /// Current VDL header pointer (`0x0580`).
    #[must_use]
    pub const fn vdl_head(&self) -> u32 {
        self.state.dma_stack[DMA_VDL_HEAD_INDEX]
    }

    /// Current player-bus DMA length (`0x0574`).
    #[must_use]
    pub const fn pbus_len(&self) -> u32 {
        self.state.dma_stack[DMA_PBUS_LEN_INDEX]
    }

    /// Stops CEL and player-port work on software reset while preserving RAM configuration,
    /// fences, DMA descriptors and other registers (`board.rs` note 8).
    pub fn soft_reset(&mut self) {
        self.state.status &= !(STATUS_CEL_ON | STATUS_CEL_PAUSED | STATUS_PAUSE_REQ);
        self.state.mctl &= !mctl::PBUS_DMA;
        self.state.pbus_effect = None;
        self.state.audio_channel = AUDIO_DMA_IDLE;
        self.state.audio_beats_left = 0;
        self.state.audio_effect = None;
        self.state.audio_gap_until = 0;
    }
}

const fn low_half(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}
