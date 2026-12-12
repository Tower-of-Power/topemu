// SPDX-License-Identifier: MPL-2.0
//! I²C transaction state, PCB families and time-based page commits.

use top_state::{MemBlock, pod_enum, pod_struct};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    X24c01 = 0,
    X24c02 = 1,
    At24c01 = 2,
    At24c02 = 3,
    At24c04 = 4,
    At24c08 = 5,
    At24c16 = 6,
    C24c65 = 7,
}

impl Part {
    #[must_use]
    pub const fn capacity(self) -> u16 {
        match self {
            Self::X24c01 | Self::At24c01 => 128,
            Self::X24c02 | Self::At24c02 => 256,
            Self::At24c04 => 512,
            Self::At24c08 => 1024,
            Self::At24c16 => 2048,
            Self::C24c65 => 8192,
        }
    }

    const fn grouping(self) -> u8 {
        match self {
            Self::X24c01 | Self::X24c02 => 4,
            Self::At24c01 | Self::At24c02 => 8,
            Self::At24c04 | Self::At24c08 | Self::At24c16 => 16,
            Self::C24c65 => 64,
        }
    }

    const fn block_mask(self) -> u8 {
        match self {
            Self::At24c04 => 1,
            Self::At24c08 => 3,
            Self::At24c16 => 7,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Wiring {
    Sega = 0,
    Ea = 1,
    Acclaim16 = 2,
    Acclaim32 = 3,
    Codemasters = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eeprom {
    pub part: Part,
    pub wiring: Wiring,
    /// Three device address pins, with part-specific address bits ignored.
    pub straps: u8,
    /// Programming duration per page in MD ticks. For 24C65, each dirty
    /// eight-byte page contributes one duration.
    pub page_ticks: u32,
}

impl Eeprom {
    #[must_use]
    pub const fn new(part: Part, wiring: Wiring, straps: u8, ticks_per_ms: u32) -> Self {
        let ms = if matches!(part, Part::C24c65) { 2 } else { 5 };
        Self {
            part,
            wiring,
            straps,
            page_ticks: ticks_per_ms.saturating_mul(ms),
        }
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum Phase {
    Idle,
    Control,
    High,
    Low,
    Receive,
    AckWait,
    Ack,
    Send,
    HostAck,
    HostAckDone,
}
pod_enum!(Phase: u8 { Idle = 0, Control = 1, High = 2, Low = 3, Receive = 4,
    AckWait = 5, Ack = 6, Send = 7, HostAck = 8, HostAckDone = 9 });

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent pin drives and latches.
pub(crate) struct Serial {
    pub scl: bool,
    pub sda: bool,
    pull_low: bool,
    pub mux_rom: bool,
    phase: Phase,
    after_ack: Phase,
    ack: bool,
    bits: u8,
    shift: u8,
    ptr: u16,
    high: u16,
    base: u16,
    slot: u8,
    staged: [u8; 64],
    dirty: u64,
    pub deadline: Option<u64>,
}
pod_struct!(Serial { 1 => scl: bool, 2 => sda: bool, 3 => pull_low: bool, 4 => mux_rom: bool,
    5 => phase: Phase, 6 => after_ack: Phase, 7 => ack: bool, 8 => bits: u8 => 0..9,
    9 => shift: u8, 10 => ptr: u16, 11 => high: u16, 12 => base: u16,
    13 => slot: u8 => 0..64, 14 => staged: [u8; 64], 15 => dirty: u64, 16 => deadline: Option<u64> });

impl Serial {
    pub(crate) const fn cold() -> Self {
        Self {
            scl: true,
            sda: true,
            pull_low: false,
            mux_rom: true,
            phase: Phase::Idle,
            after_ack: Phase::Idle,
            ack: false,
            bits: 0,
            shift: 0,
            ptr: 0,
            high: 0,
            base: 0,
            slot: 0,
            staged: [0; 64],
            dirty: 0,
            deadline: None,
        }
    }

    pub(crate) fn valid(&self, part: Part) -> bool {
        self.bits <= 8
            && self.ptr < part.capacity()
            && self.base < part.capacity()
            && self.high <= 0x1f00
            && self.slot < part.grouping()
            && (part.grouping() == 64 || self.dirty >> part.grouping() == 0)
            && (!matches!(
                self.phase,
                Phase::Send | Phase::Control | Phase::High | Phase::Low | Phase::Receive
            ) || self.bits < 8)
            && matches!(
                self.after_ack,
                Phase::Idle | Phase::High | Phase::Low | Phase::Receive | Phase::Send
            )
            && (self.deadline.is_none() || self.dirty != 0)
    }

    pub(crate) const fn line(&self) -> bool {
        self.sda && !self.pull_low
    }

    pub(crate) fn advance(&mut self, cfg: Eeprom, to: u64, mem: &mut MemBlock) {
        while let Some(edge) = self.deadline.filter(|&edge| edge <= to) {
            let dirty = if cfg.part == Part::C24c65 {
                // Flush populated cache pages in increasing order from the
                // addressed page. The destination wraps at the array end.
                let page = self.dirty.trailing_zeros() / 8;
                self.dirty & (0xff << (page * 8))
            } else {
                self.dirty
            };
            for (i, value) in self.staged.iter_mut().enumerate() {
                if dirty & (1 << i) != 0 {
                    let idx = (usize::from(self.base) + i) % usize::from(cfg.part.capacity());
                    let _ = mem.set(idx, *value);
                    *value = 0;
                }
            }
            self.dirty &= !dirty;
            self.deadline =
                (self.dirty != 0).then(|| edge.saturating_add(u64::from(cfg.page_ticks)));
        }
    }

    pub(crate) fn lines(&mut self, cfg: Eeprom, scl: bool, sda: bool, now: u64, mem: &MemBlock) {
        let before = self.line();
        let old_scl = self.scl;
        self.scl = scl;
        self.sda = sda;
        match (old_scl, scl) {
            (true, true) if before && !self.line() => {
                self.phase = Phase::Control;
                self.bits = 0;
                self.shift = 0;
                self.pull_low = false;
                if self.deadline.is_none() {
                    self.dirty = 0;
                    self.staged = [0; 64];
                }
            }
            (true, true) if !before && self.line() => self.stop(cfg, now),
            (false, true) => self.rise(cfg),
            (true, false) => self.fall(mem),
            _ => {}
        }
    }

    fn stop(&mut self, cfg: Eeprom, now: u64) {
        self.phase = Phase::Idle;
        self.pull_low = false;
        if self.dirty != 0 && self.deadline.is_none() {
            self.deadline = Some(now.saturating_add(u64::from(cfg.page_ticks)));
        }
    }

    fn rise(&mut self, cfg: Eeprom) {
        match self.phase {
            Phase::Control | Phase::High | Phase::Low | Phase::Receive => {
                self.shift = (self.shift << 1) | u8::from(self.sda);
                self.bits += 1;
                if self.bits == 8 {
                    self.after_ack = self.receive(cfg, self.shift);
                    self.ack = !matches!(self.after_ack, Phase::Idle);
                    self.phase = Phase::AckWait;
                }
            }
            Phase::HostAck => {
                self.ack = !self.sda;
                self.phase = Phase::HostAckDone;
            }
            _ => {}
        }
    }

    fn fall(&mut self, mem: &MemBlock) {
        match self.phase {
            Phase::AckWait => {
                self.pull_low = self.ack;
                self.phase = Phase::Ack;
            }
            Phase::Ack => {
                self.pull_low = false;
                self.bits = 0;
                self.shift = 0;
                self.phase = self.after_ack;
                if matches!(self.phase, Phase::Send) {
                    self.drive_bit(mem);
                }
            }
            Phase::Send => {
                self.bits += 1;
                if self.bits == 8 {
                    self.pull_low = false;
                    self.ptr = (self.ptr + 1) % u16::try_from(mem.len()).unwrap_or(1).max(1);
                    self.phase = Phase::HostAck;
                } else {
                    self.drive_bit(mem);
                }
            }
            Phase::HostAckDone => {
                self.bits = 0;
                self.phase = if self.ack { Phase::Send } else { Phase::Idle };
                if self.ack {
                    self.drive_bit(mem);
                }
            }
            _ => {}
        }
    }

    fn drive_bit(&mut self, mem: &MemBlock) {
        let byte = mem.get(usize::from(self.ptr)).unwrap_or(0xff);
        self.pull_low = byte & (0x80 >> self.bits) == 0;
    }

    fn receive(&mut self, cfg: Eeprom, byte: u8) -> Phase {
        let part = cfg.part;
        match self.phase {
            Phase::Control => {
                if self.deadline.is_some() {
                    return Phase::Idle;
                }
                let read = byte & 1 != 0;
                if part == Part::X24c01 {
                    self.set_ptr(part, u16::from(byte >> 1));
                    return if read { Phase::Send } else { Phase::Receive };
                }
                let select = byte >> 1 & 7;
                let mask = part.block_mask();
                if byte >> 4 != 0xa || (select ^ cfg.straps) & !mask != 0 {
                    return Phase::Idle;
                }
                self.high = u16::from(select & mask) << 8;
                if read {
                    if mask != 0 {
                        self.ptr = self.high | (self.ptr & 0xff);
                    }
                    Phase::Send
                } else if part == Part::C24c65 {
                    Phase::High
                } else {
                    Phase::Low
                }
            }
            Phase::High => {
                self.high = u16::from(byte & 31) << 8;
                Phase::Low
            }
            Phase::Low => {
                self.set_ptr(part, self.high | u16::from(byte));
                Phase::Receive
            }
            Phase::Receive => {
                self.staged[usize::from(self.slot)] = byte;
                self.dirty |= 1 << self.slot;
                self.slot = (self.slot + 1) % part.grouping();
                self.ptr = (self.base + u16::from(self.slot)) % part.capacity();
                Phase::Receive
            }
            _ => Phase::Idle,
        }
    }

    fn set_ptr(&mut self, part: Part, address: u16) {
        self.ptr = address % part.capacity();
        let page = u16::from(if part == Part::C24c65 {
            8
        } else {
            part.grouping()
        });
        self.base = self.ptr & !(page - 1);
        self.slot = u8::try_from(self.ptr % page).unwrap_or(0);
    }
}
