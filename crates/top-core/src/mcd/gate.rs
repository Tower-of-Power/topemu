// SPDX-License-Identifier: MPL-2.0
//! Mega CD gate array. Register offsets and lane rules follow gate-array.md §§2–8.
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, pod_struct};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Port {
    Main,
    Sub,
}

/// An access whose response needs a measurement. Paths are relative to the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    Cdd,
    Seek,
    Fader,
    Subcode,
    CdcDecode,
    CdcDma,
    PcmWave,
    PrgContention,
    ResetFanout,
    TimerPhase,
    VectorLane,
    WordRam,
    GraphicsLatches,
    StampSample,
    Refresh,
    BusEffect,
    InterruptLatency,
    ResetDuringGrant,
    SimultaneousWrite,
    MailboxRace,
    Reserved,
    BackupRam,
}

impl Unknown {
    #[must_use]
    pub const fn evidence(self) -> &'static str {
        match self {
            Self::BackupRam => "docs/unknowns/U-0223-mcd-backup-ram-high-lane-and-cart.md",
            Self::CdcDecode => "docs/unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md",
            Self::PcmWave => "docs/unknowns/U-0230-mcd-pcm-bus-retention-reset.md",
            Self::CdcDma => "docs/unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md",
            Self::Seek => "docs/unknowns/U-0020-mcd-seek-latency-per-mechanism.md",
            Self::Cdd => "docs/unknowns/U-0019-mcd-cdd-protocol-status-timing.md",
            Self::Subcode => "docs/unknowns/U-0213-mcd-subcode-publication-timing.md",
            Self::Fader => "docs/unknowns/U-0212-mcd-cdda-control-path-per-board.md",
            Self::PrgContention | Self::InterruptLatency => {
                "docs/unknowns/U-0023-mcd-subcpu-contention-interrupt-latency.md"
            }
            Self::ResetDuringGrant => "docs/unknowns/U-0123-all-reset-between-grant-and-effect.md",
            Self::SimultaneousWrite => "docs/unknowns/U-0124-all-same-instant-write-winner.md",
            Self::ResetFanout => "docs/unknowns/U-0220-mcd-reset-fanout-and-res0-ready.md",
            Self::TimerPhase => "docs/unknowns/U-0221-mcd-stopwatch-and-timer-byte-phase.md",
            Self::VectorLane => "docs/unknowns/U-0222-mcd-hint-vector-bytes-and-high-word.md",
            Self::Refresh => "docs/unknowns/U-0024-mcd-refresh-interval-japan-bios-race.md",
            Self::GraphicsLatches => "docs/unknowns/U-0233-mcd-graphics-register-latches.md",
            Self::StampSample => "docs/unknowns/U-0234-mcd-stamp-sampling-edges.md",
            Self::WordRam => "docs/unknowns/U-0021-mcd-gate-array-wordram-asic-timing.md",
            Self::BusEffect => "docs/unknowns/U-0120-all-bus-effect-edge.md",
            Self::Reserved => "docs/unknowns/U-0225-mcd-reserved-register-decode.md",
            Self::MailboxRace => "docs/unknowns/U-0224-mcd-comm-collision-window.md",
        }
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent gate-array pins.
pub(super) struct Gate {
    pub released: bool,
    pub drive_irq: u8,
    subcode: [u16; 64],
    subcode_start: u8,
    pub requested: bool,
    pub granted: bool,
    pub word: super::word::Mode,
    pub graphics: super::graphics::Graphics,
    bank: u8,
    wp: u8,
    vector: u16,
    flags: [u8; 2],
    commands: [u16; 8],
    status: [u16; 8],
    leds: u8,
    colours: u8,
    pattern: u16,
    enables: u8,
    pending: u8,
    reload: u8,
    expiry: Option<u64>,
    stopwatch_origin: u64,
    force_sequence: u8,
    pub ifl2: bool,
}

pod_struct!(Gate {
    1 => released: bool, 2 => requested: bool, 3 => granted: bool,
    4 => bank: u8 => 0..4, 5 => wp: u8, 6 => vector: u16,
    7 => flags: [u8;2], 8 => commands: [u16;8], 9 => status: [u16;8],
    10 => leds: u8 => 0..4, 11 => colours: u8, 12 => pattern: u16,
    13 => enables: u8, 14 => pending: u8, 15 => reload: u8,
    16 => expiry: Option<u64>, 17 => stopwatch_origin: u64, 18 => force_sequence: u8 => 0..4, 20 => word: super::word::Mode, 21 => graphics: super::graphics::Graphics, 22 => drive_irq: u8, 23 => subcode: [u16;64], 24 => subcode_start:u8, 25 => ifl2:bool,
});

impl Gate {
    pub const POWER: Self = Self {
        drive_irq: 0,
        subcode: [0; 64],
        subcode_start: 0,
        released: false,
        requested: true,
        granted: true,
        word: super::word::Mode::POWER,
        graphics: super::graphics::Graphics::POWER,
        bank: 0,
        wp: 0,
        vector: u16::MAX,
        flags: [0; 2],
        commands: [0; 8],
        status: [0; 8],
        leds: 0,
        colours: 0,
        pattern: 0,
        enables: 0,
        pending: 0,
        reload: 0,
        expiry: None,
        stopwatch_origin: 0,
        force_sequence: 0,
        ifl2: false,
    };

