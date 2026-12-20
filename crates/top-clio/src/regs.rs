// SPDX-License-Identifier: MPL-2.0
//! Register decoding and host-side effects for the CLIO aperture.

use crate::interrupt::{BADBITS_DMA_MASK, DMA_MODE_MASK};
use crate::state::{DSPP_RELOAD, INITIAL_SEED, LINE_MASK, SLACK_MASK, XFRCNT_MASK};
use crate::{Clio, ClioRevision, ClioStandard, XbusCpuReadOp, XbusCpuWriteOp};

pub(crate) const PONBIT: u32 = 1;
pub(crate) const RODBIT: u32 = 1 << 1;
pub(crate) const DIPIRES: u32 = 1 << 6;
const RESET_CAUSES: u32 = PONBIT | RODBIT | DIPIRES;
const SOFTRES: u32 = 1 << 4;
const CLRDIP: u32 = 1 << 5;
const BIST: u32 = 7 << 9;
const FIFO_CHANNELS: u32 = 0x000f_1fff;
const DMA_REQUESTS: u32 = 0x601f_ffff;
const ARM_WR: u32 = 1 << 19;
const ARM_ACK: u32 = 1 << 17;
const DSPP_SLEEP: u32 = 1 << 2;

/// An ARM read from a word-aligned CLIO byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClioReadOutcome {
    Value(u32),
    /// The board checks DIPIR and device presence before running the read.
    /// A blocked or absent device produces a MADAM `CLIOT` abort.
    Xbus {
        op: XbusCpuReadOp,
        dev_sel: u8,
    },
    Unmapped,
}

/// DSPP reset requests forwarded to the DSPP host endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DsppResetKind {
    /// Clears the run bit and retains the reload register.
    Soft,
    /// Clears the run bit and restores the default reload register.
    Full,
}

/// The chip-local result of an ARM write. The board applies any forwarded
/// effect at the bus strobe or reset boundary specified by the board schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClioWriteOutcome {
    Done,
    /// Apply `Clio::soft_reset` after draining the requesting bus cycle.
    SoftReset {
        clear_dipir: bool,
    },
    /// A requested XBUS cycle. For `Select`, CLIO has already latched
    /// `dev_sel` and raised `ARMCTLRQ` when the board receives this outcome.
    Xbus {
        op: XbusCpuWriteOp,
        dev_sel: u8,
    },
    FifoInit(u32),
    DsppReset(DsppResetKind),
    DsppSemaphore {
        value: u16,
        ack_only: bool,
    },
    DsppMemWrite {
        packed: bool,
        is_program: bool,
        /// Byte offset from the base of the selected DSPP memory aperture.
        offset: u32,
        value: u32,
    },
    DsppControl {
        /// Byte offset from the base of the CLIO register aperture.
        offset: u32,
        value: u32,
    },
    Unmapped,
}

impl Clio {
    /// Observes a word without changing latches or issuing external cycles.
    /// External XBUS data and unmapped words peek as zero.
    #[must_use]
    pub fn peek_word(&self, offset: u32) -> u32 {
        if offset & 3 != 0 {
            return 0;
        }
        self.local_word(offset).unwrap_or(0)
    }

    /// Reads a word, acknowledging read-clear registers and advancing RAND.
    /// External reads are returned for the board to check with
    /// `dipir_allows_read` and execute or abort.
    #[must_use]
    pub fn read_word(&mut self, offset: u32) -> ClioReadOutcome {
        if offset & 3 != 0 {
            return ClioReadOutcome::Unmapped;
        }
        let op = match offset {
            0x0020 => return ClioReadOutcome::Value(core::mem::take(&mut self.state.audin)),
            0x0024 => return ClioReadOutcome::Value(core::mem::take(&mut self.state.audout)),
            0x003c => {
                let current = self.state.rand;
                self.state.rand = next_rand(current);
                return ClioReadOutcome::Value(current);
            }
            0x0540..=0x057f => XbusCpuReadOp::Poll,
            0x0580..=0x05bf => XbusCpuReadOp::CmdStat,
            0x05c0..=0x05ff => XbusCpuReadOp::Data,
            _ => {
                return self
                    .local_word(offset)
                    .map_or(ClioReadOutcome::Unmapped, ClioReadOutcome::Value);
            }
        };
        ClioReadOutcome::Xbus {
            op,
            dev_sel: self.state.dev_sel,
        }
    }

