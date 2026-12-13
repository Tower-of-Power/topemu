// SPDX-License-Identifier: MPL-2.0
//! Cartridge boot and communication apertures (system.md, R4 pp. 15–33).
use top_bus::{CycleReq, HackId, Size};
use top_state::pod_struct;

/// Mounted child and its boot strap, independent of the adapter registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CartridgeSlot {
    Empty,
    Inserted,
    PagedRam,
    Pro,
}

impl CartridgeSlot {
    pub(crate) const fn ram_board(self) -> bool {
        matches!(self, Self::PagedRam | Self::Pro)
    }
}

pub(crate) fn cartridge_aperture(addr: u32, bank: u8) -> Option<u32> {
    match addr {
        0x88_0000..=0x8f_ffff => Some(addr - 0x88_0000),
        0x90_0000..=0x9f_ffff => Some((u32::from(bank) << 20) | (addr & 0xf_ffff)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Select {
    Host,
    Cartridge(u32),
    Float,
    Adapter,
}

/// The SH BSC drives the 32X system-register bus one 16-bit word at a time.
/// The CPU/DMAC retains its longword receipt until both strobes have finished.
pub(super) fn system_long(req: &CycleReq) -> bool {
    req.size == Size::Long && (0x4000..=0x40ff).contains(&(req.addr & !0x2000_0000))
}

pub(super) fn word_beat(req: CycleReq, low: bool) -> CycleReq {
    CycleReq {
        addr: req.addr + 2 * u32::from(low),
        data: if low {
            req.data & 0xffff
        } else {
            req.data >> 16
        },
        size: Size::Word,
        ..req
    }
}

pub(super) const SYSTEM_WORD_TICKS: u64 = 3 * top_time::SH2_TICKS as u64;

pub(super) fn first_beat(record: &top_bus::Transaction, from: u64) -> u64 {
    record
        .pending_effect()
        .filter(|_| system_long(record.req()))
        .map(|end| end.saturating_sub(SYSTEM_WORD_TICKS))
        .filter(|&edge| edge >= from)
        .unwrap_or(u64::MAX)
}

/// Physical register strobe on the shared SH bus at this edge.
pub(super) fn sh_effect(record: &top_bus::Transaction, at: u64) -> Option<CycleReq> {
    let end = record.pending_effect()?;
    let req = *record.req();
    if system_long(&req) {
        if at == end || at == end.saturating_sub(SYSTEM_WORD_TICKS) {
            return Some(word_beat(req, at == end));
        }
        return None;
    }
    (at == end).then_some(req)
}

/// U-0201. Scope both hypotheses to MD cycles that actually use the
/// affected lanes. An even byte read of FM does not sample REN.
#[derive(Clone, Copy)]
pub(crate) struct BootPolicy {
    pub comm: bool,
    pub ren: bool,
    pub strict: bool,
}

pub(crate) fn ren_read(req: &CycleReq) -> bool {
    !req.kind.is_write()
        && matches!(
            (req.addr, req.size),
            (0xa1_5100, Size::Word) | (0xa1_5101, Size::Byte)
        )
}

impl BootPolicy {
    pub const DEFAULT: Self = Self {
        comm: true,
        ren: true,
        strict: false,
    };

    pub fn from_options(options: crate::MdOptions) -> Self {
        let Some(bits) = options.video_hacks else {
            return Self {
                strict: options.strict_video,
                ..Self::DEFAULT
            };
        };
        Self {
            comm: bits.used(HackId::X32PreEnableComm),
            ren: bits.used(HackId::X32ResetEnable),
            strict: options.strict_video,
        }
    }

    pub fn enabled(self, bits: crate::VideoHacks) -> crate::VideoHacks {
        bits.with(HackId::X32PreEnableComm, self.comm && !self.strict)
            .with(HackId::X32ResetEnable, self.ren && !self.strict)
    }

    pub fn access(self, aden: bool, req: &CycleReq) -> Option<HackId> {
        if req.master != crate::MasterSlot::M68000 as u8 {
            return None;
        }
        if !aden
            && (self.comm || self.strict)
            && req.kind.is_write()
            && Comm::md_offset(req).is_some()
        {
            return Some(HackId::X32PreEnableComm);
        }
        ((self.ren || self.strict) && ren_read(req)).then_some(HackId::X32ResetEnable)
    }

    pub fn crosses(self, aden: bool, req: &CycleReq) -> bool {
        self.access(aden, req).is_some()
            || aden && (Comm::md_offset(req).is_some() || super::md_stream_port(req))
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent adapter register bits.
pub(crate) struct Map {
    pub boot_fired: u32,
    pub sh_read_high: Option<u16>,
    pub aden: bool,
    pub released: bool,
    pub rv: bool,
    pub cm: bool,
    pub irq: Encoder,
    pub vres_at: Option<u64>,
    pub button: bool,
    pub(crate) bank: u8,
    h_vector: [u8; 4],
}
pod_struct!(Map { 1 => aden: bool, 2 => released: bool, 3 => rv: bool, 4 => bank: u8, 5 => h_vector: [u8; 4], 6 => cm: bool, 7 => irq: Encoder, 8 => vres_at: Option<u64>, 9 => button: bool, 10 => boot_fired: u32, 11 => sh_read_high: Option<u16> });

impl Map {
    pub const POWER: Self = Self {
        boot_fired: 0,
        sh_read_high: None,
        aden: false,
        released: false,
        rv: false,
        cm: false,
        irq: Encoder::POWER,
        vres_at: None,
        button: false,
        bank: 0,
        h_vector: [0; 4],
    };
    pub fn enabled(overlay: &[u8]) -> Self {
        Self {
            aden: true,
            released: true,
            h_vector: overlay[0x70..0x74].try_into().unwrap(),
            ..Self::POWER
        }
    }

    pub fn select(self, addr: u32) -> Select {
        match addr {
            0xa1_30ec..=0xa1_30ef | 0xa1_5100..=0xa1_5101 => Select::Adapter,
            _ if !self.aden => Select::Host,
            0..=0xff | 0xa1_5102..=0xa1_5113 | 0xa1_511a..=0xa1_511b | 0xa1_5120..=0xa1_5139 => {
                Select::Adapter
            }
            _ if super::video::selects(addr, false) => Select::Adapter,
            0x100..=0x3f_ffff if self.rv => Select::Cartridge(addr),
            0x88_0000..=0x9f_ffff if !self.rv => {
                Select::Cartridge(cartridge_aperture(addr, self.bank).unwrap())
            }
            0x100..=0x3f_ffff | 0x88_0000..=0x9f_ffff => Select::Float,
            _ => Select::Host,
        }
    }

    pub fn native_wide_ssf_sram_window(self, addr: u32) -> bool {
        self.aden && !self.rv && (0x20_0000..=0x20_3fff).contains(&addr)
    }

    pub fn valid(self) -> bool {
        self.bank < 4 && self.irq.valid()
    }

    pub fn read(self, overlay: &[u8], comm: &Comm, address: u32) -> u8 {
        match address {
            0x70..=0x73 => self.h_vector[(address & 3) as usize],
            0..=0xff => overlay.get(address as usize).copied().unwrap_or(0),
            0xa1_30ec..=0xa1_30ef => b"MARS"[(address & 3) as usize],
            0xa1_5100 => u8::from(self.irq.fm) << 7,
            0xa1_5101 => u8::from(self.aden) | (u8::from(self.released) << 1),
            0xa1_5103 => self.irq.command(),
            0xa1_5105 => self.bank,
            0xa1_5107 => u8::from(self.rv),
            0xa1_511b => u8::from(self.cm),
            0xa1_5120..=0xa1_512f => comm.bytes[(address & 15) as usize],
            _ => 0,
        }
    }

    pub fn write(&mut self, comm: &mut Comm, address: u32, byte: u8) {
        match address {
            0x70..=0x73 => self.h_vector[(address & 3) as usize] = byte,
            0xa1_5100 => self.irq.fm = byte & 0x80 != 0,
            0xa1_5101 => {
                self.aden = byte & 1 != 0;
                self.released = byte & 2 != 0;
            }
            0xa1_5103 => self.irq.set_command(byte),
            0xa1_5105 => self.bank = byte & 3,
            0xa1_5107 => self.rv = byte & 1 != 0,
            0xa1_511b => self.cm = byte & 1 != 0,
            0xa1_5120..=0xa1_512f => comm.bytes[(address & 15) as usize] = byte,
            _ => {}
        }
    }
}

/// R4 pp. 28–31. Bit positions follow the mask register with the
/// unmaskable button latch above V. Only CMD is gated again after latching.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Encoder {
    mask: [u8; 2],
    pending: [u8; 2],
    pub hen: bool,
    h_interval: u8,
    h_remaining: u8,
    h_reload: bool,
    pub fm: bool,
}
pod_struct!(Encoder { 1 => mask: [u8;2], 2 => pending: [u8;2], 3 => hen: bool, 4 => fm: bool, 5 => h_interval: u8, 6 => h_remaining: u8, 7 => h_reload: bool });

impl Encoder {
    const POWER: Self = Self {
        mask: [0; 2],
        pending: [0; 2],
        hen: false,
        h_interval: 0,
        h_remaining: 0,
        h_reload: false,
        fm: false,
    };
    const CMD: u8 = 2;
    pub const VRES: u8 = 16;

    pub(super) fn same_h_timing(self, other: Self) -> bool {
        (self.hen, self.h_interval, self.h_remaining, self.h_reload)
            == (
                other.hen,
                other.h_interval,
                other.h_remaining,
                other.h_reload,
            )
    }
    pub(super) fn copy_h_timing(&mut self, other: Self) {
        self.hen = other.hen;
        self.h_interval = other.h_interval;
        self.h_remaining = other.h_remaining;
        self.h_reload = other.h_reload;
    }
    pub(super) fn valid(self) -> bool {
        self.mask.iter().all(|&m| m < 16) && self.pending.iter().all(|&p| p < 32)
    }

    pub fn command(self) -> u8 {
        (self.pending[0] & Self::CMD) >> 1 | (self.pending[1] & Self::CMD)
    }
    pub(super) fn set_command(&mut self, value: u8) {
        for (cpu, pending) in self.pending.iter_mut().enumerate() {
            *pending = (*pending & !Self::CMD) | (((value >> cpu) & 1) << 1);
        }
    }

    /// The caller reports U-0202 for an event arriving while masked.
    pub fn raise(&mut self, source: u8) -> [bool; 2] {
        let mut masked = [false; 2];
        for ((pending, mask), missed) in self.pending.iter_mut().zip(self.mask).zip(&mut masked) {
            if source == Self::VRES || mask & source != 0 {
                *pending |= source;
            } else {
                *missed = true;
            }
        }
        masked
    }
    pub(super) fn reset_sh_irqs(&mut self) {
        self.mask = [0; 2];
        self.pending = [0; 2];
    }

    pub(super) fn acknowledge_reset(&mut self, chip: usize) {
        self.pending[chip] &= !Self::VRES;
    }

    pub fn levels(self) -> [u8; 2] {
        core::array::from_fn(|cpu| self.level(cpu))
    }
    pub(super) fn level(&self, cpu: usize) -> u8 {
        let eligible = self.pending[cpu] & (!Self::CMD | self.mask[cpu]);
        match eligible {
            0 => 0,
            1 => 6,
            2..4 => 8,
            4..8 => 10,
            8..16 => 12,
            _ => 14,
        }
    }

    pub fn hblank_start(&mut self) -> bool {
        if self.h_remaining == 0 {
            self.h_remaining = self.h_interval;
            true
        } else {
            self.h_remaining -= 1;
            false
        }
    }

    pub fn pending_h_reload(&self) -> bool {
        self.h_reload
    }

    pub fn hblank_end(&mut self) {
        if self.h_reload {
            self.h_remaining = self.h_interval;
            self.h_reload = false;
        }
    }

    pub fn register(req: &CycleReq) -> bool {
        let addr = req.addr & !0x2000_0000;
        matches!(
            (addr, req.size),
            (0x4000 | 0x4004, Size::Word | Size::Byte) | (0x4001 | 0x4005, Size::Byte)
        ) || (req.kind.is_write()
            && req.size == Size::Word
            && matches!(addr, 0x4014 | 0x4016 | 0x4018 | 0x401a | 0x401c))
    }

    pub fn access(&mut self, req: &CycleReq, aden: bool) -> (u32, bool) {
        self.access_with_slot(req, aden, CartridgeSlot::Inserted)
    }

    /// Returns bus data and whether the effect encounters a U-0202 timing ambiguity.
    pub fn access_with_slot(
        &mut self,
        req: &CycleReq,
        aden: bool,
        slot: CartridgeSlot,
    ) -> (u32, bool) {
        let cpu = (usize::from(req.master) - super::M_MASTERS) % 2;
        let addr = req.addr & !0x2000_0000;
        if addr & !1 == 0x4004 {
            let low_lane = req.size == Size::Word || addr & 1 != 0;
            if req.kind.is_write() {
                if low_lane {
                    self.h_interval = req.data.to_le_bytes()[0];
                    self.h_reload = true;
                }
                return (req.data, low_lane && self.h_remaining != 0);
            }
            return (
                if low_lane {
                    u32::from(self.h_interval)
                } else {
                    0
                },
                false,
            );
        }
        if addr >= 0x4014 {
            let source = Self::VRES >> ((addr - 0x4014) / 2);
            let unknown =
                source == 8 && self.pending[cpu] & source != 0 && self.mask[cpu] & source == 0;
            self.pending[cpu] &= !source;
            return (req.data, unknown);
        }
        if req.kind.is_write() {
            if addr == 0x4000 {
                let mask = if req.size == Size::Word { 0x8000 } else { 0x80 };
                self.fm = req.data & mask != 0;
            }
            if req.size == Size::Word || addr == 0x4001 {
                self.mask[cpu] = (req.data & 15) as u8;
                self.hen = req.data & 0x80 != 0;
            }
            return (req.data, false);
        }
        let word = (u32::from(self.fm) << 15)
            | (u32::from(aden) << 9)
            | (u32::from(slot != CartridgeSlot::Inserted) << 8)
            | (u32::from(self.hen) << 7)
            | u32::from(self.mask[cpu]);
        (
            match (req.size, addr) {
                (Size::Word, _) => word,
                (_, 0x4000) => word >> 8,
                _ => word & 255,
            },
            false,
        )
    }
}

#[cfg(test)]
#[test]
fn cart_sense_uses_the_word_and_high_byte_and_ignores_writes() {
    let control = CycleReq {
        master: crate::MasterSlot::MasterSh2 as u8,
        addr: 0x2000_4000,
        size: Size::Word,
        ..CycleReq::default()
    };
    for aden in [false, true] {
        for slot in [CartridgeSlot::Inserted, CartridgeSlot::Empty] {
            let mut irq = Encoder::POWER;
            let cart = u32::from(slot != CartridgeSlot::Inserted) << 8;
            for cart_write in [0, 0x100] {
                irq.access_with_slot(
                    &CycleReq {
                        kind: top_bus::CycleKind::Write,
                        data: 0x808b | cart_write,
                        ..control
                    },
                    aden,
                    slot,
                );
                let expected = 0x808b | (u32::from(aden) << 9) | cart;
                for (offset, size, data) in [
                    (0, Size::Word, expected),
                    (0, Size::Byte, expected >> 8),
                    (1, Size::Byte, expected & 0xff),
                ] {
                    let req = CycleReq {
                        addr: control.addr + offset,
                        size,
                        ..control
                    };
                    assert_eq!(irq.access_with_slot(&req, aden, slot), (data, false));
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Comm {
    pub bytes: [u8; 16],
}
pod_struct!(Comm { 1 => bytes: [u8;16] });

impl Comm {
    pub const EMPTY: Self = Self { bytes: [0; 16] };
    /// Both ports sample before changes. SH data is already applied, so keep its
    /// overlapping lanes when the SH writer comes last in rank order (U-0124).
    pub fn merge_md(
        &mut self,
        md: &Self,
        lanes: core::ops::Range<usize>,
        sh: Option<(usize, usize)>,
        reverse: bool,
    ) {
        for i in lanes {
            if reverse || !sh.is_some_and(|(lo, hi)| (lo..hi).contains(&i)) {
                self.bytes[i] = md.bytes[i];
            }
        }
    }

    pub fn md_offset(req: &CycleReq) -> Option<usize> {
        Self::offset(req.addr, 0xa1_5120, req.size)
    }
    pub fn sh_offset(req: &CycleReq) -> Option<usize> {
        Self::offset(req.addr & !0x2000_0000, 0x4020, req.size)
    }
    fn offset(addr: u32, base: u32, size: Size) -> Option<usize> {
        let offset = addr.checked_sub(base)?;
        ((size == Size::Byte || (size == Size::Word && addr & 1 == 0))
            && offset <= 16 - size as u32)
            .then_some(offset as usize)
    }
    pub fn access(&mut self, req: &CycleReq, offset: usize) -> u32 {
        let lane = &mut self.bytes[offset..offset + req.size as usize];
        let mut data = req.data.to_be_bytes();
        let bytes = &mut data[4 - lane.len()..];
        if req.kind.is_write() {
            lane.copy_from_slice(bytes);
        }
        bytes.copy_from_slice(lane);
        u32::from_be_bytes(data) & (u32::MAX >> ((4 - req.size as u32) * 8))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The PWM aperture selects the adapter but is not COMM storage. A banked
    // Z80 or VDP DMA read of $A15130–$A15139 never returns a COMM byte.
    #[test]
    fn pwm_aperture_does_not_alias_comm() {
        let mut map = Map::POWER;
        let mut comm = Comm::EMPTY;
        map.write(&mut comm, 0xa1_5101, 1);
        for i in 0..16u8 {
            map.write(&mut comm, 0xa1_5120 + u32::from(i), 0x80 | i);
        }
        for address in 0xa1_5130..=0xa1_5139 {
            assert_eq!(map.select(address), Select::Adapter);
            map.write(&mut comm, address, 0x5a);
            assert_eq!(map.read(&[], &comm, address), 0);
        }
        assert_eq!(map.select(0xa1_513a), Select::Host);
        assert!((0..16u8).all(|i| comm.bytes[usize::from(i)] == 0x80 | i));
    }
    #[test]
    fn native_fixed_and_banked_edges_follow_delivered_controls() {
        let overlay = [0xa5; 256];
        let mut map = Map::POWER;
        let mut comm = Comm::EMPTY;
        assert_eq!(map.select(0), Select::Host);
        assert_eq!(map.select(0xa1_30ec), Select::Adapter);
        assert_eq!(
            [0xa1_30ec, 0xa1_30ed, 0xa1_30ee, 0xa1_30ef].map(|a| map.read(&overlay, &comm, a)),
            *b"MARS"
        );
        map.write(&mut comm, 0xa1_5101, 3);
        map.write(&mut comm, 0x71, 0xab);
        for rv in [0, 1] {
            map.write(&mut comm, 0xa1_5107, rv);
            for (addr, byte) in [(0, 0xa5), (0x71, 0xab), (0xff, 0xa5)] {
                assert_eq!(map.select(addr), Select::Adapter);
                assert_eq!(map.read(&overlay, &comm, addr), byte);
            }
            for address in [0x100, 0x3f_ffff] {
                assert_eq!(
                    map.select(address),
                    if rv == 0 {
                        Select::Float
                    } else {
                        Select::Cartridge(address)
                    }
                );
            }
            for offset in [0, 0x7_ffff] {
                assert_eq!(
                    map.select(0x88_0000 + offset),
                    if rv == 0 {
                        Select::Cartridge(offset)
                    } else {
                        Select::Float
                    }
                );
            }
            for bank in 0..4 {
                map.write(&mut comm, 0xa1_5105, bank);
                for offset in [0, 0xf_ffff] {
                    assert_eq!(
                        map.select(0x90_0000 + offset),
                        if rv == 0 {
                            Select::Cartridge((u32::from(bank) << 20) + offset)
                        } else {
                            Select::Float
                        }
                    );
                }
            }
        }
        assert_eq!(map.select(0xa1_30f1), Select::Host);
        assert_eq!(map.select(0xff_1000), Select::Host);
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent board latches, copied without side effects.
pub struct AdapterView {
    pub aden: bool,
    pub released: bool,
    pub rv: bool,
    pub cm: bool,
    pub vres_at: Option<u64>,
    pub button: bool,
    pub bank: u8,
    pub h_vector: [u8; 4],
}
impl Map {
    pub(crate) fn diagnostic_controls(&self) -> crate::DiagnosticEvent {
        crate::DiagnosticEvent::Adapter {
            aden: self.aden,
            rv: self.rv,
            bank: self.bank,
        }
    }

    pub(super) fn inspect(&self) -> AdapterView {
        AdapterView {
            aden: self.aden,
            released: self.released,
            rv: self.rv,
            cm: self.cm,
            vres_at: self.vres_at,
            button: self.button,
            bank: self.bank,
            h_vector: self.h_vector,
        }
    }
}

#[derive(Clone, Copy)]
pub struct EncoderView {
    pub mask: [u8; 2],
    pub pending: [u8; 2],
    pub hen: bool,
    pub h_interval: u8,
    pub h_remaining: u8,
    pub h_reload: bool,
    pub fm: bool,
}
impl Encoder {
    pub(super) fn inspect(&self) -> EncoderView {
        EncoderView {
            mask: self.mask,
            pending: self.pending,
            hen: self.hen,
            h_interval: self.h_interval,
            h_remaining: self.h_remaining,
            h_reload: self.h_reload,
            fm: self.fm,
        }
    }
}