    pub fn control_edge(&self, req: &CycleReq, sub_granted: bool, iack: bool) -> Option<Unknown> {
        let (upper, lower) = req.strobes();
        let data = req.data.to_be_bytes();
        let irq = upper
            && (if req.size == Size::Word {
                data[2]
            } else {
                data[3]
            }) & 1
                != 0
            && self.enables & 4 != 0;
        if irq && iack {
            Some(Unknown::SimultaneousWrite)
        } else if lower && self.released && !self.requested && data[3] & 1 == 0 && sub_granted {
            Some(Unknown::ResetDuringGrant)
        } else if lower
            && self.released
            && !self.requested
            && (data[3] & 1 == 0 || data[3] & 2 != 0)
        {
            Some(Unknown::InterruptLatency)
        } else {
            None
        }
    }

    /// PAC bridge spec §5, using the gate state before the incoming cycle.
    #[allow(clippy::verbose_bit_mask)] // Test the two control pins together.
    pub fn pac_reset_selected(&self, req: &CycleReq) -> bool {
        self.requested
            && !self.released
            && self.wp == 0xff
            && self.bank == 0
            && req.strobes().1
            && req.data & 3 == 0
    }

    /// Hardware manual pp. 56–57. A word with the same low bits as a
    /// control byte is a different bus operation and breaks the sequence.
    pub fn main_write(&mut self, req: &CycleReq, edge: u64) {
        self.force_sequence = match (self.force_sequence, req.addr, req.size, req.data) {
            (_, 0xa1_2002, Size::Word, 0xff00) => 1,
            (1, 0xa1_2001, Size::Byte, 3) => 2,
            (2, 0xa1_2001, Size::Byte, 2) => 3,
            (3, 0xa1_2001, Size::Byte, 0) => {
                self.graphics = super::graphics::Graphics::POWER;
                self.enables = 0;
                self.pending = 0;
                self.ifl2 = false;
                self.reload = 0;
                self.expiry = None;
                self.stopwatch_origin = edge;
                0
            }
            _ => 0,
        };
    }

    /// RES0 fan-out, cd-boot.md §4.1 (single-source G). Main latches survive.
    fn peripheral_reset(&mut self, edge: u64) {
        self.graphics = super::graphics::Graphics::POWER;
        self.colours = 0;
        self.pattern = 0;
        self.enables = 0;
        self.pending = 0;
        self.drive_irq = 0;
        self.reload = 0;
        self.expiry = None;
        self.stopwatch_origin = edge;
        self.subcode = [0; 64];
        self.subcode_start = 0;
    }

    pub const fn deadline(&self) -> Option<u64> {
        self.expiry
    }

    pub fn valid(&self, next: u64) -> bool {
        self.bank < 4
            && self.leds < 4
            && self.force_sequence < 4
            && self.graphics.valid()
            && self.pending & !0x7e == 0
            && self.drive_irq & !0x70 == 0
            && self.subcode_start & 0x81 == 0
            && self.enables & !0x7e == 0
            && self.stopwatch_origin <= next
            && self
                .expiry
                .is_none_or(|e| self.reload != 0 && e % 4 == 0 && e >= next)
    }