    /// Writes a word and returns deferred board effects. For XBUS writes the
    /// board checks `dipir_allows_write` before issuing the cycle.
    /// `EXPRST` and `DMARST` strobes on `SetExpCtl` are available in the
    /// original write word. This chip does not retain those pulse bits.
    #[must_use]
    pub fn write_word(&mut self, offset: u32, value: u32) -> ClioWriteOutcome {
        if offset & 3 != 0 {
            return ClioWriteOutcome::Unmapped;
        }
        match offset {
            0x0000..=0x0088 => self.write_system_word(offset, value),
            0x0100..=0x03ff => self.write_timer_dma_word(offset, value),
            0x0400..=0x05ff => self.write_expansion_word(offset, value),
            0x17d0..=0x37ff => self.write_dspp_word(offset, value),
            _ => ClioWriteOutcome::Unmapped,
        }
    }

    /// Reports whether GPIO pin 2 is driven high to select ROM2.
    #[must_use]
    pub const fn rom2_selected(&self) -> bool {
        self.state.adbio & 0x44 == 0x44
    }

    /// Reports whether GPIO pin 1 is driven high to enable audio.
    #[must_use]
    pub const fn audio_enabled(&self) -> bool {
        self.state.adbio & 0x22 == 0x22
    }

    /// Reports whether GPIO pin 3 is driven high to force the watchdog.
    #[must_use]
    pub const fn force_watchdog(&self) -> bool {
        self.state.adbio & 0x88 == 0x88
    }

    /// Sets external GPIO input levels for pins 1–3. Pin 0 remains the
    /// configured video-standard strap.
    pub fn set_external_pads(&mut self, pads: u8) {
        self.state.external_pads = pads & 0x0e;
    }

    /// Reads GPIO direction and live pin levels.
    #[must_use]
    pub fn adbio_read(&self) -> u32 {
        let ddr = self.state.adbio >> 4;
        let inputs =
            (self.state.external_pads & 0x0e) | u8::from(self.state.standard == ClioStandard::Pal);
        let pins = (self.state.adbio & ddr) | (inputs & !ddr);
        u32::from((self.state.adbio & 0xf0) | pins)
    }

    fn local_word(&self, offset: u32) -> Option<u32> {
        let state = &self.state;
        let value = match offset {
            0x0000 => state.revision.register(),
            0x0004 => state.csysbits,
            0x0008 => u32::from(state.vint0),
            0x000c => u32::from(state.vint1),
            0x0010 => self.anvil_read(state.dig_vid_enc),
            0x0014 => self.anvil_read(state.sbus_state),
            0x0020 => state.audin,
            0x0024 => state.audout,
            0x0028 => self.cstatbits_read(),
            0x002c | 0x0300 => 0,
            0x0030 => u32::from(state.hcnt),
            0x0034 => (u32::from(state.f0_odd) << 11) | u32::from(state.vcnt),
            0x0038 => state.seed,
            0x003c => state.rand,
            0x0040 | 0x0044 => self.int0_pending_effective(),
            0x0048 | 0x004c => self.int0_enable_effective(),
            0x0050 | 0x0054 => state.dma_mode,
            0x0058 => state.badbits,
            0x0060 | 0x0064 => self.int1_pending_effective(),
            0x0068 | 0x006c => state.int1_enable,
            0x0080 => u32::from(state.hdelay),
            0x0084 => self.adbio_read(),
            0x0088 => state.adbctl,
            0x0100..=0x017c => {
                let timer = ((offset - 0x0100) / 8) as usize;
                if offset & 4 == 0 {
                    u32::from(state.timer_count[timer])
                } else {
                    u32::from(state.timer_reload[timer])
                }
            }
            0x0200 | 0x0204 => self.timer_controls(false),
            0x0208 | 0x020c => self.timer_controls(true),
            0x0220 => u32::from(state.slack),
            0x0304 | 0x0308 => state.dma_req_en,
            0x0380..=0x03b0 => u32::from(state.ei_fifo_stat[((offset - 0x0380) / 4) as usize]),
            0x03c0..=0x03cc => u32::from(state.eo_fifo_stat[((offset - 0x03c0) / 4) as usize]),
            0x0400 | 0x0404 => state.exp_ctl,
            0x0408 => state.type0_4,
            0x040c => state.xfrcnt,
            0x0410 => u32::from(state.dipir1),
            0x0414 => u32::from(state.dipir2),
            0x0500..=0x053f => u32::from(state.dev_sel),
            _ => return self.dspp_word(offset),
        };
        Some(value)
    }

