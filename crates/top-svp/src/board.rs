// SPDX-License-Identifier: MPL-2.0
use top_bus::observe::svp::{self, Access, Word};
use top_bus::{CycleKind, CycleReq, Size};
use top_time::Time;

use crate::state::PmcPhase;
use crate::{Halt, PmcReadback, Request, Resource, Svp, word};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostResponse {
    pub acknowledged: bool,
    /// Read value and mask packed in the low bytes of the requested size.
    pub data: u16,
    pub mask: u16,
}

impl HostResponse {
    const OPEN: Self = Self {
        acknowledged: false,
        data: 0,
        mask: 0,
    };
}

#[derive(Clone, Copy)]
enum HostTarget {
    Rom,
    Dram(usize),
    Cell(usize),
    Xst,
    Status,
    Halt,
    UndrivenControl,
    Unused,
    Open,
}

impl HostTarget {
    const fn decode(address: u32) -> Self {
        let w = ((address & 0x1_ffff) >> 1) as usize;
        match address {
            0..=0x1f_ffff => Self::Rom,
            0x30_0000..=0x37_ffff => Self::Dram(w),
            0x39_0000..=0x39_ffff => {
                let w = w & 0x7fff;
                Self::Cell((w & 0x7001) | ((w & 0x003e) << 6) | ((w & 0x0fc0) >> 5))
            }
            0x3a_0000..=0x3a_ffff => {
                Self::Cell((w & 0x7801) | ((w & 0x001e) << 6) | ((w & 0x07e0) >> 4))
            }
            0x3b_0000..=0x3f_ffff => Self::Unused,
            0xa1_5000..=0xa1_5003 => Self::Xst,
            0xa1_5004..=0xa1_5005 => Self::Status,
            0xa1_5006..=0xa1_5007 => Self::Halt,
            0xa1_5008..=0xa1_500f => Self::UndrivenControl,
            _ => Self::Open,
        }
    }
}