    /// Atomic publication profile from U-0213. Leave the sync slot untouched.
    pub fn publish_subcode(&mut self, symbols: &[u8; 96]) {
        self.subcode_start = (self.subcode_start + 98) & 127;
        let start = usize::from(self.subcode_start / 2);
        for (i, pair) in symbols.chunks_exact(2).enumerate() {
            self.subcode[(start + 1 + i) % 64] = u16::from_be_bytes([pair[0], pair[1]]);
        }
        self.drive_irq |= 0x40;
    }
    pub fn read_subcode(&self, offset: u32, strict: bool) -> Result<u16, Unknown> {
        let word = (offset as usize & 127) / 2;
        if strict && (offset == 0x68 || word == usize::from(self.subcode_start / 2)) {
            return Err(Unknown::Subcode);
        }
        Ok(if offset == 0x68 {
            u16::from(self.subcode_start)
        } else {
            self.subcode[word]
        })
    }
    pub fn tick(&mut self, edge: u64) {
        self.pending |= self.enables & self.drive_irq;
        self.drive_irq = 0;
        if self.expiry == Some(edge) {
            self.pending |= self.enables & 8;
            self.expiry = edge.checked_add((u64::from(self.reload) + 1) * 1536);
        }
    }

    pub const fn level(&self) -> u8 {
        match self.pending & self.enables {
            64.. => 6,
            32.. => 5,
            16.. => 4,
            8.. => 3,
            4.. => 2,
            2.. => 1,
            _ => 0,
        }
    }

    pub const fn enables_cdc_irq(&self) -> bool {
        self.enables & 32 != 0
    }

    pub fn stamp_done(&mut self) {
        self.pending |= self.enables & 2;
    }

    pub fn latch_cdc_irq(&mut self) {
        self.pending |= self.enables & 32;
    }

    pub fn iack(&mut self, level: u8) -> u32 {
        self.pending &= !(1 << level);
        if level == 2 {
            self.ifl2 = false;
        }
        24 + u32::from(level)
    }

    pub(super) const fn h_vector(&self) -> u16 {
        self.vector
    }

    pub(super) fn debug_main_prg(&self, address: u32, ram: &MemBlock) -> Option<u8> {
        self.granted
            .then(|| ram.bytes()[self.main_prg_offset(address)])
    }

    fn main_prg_offset(&self, address: u32) -> usize {
        usize::from(self.bank) * 0x20000 + (address as usize & 0x1ffff)
    }

    pub fn prg(&self, port: Port, req: &CycleReq, ram: &mut MemBlock) -> Result<u16, Unknown> {
        let address = match port {
            Port::Main if !self.granted => return Err(Unknown::PrgContention),
            Port::Main => self.main_prg_offset(req.addr),
            Port::Sub => req.addr as usize & 0x7ffff,
        };
        let offset = address & !1;
        let old = u16::from_be_bytes([ram.bytes()[offset], ram.bytes()[offset + 1]]);
        if req.kind.is_write() && (port == Port::Main || address >= usize::from(self.wp) * 512) {
            assert!(ram.set16(offset, merge(old, req)));
        }
        Ok(old)
    }

    pub(super) fn note_control(&self, diagnostics: &mut crate::diagnostics::Ring) {
        diagnostics.changed(
            crate::diagnostics::Signal::SubCpu,
            crate::DiagnosticEvent::SubCpu {
                reset: !self.released,
                busreq: self.requested,
                granted: self.granted,
            },
        );
    }

    pub(super) fn note_word_ram(&self, diagnostics: &mut crate::diagnostics::Ring) {
        diagnostics.changed(
            crate::diagnostics::Signal::WordRam,
            crate::DiagnosticEvent::WordRam {
                mode: self.word.status(Port::Sub),
            },
        );
    }

    #[allow(clippy::inline_always)] // Keep the ordinary Sub register path free of a PAC call.
    #[inline(always)]
    pub fn register_sub<const PAC: bool>(
        &mut self,
        offset: u32,
        req: &CycleReq,
        edge: u64,
        pac: &mut Option<crate::mld::Bridge>,
    ) -> Result<u16, Unknown> {
        if PAC
            && offset == 2
            && req.kind.is_write()
            && self.word.sub_bank_select() != (req.data & 1 != 0)
        {
            pac.as_mut().unwrap().word_switch = false;
        }
        self.register(Port::Sub, offset, req, edge)
    }