    fn dspp_word(&self, offset: u32) -> Option<u32> {
        let state = &self.state;
        let value = match offset {
            0x17d0 => state.semaphore,
            0x17e0 => state.dspp_dma,
            0x17f0 => u32::from(state.noise),
            0x17f4 => u32::from(state.dspp_pc),
            0x17f8 => u32::from(state.dspp_nr),
            0x17fc => state.dspp_gw,
            0x39dc => (u32::from(state.dspp_int) << 16) | u32::from(state.dspp_reload),
            0x3fb8 => u32::from(state.dspp_int),
            0x3fbc => u32::from(state.dspp_reload),
            0x3800..=0x39ff | 0x3c00..=0x3fff => 0,
            _ => return None,
        };
        Some(value)
    }

    fn anvil_read(&self, word: u32) -> u32 {
        if self.state.revision == ClioRevision::Anvil {
            word
        } else {
            0
        }
    }

    fn cstatbits_read(&self) -> u32 {
        self.state.cstatbits
            | (self.state.csysbits & BIST)
            | (u32::from(self.state.wdog_count == 8) << 3)
            | (u32::from(self.wdog_pin()) << 2)
    }

    fn write_system_word(&mut self, offset: u32, value: u32) -> ClioWriteOutcome {
        match offset {
            0x0004 => self.state.csysbits = value & (0xffff_0000 | BIST),
            0x0008 => self.state.vint0 = low_half(value) & LINE_MASK,
            0x000c => self.state.vint1 = low_half(value) & LINE_MASK,
            0x0010 | 0x0014 => {
                if self.state.revision == ClioRevision::Anvil {
                    if offset == 0x0010 {
                        self.state.dig_vid_enc = value;
                    } else {
                        self.state.sbus_state = value;
                    }
                }
            }
            0x0020 => self.state.audin = value,
            0x0024 => self.state.audout = value,
            0x0028 => {
                self.state.cstatbits &= value | !RESET_CAUSES;
                if value & SOFTRES != 0 {
                    return ClioWriteOutcome::SoftReset {
                        clear_dipir: value & CLRDIP != 0,
                    };
                }
            }
            0x002c => {
                if value & 0x0f == 0x0b {
                    self.state.wdog_armed = true;
                    self.state.wdog_count = 0;
                }
            }
            0x0030 => self.set_hcnt(low_half(value)),
            0x0034 => self.set_vcnt(low_half(value)),
            0x0038 => {
                self.state.seed = value;
                self.state.rand = if value == 0 { INITIAL_SEED } else { value };
                self.state.vdlp.seed_dither(value);
            }
            0x0040 => self.raise_int0(value),
            0x0044 => self.clear_int0(value),
            0x0048 | 0x004c => self.write_int0_enable(value, offset == 0x0048),
            0x0050 => self.state.dma_mode |= value & DMA_MODE_MASK,
            0x0054 => self.state.dma_mode &= !(value & DMA_MODE_MASK),
            0x0058 => self.state.badbits &= !BADBITS_DMA_MASK,
            0x0060 => self.raise_int1(value),
            0x0064 => self.clear_int1(value),
            0x0068 => self.state.int1_enable |= value,
            0x006c => self.state.int1_enable &= !value,
            0x0080 => self.state.hdelay = value.to_le_bytes()[0],
            0x0084 => self.state.adbio = value.to_le_bytes()[0],
            0x0088 => self.state.adbctl = value & 3,
            _ => return ClioWriteOutcome::Unmapped,
        }
        ClioWriteOutcome::Done
    }

    fn write_timer_dma_word(&mut self, offset: u32, value: u32) -> ClioWriteOutcome {
        match offset {
            0x0100..=0x017c => {
                let timer = ((offset - 0x0100) / 8) as usize;
                if offset & 4 == 0 {
                    self.state.timer_count[timer] = low_half(value);
                } else {
                    self.state.timer_reload[timer] = low_half(value);
                }
            }
            0x0200 | 0x0204 | 0x0208 | 0x020c => {
                self.write_timer_controls(offset & 8 != 0, offset & 4 == 0, value);
            }
            0x0220 => self.state.slack = low_half(value) & SLACK_MASK,
            0x0300 => {
                self.init_fifos(value);
                return ClioWriteOutcome::FifoInit(value);
            }
            0x0304 => self.state.dma_req_en |= value & DMA_REQUESTS,
            0x0308 => self.state.dma_req_en &= !(value & DMA_REQUESTS),
            _ => return ClioWriteOutcome::Unmapped,
        }
        ClioWriteOutcome::Done
    }