impl Svp<'_> {
    /// Linear backing for a CPU read at this byte address. Even a byte
    /// sample comes from a whole word. A short last word drives $FFFF via
    /// `host_sample` instead. DMA must always go through `dma_source`.
    #[must_use]
    pub fn host_rom(&self, address: u32) -> Option<&[u8]> {
        (matches!(HostTarget::decode(address), HostTarget::Rom)
            && ((address | 1) as usize) < self.rom.len())
        .then_some(self.rom.as_ref())
    }

    /// Resolve host aliases with the same lane and cell decoder as the effect.
    #[must_use]
    pub fn host_origins(&self, req: &CycleReq) -> [top_bus::observe::MdCartByte; 2] {
        use top_bus::observe::MdCartByte as Byte;
        let write = req.kind.is_write();
        let target = HostTarget::decode(req.addr);
        [0, 1].map(|i| {
            let addr = req.addr.wrapping_add(i);
            match target {
                HostTarget::Rom if !write && self.host_rom(req.addr).is_some() => Byte::Program {
                    offset: addr,
                    bank: None,
                },
                HostTarget::Dram(_)
                    if write
                        && req.size == Size::Byte
                        && addr & 1 == 0
                        && !self.config.host_upper_dram_write =>
                {
                    Byte::IgnoredWrite
                }
                HostTarget::Dram(index) | HostTarget::Cell(index)
                    if !write || matches!(target, HostTarget::Dram(_)) =>
                {
                    u32::try_from(index).map_or(Byte::Unknown, |word| {
                        Byte::Storage(svp::DRAM, word * 2 + (addr & 1))
                    })
                }
                _ if write => Byte::IgnoredWrite,
                _ => Byte::Unbacked,
            }
        })
    }

    /// Side-effect-free decode and data sample. The main bus supplies open
    /// lanes and delegates unanswered addresses to its normal decode.
    #[must_use]
    pub fn host_peek(&self, req: &CycleReq) -> HostResponse {
        self.host_sample(req, HostTarget::decode(req.addr))
    }

    /// Apply exactly once at the host beat's effect edge. Use `dma_source`
    /// for qualified external VDP DMA words.
    pub fn host_effect(&mut self, req: &CycleReq) -> HostResponse {
        let target = HostTarget::decode(req.addr);
        let sample = self.host_sample(req, target);
        if !sample.acknowledged {
            return sample;
        }
        if req.kind.is_write() {
            let [_, _, hi, lo] = req.data.to_be_bytes();
            let (upper, lower) = req.strobes();
            let value = if req.size == Size::Byte {
                u16::from_be_bytes([lo, lo])
            } else {
                u16::from_be_bytes([hi, lo])
            };
            let mask =
                u16::from_be_bytes([if upper { 255 } else { 0 }, if lower { 255 } else { 0 }]);
            match target {
                HostTarget::Dram(index) => {
                    let _ = self.dram.set_lane(
                        index,
                        value,
                        upper && (lower || self.config.host_upper_dram_write),
                        lower,
                    );
                }
                HostTarget::Xst => {
                    self.s.xst = (self.s.xst & !mask) | (value & mask);
                    self.s.status |= 2;
                }
                HostTarget::Halt => {
                    self.s.halt_word = (self.s.halt_word & !mask) | (value & mask);
                    self.s.halted = self.config.halt.active(self.s.halt_word);
                }
                _ => {}
            }
        } else if matches!(target, HostTarget::Status) {
            self.s.status &= !1;
        }
        sample
    }

    /// Complete one VDP source beat. Other host reads never advance the
    /// DMA latch. In the baseline it is shared by ROM and linear DRAM and
    /// survives the end of a transfer.
    pub fn dma_source(&mut self, req: &CycleReq) -> HostResponse {
        let target = HostTarget::decode(req.addr);
        let mut sample = self.host_sample(req, target);
        if req.size == Size::Word
            && req.kind == CycleKind::Read
            && sample.mask == 0xffff
            && (matches!(target, HostTarget::Rom | HostTarget::Dram(_))
                || (self.config.dma_cells && matches!(target, HostTarget::Cell(_))))
        {
            core::mem::swap(&mut sample.data, &mut self.s.dma_word);
        }
        sample
    }

    fn host_sample(&self, req: &CycleReq, target: HostTarget) -> HostResponse {
        if !matches!(
            req.kind,
            CycleKind::Read
                | CycleKind::Fetch
                | CycleKind::Write
                | CycleKind::RmwRead
                | CycleKind::RmwWrite
        ) || req.size == Size::Long
            || (req.size == Size::Word && req.addr & 1 != 0)
            || matches!(target, HostTarget::Open)
        {
            return HostResponse::OPEN;
        }
        let data = if req.kind.is_write() {
            None
        } else {
            match target {
                HostTarget::Rom => Some(word(&self.rom, (req.addr >> 1) as usize)),
                HostTarget::Dram(index) | HostTarget::Cell(index) => {
                    Some(word(self.dram.bytes(), index))
                }
                HostTarget::Xst => Some(self.s.xst),
                HostTarget::Status => Some(self.s.status),
                HostTarget::Unused => Some(0xffff),
                HostTarget::Halt | HostTarget::UndrivenControl | HostTarget::Open => None,
            }
        };
        let (data, mask) = match (data, req.size) {
            (Some(value), Size::Byte) => (
                u16::from(value.to_be_bytes()[(req.addr & 1) as usize]),
                0xff,
            ),
            (Some(value), _) => (value, 0xffff),
            (None, _) => (0, 0),
        };
        HostResponse {
            acknowledged: true,
            data,
            mask,
        }
    }

    /// Programmable-port memory-mode selection (crate header, EXT table):
    /// baseline split pins — ST5 (bit 5) enables PM0/PM1, ST6 (bit 6)
    /// PM2/PM3(XST), PM4 always, PM5 writes with UP0 — unless
    /// `Config::either_pm_pin` (A/P/M either-pin model). PM1 reads remain
    /// PM reads with both pins clear (`hw-measured` both-clear cases;
    /// non-PM write function open, U-0192).
    fn memory_port(&self, port: usize, write: bool) -> bool {
        let pins = self.s.st & 0x60;
        let enabled = |pin| {
            if self.config.either_pm_pin {
                pins != 0
            } else {
                pins & pin != 0
            }
        };
        match port {
            0 => enabled(0x20),
            1 => enabled(0x20) || (!write && pins == 0),
            2 | 3 => enabled(0x40),
            4 => true,
            5 => write && pins & 0x20 != 0,
            _ => false,
        }
    }

    pub(crate) fn ext_read(
        &mut self,
        port: usize,
        blind: bool,
        at: Time,
        grant: &mut impl crate::dsp::Bus,
    ) -> Result<u16, Request> {
        if self.memory_port(port, false) {
            return self.pm_access(port, blind, None, at, grant);
        }
        Ok(match port {
            0 => {
                let status = self.s.status;
                self.s.status &= !2;
                status
            }
            3 => self.s.xst,
            6 => self.pmc_read(),
            7 => {
                if blind {
                    if self.config.custom_step && self.s.pmc.phase == PmcPhase::Mode {
                        self.s.pmc.displacement =
                            i16::from_ne_bytes(self.s.pmc.address.to_ne_bytes());
                    }
                    self.s.pmc.phase = PmcPhase::Address;
                }
                low(self.s.a)
            }
            _ => 0xffff,
        })
    }

    pub(crate) fn ext_write(
        &mut self,
        port: usize,
        blind: bool,
        data: u16,
        at: Time,
        grant: &mut impl crate::dsp::Bus,
    ) -> Result<(), Request> {
        if self.memory_port(port, true) {
            return self
                .pm_access(port, blind, Some(data), at, grant)
                .map(|_| ());
        }
        match port {
            0 => self.s.status = data,
            3 => {
                self.s.xst = data;
                self.s.status |= 1;
            }
            6 => match self.s.pmc.phase {
                PmcPhase::Mode => {
                    self.s.pmc.mode = data;
                    self.s.pmc.phase = PmcPhase::Armed;
                }
                PmcPhase::Address | PmcPhase::Armed => {
                    self.s.pmc.address = data;
                    self.s.pmc.phase = PmcPhase::Mode;
                }
            },
            7 => self.s.a = (self.s.a & 0xffff_0000) | u32::from(data),
            _ => {}
        }
        Ok(())
    }

    /// PMC reads toggle the address/mode phase: an address-phase read
    /// returns the address latch then enters mode phase; the next read
    /// returns the mode-phase permutation of the same low address
    /// (`Config::pmc_readback`: rotate-left-4 per J matches T's
    /// "apparently a 4-bit rotation"; A/P/M duplicate-middle-nibble gives
    /// `$1234→$2343`; F swaps nibbles per byte `$2143`) and restores
    /// address phase. A blind AL read terminates the pair. After a
    /// completed pair A/M arm descriptor programming consumed on the next
    /// PM access even without a blind operand, P consumes it without
    /// programming then, F uses blind strobes — incomplete/repeated pairs
    /// and ordinary AL reads are open (U-0192). T's single-half
    /// reprogramming (write address, blind-read PMC, then assign the other
    /// half) is implemented by no model (`single-source` lead).
    fn pmc_read(&mut self) -> u16 {
        match self.s.pmc.phase {
            PmcPhase::Mode => {
                self.s.pmc.phase = PmcPhase::Armed;
                let address = self.s.pmc.address;
                match self.config.pmc_readback {
                    PmcReadback::RotateWord => address.rotate_left(4),
                    PmcReadback::DuplicateMiddleNibble => (address << 4) | ((address >> 4) & 0xf),
                    PmcReadback::SwapByteNibbles => {
                        ((address & 0x0f0f) << 4) | ((address & 0xf0f0) >> 4)
                    }
                }
            }
            PmcPhase::Address | PmcPhase::Armed => {
                self.s.pmc.phase = PmcPhase::Mode;
                self.s.pmc.address
            }
        }
    }

    /// Programmable-memory access (crate header, notes 4 and the external
    /// decode table). Programming: starts in address phase; write the low
    /// 16 bits of the word address to PMC, then the mode word; a blind PM
    /// read/write (`LD -,PMx` / `LD PMx,-`) arms that direction's
    /// descriptor with those values (a blind write does not store the
    /// constant externally); an ordinary PM access uses its descriptor
    /// cursor, advances it once, and publishes the updated descriptor
    /// back through PMC (`consensus` normal sequence; A/M ignore the
    /// blind requirement — `Config` keeps the documented blind baseline).
    /// Mode word: bit 15 direction (0 increment, 1 decrement); bit 14
    /// raster (positive +1 at even offsets/+31 at odd, negative −31/−1,
    /// from the current address, e.g. decrement `$0099→$0098→$0079`;
    /// applies to DRAM writes in A/P/M, F ignores direction in raster —
    /// HE's negative case contradicts F; raster reads unmodelled); bits
    /// 13:11 ordinary step 0–6 = 0,1,2,4,8,16,32 words, =7 fixed 128 words
    /// in P/A/M vs programmable displacement set via PMC + blind AL read
    /// in T/F (`Config::custom_step`, `single-source` beyond game usage);
    /// bit 10 nibble-overwrite merge for writes (zero source nibble
    /// preserves, nonzero replaces; e.g. `$A1BC` with `$2030` → `$213C`;
    /// no overwrite effect on reads, `hw-measured`); bits 9:5 individually
    /// setting them preserved the old descriptor in tested reprogramming
    /// (`hw-measured` failure); bits 4:0 word address bits 20:16 (bit 4
    /// distinguishes RAM-side from ROM-side). Raster takes precedence
    /// over ordinary step here; bank-crossing precedence is open.
    /// Resources: ROM `$000000–$0FFFFF`, DRAM `$180000–$18FFFF`, IRAM
    /// writes `$1C8000–$1C83FF` at cursor−`$1C8000` (reads only with
    /// `Config::pm_iram_reads`; A/P/M implement writes only), else `$FFFF`.
    fn pm_access(
        &mut self,
        port: usize,
        blind: bool,
        write: Option<u16>,
        at: Time,
        grant: &mut impl crate::dsp::Bus,
    ) -> Result<u16, Request> {
        let pmc = self.s.pmc;
        let desc = if write.is_some() {
            &mut self.s.writes[port]
        } else {
            &mut self.s.reads[port]
        };
        if pmc.phase == PmcPhase::Armed && blind {
            if pmc.mode & 0x03e0 == 0 {
                desc.cursor = (u32::from(pmc.mode & 0x1f) << 16) | u32::from(pmc.address);
                desc.mode = pmc.mode & !0x1f;
            }
            self.s.pmc.phase = PmcPhase::Address;
            return Ok(0xffff);
        }
        let address = desc.cursor;
        let resource = match address {
            0..=0x0f_ffff => Some(Resource::Rom),
            0x18_0000..=0x18_ffff => Some(Resource::Dram),
            _ => None,
        };
        let (kind, access) = if write.is_some() {
            (CycleKind::Write, Access::Write)
        } else {
            (CycleKind::Read, Access::Read)
        };
        if let Some(resource) = resource {
            admit(
                grant,
                Request {
                    resource,
                    kind,
                    word: address,
                    data: write.unwrap_or(0),
                    at,
                },
            )?;
        }
        let mut sample = |store, offset, data| {
            grant.word(Word {
                access,
                address,
                store: Some(store),
                offset,
                data,
            });
            data
        };
        let value = match (resource, write) {
            (Some(Resource::Rom), None) if (address as usize) * 2 + 1 < self.rom.len() => {
                sample(svp::PROGRAM, address * 2, word(&self.rom, address as usize))
            }
            (Some(Resource::Dram), None) => sample(
                svp::DRAM,
                (address & 0xffff) * 2,
                word(self.dram.bytes(), (address & 0xffff) as usize),
            ),
            (Some(Resource::Dram), Some(data)) => {
                let index = (address & 0xffff) as usize;
                let data = if desc.mode & 0x0400 == 0 {
                    data
                } else {
                    overwrite(data, word(self.dram.bytes(), index))
                };
                sample(svp::DRAM, (address & 0xffff) * 2, data);
                let _ = self.dram.set16w(index, data);
                0xffff
            }
            (None, Some(data)) if (0x1c_8000..=0x1c_83ff).contains(&address) => {
                sample(svp::IRAM, (address & 0x3ff) * 2, data);
                let _ = self.iram.set16w((address & 0x3ff) as usize, data);
                0xffff
            }
            (None, None)
                if self.config.pm_iram_reads && (0x1c_8000..=0x1c_83ff).contains(&address) =>
            {
                sample(
                    svp::IRAM,
                    (address & 0x3ff) * 2,
                    word(self.iram.bytes(), (address & 0x3ff) as usize),
                )
            }
            _ => 0xffff,
        };
        let delta = step(
            desc.mode,
            address,
            (write.is_some() || self.config.pm_raster_reads) && resource == Some(Resource::Dram),
            self.config.custom_step.then_some(pmc.displacement),
        );
        let next = address.wrapping_add_signed(delta);
        desc.cursor = if self.config.preserve_pm_bus_bit {
            (address & 0x10_0000) | (next & 0x0f_ffff)
        } else {
            next & 0x1f_ffff
        };
        self.s.pmc.phase = PmcPhase::Address;
        self.s.pmc.address = low(desc.cursor);
        self.s.pmc.mode = desc.mode | (desc.cursor >> 16) as u16;
        Ok(value)
    }
}