    /// The caller selects the port and word offset. Read data remains in physical lanes.
    #[allow(clippy::too_many_lines)] // One row per gate-array register, in manual order.
    pub fn register(
        &mut self,
        port: Port,
        offset: u32,
        req: &CycleReq,
        cd_edge: u64,
    ) -> Result<u16, Unknown> {
        let bytes = req.data.to_be_bytes();
        let low = bytes[3];
        let high = if req.size == Size::Byte {
            low
        } else {
            bytes[2]
        };
        let (upper, lower) = req.strobes();
        let write = req.kind.is_write();
        match (port, offset) {
            (Port::Main, 0) => {
                if write && upper && high & 1 != 0 {
                    self.pending |= self.enables & 4;
                    self.ifl2 |= self.enables & 4 != 0;
                }
                if write && lower {
                    self.released = low & 1 != 0;
                    self.requested = low & 2 != 0;
                }
                Ok(u16::from(self.enables & 4) << 13
                    | u16::from(self.ifl2) << 8
                    | u16::from(self.granted) << 1
                    | u16::from(self.released))
            }
            (Port::Sub, 0) => {
                if write && lower && low & 1 == 0 {
                    self.peripheral_reset(cd_edge);
                }
                if write && upper {
                    self.leds = high & 3;
                }
                Ok(u16::from(self.leds) << 8 | 1)
            }
            (_, 2) => {
                if write {
                    if port == Port::Main {
                        if upper {
                            self.wp = high;
                        }
                        if lower {
                            self.bank = low >> 6;
                            self.word.command(port, low);
                        }
                    } else {
                        self.word.command(port, low);
                    }
                }
                let bank = if port == Port::Main {
                    self.bank << 6
                } else {
                    0
                };
                Ok(u16::from_be_bytes([self.wp, bank | self.word.status(port)]))
            }
            (Port::Main, 6) => {
                if write {
                    if req.size != Size::Word {
                        return Err(Unknown::VectorLane);
                    }
                    self.vector = merge(self.vector, req);
                }
                Ok(self.vector)
            }
            (_, 0x0c) => {
                if port == Port::Sub && write {
                    // cd-boot.md §14.2 (consensus): clear the count while
                    // retaining the divider boundary established by reset.
                    self.stopwatch_origin += (cd_edge - self.stopwatch_origin) / 1536 * 1536;
                }
                Ok(u16::try_from(((cd_edge - self.stopwatch_origin) / 1536) & 0xfff).unwrap())
            }
            (_, 0x0e) => {
                if write {
                    match port {
                        Port::Main => self.flags[0] = low,
                        Port::Sub => self.flags[1] = low,
                    }
                }
                Ok(u16::from_be_bytes(self.flags))
            }
            (_, 0x10..=0x2e) => {
                let idx = ((offset >> 1) & 7) as usize;
                let command = offset < 0x20;
                let word = if command {
                    &mut self.commands[idx]
                } else {
                    &mut self.status[idx]
                };
                if write && command == (port == Port::Main) {
                    *word = merge(*word, req);
                }
                Ok(*word)
            }
            (Port::Sub, 0x30) => {
                if write {
                    // cd-boot.md §14.1: both byte lanes program the latch.
                    self.reload = low;
                    self.expiry = if low == 0 {
                        None
                    } else {
                        cd_edge.checked_add((u64::from(low) + 1) * 1536)
                    };
                }
                Ok(self.reload.into())
            }
            (Port::Sub, 0x32) => {
                if write && lower {
                    self.enables = low & 0x7e;
                    self.pending &= self.enables | !2;
                }
                Ok(self.enables.into())
            }
            (Port::Sub, 0x4c) => {
                if write {
                    self.colours = low;
                }
                Ok(self.colours.into())
            }
            (Port::Sub, 0x4e) => {
                if write {
                    self.pattern = merge(self.pattern, req);
                }
                Ok(self.pattern)
            }
            (Port::Sub, 0x50..=0x56) => {
                let bits = self.pattern >> (12 - 2 * (offset - 0x50));
                Ok((0..4).rev().fold(0, |word, bit| {
                    let shift = (bits >> bit & 1) * 4;
                    word << 4 | u16::from(self.colours >> shift & 15)
                }))
            }
            _ => Err(Unknown::Reserved),
        }
    }
}

pub(super) fn merge(old: u16, req: &CycleReq) -> u16 {
    let bytes = req.data.to_be_bytes();
    match req.strobes() {
        (true, true) => u16::from_be_bytes([bytes[2], bytes[3]]),
        (true, false) => (old & 0xff) | u16::from(bytes[3]) << 8,
        (false, true) => (old & 0xff00) | u16::from(bytes[3]),
        (false, false) => old,
    }
}