    fn init_fifos(&mut self, value: u32) {
        let selected = value & FIFO_CHANNELS;
        self.state.dma_req_en &= !selected;
        self.state.badbits &= !selected;
        for (index, status) in self.state.ei_fifo_stat.iter_mut().enumerate() {
            if selected & (1 << index) != 0 {
                *status = 0;
            }
        }
        for (index, status) in self.state.eo_fifo_stat.iter_mut().enumerate() {
            if selected & (1 << (index + 16)) != 0 {
                *status = 0;
            }
        }
    }

    fn write_expansion_word(&mut self, offset: u32, value: u32) -> ClioWriteOutcome {
        let byte = value.to_le_bytes()[0];
        let op = match offset {
            0x0400 => {
                self.set_exp_ctl(value);
                return ClioWriteOutcome::Done;
            }
            0x0404 => {
                self.clear_exp_ctl(value);
                return ClioWriteOutcome::Done;
            }
            0x0408 => {
                self.state.type0_4 = value;
                return ClioWriteOutcome::Done;
            }
            0x040c => {
                self.state.xfrcnt = value & XFRCNT_MASK;
                return ClioWriteOutcome::Done;
            }
            0x0500..=0x053f => {
                self.select_xbus(byte);
                XbusCpuWriteOp::Select(byte)
            }
            0x0540..=0x057f => XbusCpuWriteOp::Poll(byte),
            0x0580..=0x05bf => XbusCpuWriteOp::CmdStat(byte),
            0x05c0..=0x05ff => XbusCpuWriteOp::Data(byte),
            _ => return ClioWriteOutcome::Unmapped,
        };
        ClioWriteOutcome::Xbus {
            op,
            dev_sel: self.state.dev_sel,
        }
    }

    fn write_dspp_word(&mut self, offset: u32, value: u32) -> ClioWriteOutcome {
        match offset {
            0x17d0 => {
                let value = low_half(value);
                self.state.semaphore = u32::from(value) | ARM_WR;
                ClioWriteOutcome::DsppSemaphore {
                    value,
                    ack_only: false,
                }
            }
            0x17d4 => {
                self.state.semaphore |= ARM_ACK;
                ClioWriteOutcome::DsppSemaphore {
                    value: 0,
                    ack_only: true,
                }
            }
            0x17e0 => {
                self.state.dspp_dma = value;
                ClioWriteOutcome::DsppControl { offset, value }
            }
            0x17e4 | 0x17e8 => {
                self.state.dspp_gw &= !1;
                let kind = if offset == 0x17e4 {
                    DsppResetKind::Soft
                } else {
                    self.state.dspp_reload = DSPP_RELOAD;
                    DsppResetKind::Full
                };
                ClioWriteOutcome::DsppReset(kind)
            }
            0x17fc => {
                self.state.dspp_gw = (self.state.dspp_gw & DSPP_SLEEP) | (value & 0x1b);
                ClioWriteOutcome::DsppControl { offset, value }
            }
            0x1800..=0x1fff => dspp_memory(offset - 0x1800, value, true, true),
            0x2000..=0x2fff => dspp_memory(offset - 0x2000, value, false, true),
            0x3000..=0x33ff => dspp_memory(offset - 0x3000, value, true, false),
            0x3400..=0x37ff => dspp_memory(offset - 0x3400, value, false, false),
            _ => ClioWriteOutcome::Unmapped,
        }
    }
}

fn dspp_memory(offset: u32, value: u32, packed: bool, is_program: bool) -> ClioWriteOutcome {
    ClioWriteOutcome::DsppMemWrite {
        packed,
        is_program,
        offset,
        value,
    }
}

fn low_half(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

pub(crate) fn next_rand(mut value: u32) -> u32 {
    // Deterministic substitute for the unverified hardware generator (U-1048).
    value ^= value << 13;
    value ^= value >> 17;
    value ^ (value << 5)
}