impl Halt {
    pub(crate) const fn active(self, word: u16) -> bool {
        match self {
            Self::ExactWord => word == 0x000a,
            Self::LowNibble => word & 15 == 0x000a,
            Self::Ignore => false,
        }
    }
}

pub(crate) fn admit(grant: &mut impl crate::dsp::Bus, req: Request) -> Result<(), Request> {
    if grant.grant(req) { Ok(()) } else { Err(req) }
}

pub(crate) const fn low(value: u32) -> u16 {
    let [lo, hi, _, _] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

fn step(mode: u16, address: u32, raster_allowed: bool, custom: Option<i16>) -> i32 {
    let decrement = mode & 0x8000 != 0;
    if raster_allowed && mode & 0x4000 != 0 {
        return match (decrement, address & 1 == 0) {
            (false, true) => 1,
            (false, false) => 31,
            (true, true) => -31,
            (true, false) => -1,
        };
    }
    let amount = match (mode >> 11) & 7 {
        0 => 0,
        7 => custom.map_or(128, i32::from),
        shift => 1 << (shift - 1),
    };
    if decrement { -amount } else { amount }
}

fn overwrite(source: u16, dest: u16) -> u16 {
    let mut mask = 0;
    for nibble in [0x000f, 0x00f0, 0x0f00, 0xf000] {
        if source & nibble != 0 {
            mask |= nibble;
        }
    }
    (dest & !mask) | source
}
