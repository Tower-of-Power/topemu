// SPDX-License-Identifier: MPL-2.0
//! Banking and IRQ logic for `MMC3`, `MMC6`, `MC-ACC` and `DxROM`.
//!
//! Register map (even/odd pairs, mask `$E001`):
//!
//! | Pair | Even | Odd |
//! |---|---|---|
//! | `$8000` | Bank select and layout | Selected bank data |
//! | `$A000` | Nametable mirroring | RAM protection |
//! | `$C000` | IRQ latch | Clear counter and request reload |
//! | `$E000` | Disable and acknowledge IRQ | Enable IRQ |
//!
//! 1. `MMC3` and `MMC6` clock on raw PPU A12 rises after three low M2 edges.
//!    The alternate IRQ revision requires an explicit reload or a decrement
//!    to zero. `MC-ACC` clocks on falling edges 1, 9, 17, ….
//! 2. `MMC6` gates mirrored internal RAM with a master enable and has separate
//!    read and write enables per half. Following U-1142, a disabled half floats
//!    the bus and the protection latch remains writable with the master off.
//! 3. `DxROM` implements only the `$8000` pair, with narrower bank registers
//!    and fixed layout. Four-screen boards use the PPU's selected CIRAM window.
//! 4. Mapper 206.1 is the Namcot `3407`, `3417` and `3451` boards. They carry the
//!    same chip as `DxROM` and 32 KiB of PRG-ROM, with PRG A13 and A14 wired
//!    straight to the CPU. PRG-ROM is not banked: page n of the ROM answers at
//!    $8000 + n × $2000. The chip still accepts writes to bank registers 6 and 7,
//!    and they select nothing. CHR banking, mirroring by pads, and the missing
//!    IRQ and PRG-RAM are those of `DxROM` (`consensus`, references 1 to 3).
//!    Any other PRG-ROM size is refused.
//!
//! Known unknowns are the exact M2 phase and double-reload glitch (U-1141),
//! `MMC6` disabled-half readback (U-1142), and silicon power-on state (U-1146,
//! U-1147). Console reset retains cartridge latches and memory.
//!
//! References: [S-NES-BOARD](super) §§3, 4, 6.5 and 6.13 (hardware measurements
//! and consensus, except the Mesen2 choices noted in U-1141 and U-1142).
//! Stage 1 source references include Mesen2 `MMC3.h:142-175,215-250,298-334`,
//! `McAcc.h:22-52`, and ares `namco-118.cpp:52-70`.
//!
//! For mapper 206.1:
//!
//! 1. `NESdev` wiki, iNES Mapper 206, section "Submappers", revision 23830,
//!    <https://www.nesdev.org/wiki/INES_Mapper_206>.
//! 2. `NESdev` wiki, NES 2.0 submappers, section "206: 1", revision 24451,
//!    <https://www.nesdev.org/wiki/NES_2.0_submappers>.
//! 3. `NESdev` wiki, `DxROM`, table of Namco boards, revision 1989,
//!    <https://www.nesdev.org/wiki/DxROM>.
//!
//! Provenance of the mapper 206.1 text and code: written by Claude Opus 5.6 from
//! these three public documents. No emulator source was opened.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK_BYTES: usize = 0x2000;
const CHR_BANK_BYTES: usize = 0x0400;
const MMC6_RAM_BYTES: usize = 0x0400;
const A12_LOW_EDGES: u8 = 3;
const A12_HIGH: u8 = 1 << 0;
const IRQ_RELOAD: u8 = 1 << 1;
const IRQ_ENABLED: u8 = 1 << 2;
const IRQ_PENDING: u8 = 1 << 3;

/// Bank, RAM and IRQ wiring selected at load time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Mmc3Revision {
    /// Mapper 4.0, Sharp `MMC3B`/`MMC3C`.
    Standard = 0,
    /// Mapper 4.1, `MMC6` with internal RAM.
    Mmc6 = 1,
    /// Mapper 4.3, Acclaim `MC-ACC`.
    McAcc = 3,
    /// Mapper 4.4, `MMC3A` or NEC.
    Alternate = 4,
    /// Mapper 206, `DxROM`/Namco 108.
    DxRom = 5,
    /// Mapper 206.1, the `DxRom` chip on a board with unbanked 32 KiB PRG-ROM.
    DxRomFixed = 6,
}

impl Mmc3Revision {
    /// Whether the chip is a Namco 108: bank registers only, no IRQ or PRG-RAM.
    #[must_use]
    pub const fn is_namco108(self) -> bool {
        matches!(self, Self::DxRom | Self::DxRomFixed)
    }

    const fn select_mask(self) -> u8 {
        match self {
            Self::DxRom | Self::DxRomFixed => 0x07,
            Self::Mmc6 => 0xe7,
            _ => 0xc7,
        }
    }

    const fn protect_mask(self) -> u8 {
        match self {
            Self::DxRom | Self::DxRomFixed => 0,
            Self::Mmc6 => 0xf0,
            _ => 0xc0,
        }
    }

    const fn bank_mask(self, register: usize) -> u8 {
        let dxrom = self.is_namco108();
        match (register, dxrom) {
            (0 | 1, true) => 0x3e,
            (0 | 1, false) => 0xfe,
            (6 | 7, true) => 0x0f,
            (6 | 7, false) | (_, true) => 0x3f,
            _ => 0xff,
        }
    }
}

/// Resolved wiring and physical RAM chips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mmc3Config {
    pub revision: Mmc3Revision,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub prg_battery: bool,
    pub chr_battery: bool,
    pub payload_sha256: [u8; 32],
}

/// Geometry or wiring incompatible with the selected revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mmc3LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Mirroring,
    Trainer,
}

/// Bank, mirroring, RAM protection and IRQ continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Mmc3State {
    #[id(1)]
    pub banks: [u8; 8],
    #[id(2)]
    pub select: u8,
    #[id(3)]
    pub mirroring: u8,
    #[id(4)]
    pub ram_protect: u8,
    #[id(5)]
    pub irq_latch: u8,
    #[id(6)]
    pub irq_counter: u8,
    #[id(7)]
    pub signals: u8,
    #[id(8)]
    pub a12_low_edges: u8,
    #[id(9)]
    pub prescaler: u8,
}

impl Mmc3State {
    pub(super) const fn cold(mirroring: Mirroring) -> Self {
        Self {
            banks: [0; 8],
            select: 0,
            mirroring: mirroring as u8,
            ram_protect: 0,
            irq_latch: 0,
            irq_counter: 0,
            signals: 0,
            a12_low_edges: 0,
            prescaler: 0,
        }
    }

    const fn has(self, mask: u8) -> bool {
        self.signals & mask != 0
    }

    pub(super) const fn valid_shape(self) -> bool {
        matches!(
            Mirroring::from_u8(self.mirroring),
            Some(Mirroring::Horizontal | Mirroring::Vertical | Mirroring::FourScreen)
        ) && self.signals & !(A12_HIGH | IRQ_RELOAD | IRQ_ENABLED | IRQ_PENDING) == 0
            && (!self.has(IRQ_RELOAD) || self.irq_counter == 0)
            && (!self.has(IRQ_PENDING) || self.has(IRQ_ENABLED))
            && (!self.has(A12_HIGH) || self.a12_low_edges == 0)
            && self.a12_low_edges <= A12_LOW_EDGES
            && self.prescaler < 8
    }
    pub(super) fn prg_bank(self, slot: usize, count: usize) -> usize {
        let swap = self.select & 0x40 != 0;
        match (slot, swap) {
            (0, false) | (2, true) => usize::from(self.banks[6]) % count,
            (1, _) => usize::from(self.banks[7]) % count,
            (0, true) | (2, false) => count - 2,
            _ => count - 1,
        }
    }

    pub(super) fn chr_bank(self, slot: usize) -> u8 {
        let slot = slot ^ usize::from((self.select & 0x80) >> 5);
        if slot < 4 {
            self.banks[slot / 2] | u8::from(slot & 1 != 0)
        } else {
            self.banks[slot - 2]
        }
    }

    pub(super) fn write_tier2(&mut self, fixed_mirroring: bool, addr: u16, value: u8) {
        self.write_register(Mmc3Revision::Standard, fixed_mirroring, addr, value);
    }

    pub(super) fn valid_tier2(self) -> bool {
        let revision = Mmc3Revision::Standard;
        self.valid_shape()
            && self.prescaler == 0
            && self.select & !revision.select_mask() == 0
            && self.ram_protect & !revision.protect_mask() == 0
            && self
                .banks
                .iter()
                .enumerate()
                .all(|(index, bank)| bank & !revision.bank_mask(index) == 0)
    }

    pub(super) const fn tier2_ram_enabled(self, write: bool) -> bool {
        self.ram_protect & 0x80 != 0 && (!write || self.ram_protect & 0x40 == 0)
    }

    pub(super) const fn pending(self) -> bool {
        self.has(IRQ_PENDING)
    }

    pub(super) fn reset_irq(&mut self) {
        self.irq_latch = 0;
        self.irq_counter = 0;
        self.signals = 0;
        self.a12_low_edges = 0;
        self.prescaler = 0;
    }

    pub(super) fn tick_a12_low(&mut self) {
        if !self.has(A12_HIGH) {
            self.a12_low_edges = (self.a12_low_edges + 1).min(A12_LOW_EDGES);
        }
    }

    fn write_register(
        &mut self,
        revision: Mmc3Revision,
        fixed_mirroring: bool,
        addr: u16,
        value: u8,
    ) {
        let register = addr & 0xe001;
        if revision.is_namco108() && register >= 0xa000 {
            return;
        }
        match register {
            0x8000 => self.select = value & revision.select_mask(),
            0x8001 => {
                let selected = usize::from(self.select & 7);
                self.banks[selected] = value & revision.bank_mask(selected);
            }
            0xa000 if !fixed_mirroring => {
                self.mirroring = if value & 1 == 0 {
                    Mirroring::Vertical as u8
                } else {
                    Mirroring::Horizontal as u8
                };
            }
            0xa001 => self.ram_protect = value & revision.protect_mask(),
            0xc000 => self.irq_latch = value,
            0xc001 => {
                self.irq_counter = 0;
                self.signals |= IRQ_RELOAD;
                self.prescaler = 0;
            }
            0xe000 => self.signals &= !(IRQ_ENABLED | IRQ_PENDING),
            0xe001 => self.signals |= IRQ_ENABLED,
            _ => {}
        }
    }

    fn clock_irq(&mut self, revision: Mmc3Revision) {
        let counter = self.irq_counter;
        let reload_requested = self.has(IRQ_RELOAD);
        self.irq_counter = if reload_requested || counter == 0 {
            self.irq_latch
        } else {
            counter - 1
        };
        if self.irq_counter == 0
            && self.has(IRQ_ENABLED)
            && (revision != Mmc3Revision::Alternate || counter == 1 || reload_requested)
        {
            self.signals |= IRQ_PENDING;
        }
        self.signals &= !IRQ_RELOAD;
    }

    pub(super) fn observe_a12(&mut self, revision: Mmc3Revision, addr14: u16) {
        if revision.is_namco108() {
            return;
        }
        let high = addr14 & 0x1000 != 0;
        let was_high = self.has(A12_HIGH);
        if high == was_high {
            return;
        }
        if high {
            self.signals |= A12_HIGH;
            if self.a12_low_edges == A12_LOW_EDGES {
                self.clock_irq(revision);
            }
            self.a12_low_edges = 0;
        } else {
            self.signals &= !A12_HIGH;
            if revision == Mmc3Revision::McAcc {
                if self.prescaler == 0 {
                    self.clock_irq(revision);
                }
                self.prescaler = (self.prescaler + 1) & 7;
            }
        }
    }
}

/// Mounted mapper 4 or 206 and its banked memory.
pub struct Mmc3Board {
    config: Mmc3Config,
    state: Mmc3State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
    confirmed_chr_ram: Option<Box<[u8]>>,
}

impl Mmc3Board {
    /// Mount the chips and initialize the cartridge state.
    ///
    /// # Errors
    /// Refuses incompatible ROM, RAM, mirroring or a trainer without backing RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Mmc3Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Mmc3LoadError> {
        Self::validate_geometry(config, prg_rom.len(), chr_rom.len())?;
        let mut wram = ram_block(1, config.prg_battery, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let mmc6 = config.revision == Mmc3Revision::Mmc6;
            if !wram.as_mut().is_some_and(|ram| {
                let offset = if mmc6 { 0 } else { 0x1000 % ram.len() };
                ram.write(offset, trainer)
            }) {
                return Err(Mmc3LoadError::Trainer);
            }
        }
        let cram = ram_block(2, config.chr_battery, config.chr_ram_len);
        let confirmed_prg_ram = confirmed(wram.as_ref(), config.prg_battery);
        let confirmed_chr_ram = confirmed(cram.as_ref(), config.chr_battery);
        Ok(Self {
            config,
            state: Mmc3State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram: wram,
            chr_ram: cram,
            confirmed_prg_ram,
            confirmed_chr_ram,
        })
    }

    fn validate_geometry(config: Mmc3Config, prg: usize, chr: usize) -> Result<(), Mmc3LoadError> {
        let dxrom = config.revision.is_namco108();
        let (prg_limit, chr_limit) = if dxrom { (16, 64) } else { (64, 256) };
        if !(4 * PRG_BANK_BYTES..=prg_limit * PRG_BANK_BYTES).contains(&prg)
            || prg % (PRG_BANK_BYTES) != 0
            || (config.revision == Mmc3Revision::DxRomFixed && prg != 4 * PRG_BANK_BYTES)
        {
            return Err(Mmc3LoadError::PrgRom);
        }
        if chr > chr_limit * CHR_BANK_BYTES || chr % (CHR_BANK_BYTES) != 0 || (dxrom && chr == 0) {
            return Err(Mmc3LoadError::ChrRom);
        }
        let prg_ram = config.prg_ram_len;
        let valid_prg_ram = match config.revision {
            Mmc3Revision::DxRom | Mmc3Revision::DxRomFixed => prg_ram == 0,
            Mmc3Revision::Mmc6 => prg_ram == MMC6_RAM_BYTES,
            _ => prg_ram <= PRG_BANK_BYTES,
        };
        if !valid_prg_ram || (config.prg_battery && prg_ram == 0) {
            return Err(Mmc3LoadError::PrgRam);
        }
        let chr_ram = config.chr_ram_len;
        let valid_chr_ram = if chr == 0 {
            (8 * CHR_BANK_BYTES..=chr_limit * CHR_BANK_BYTES).contains(&chr_ram)
        } else {
            chr_ram == 0
        };
        if !valid_chr_ram || (config.chr_battery && chr_ram == 0) {
            return Err(Mmc3LoadError::ChrRam);
        }
        if !matches!(
            config.mirroring,
            Mirroring::Horizontal | Mirroring::Vertical | Mirroring::FourScreen
        ) {
            return Err(Mmc3LoadError::Mirroring);
        }
        Ok(())
    }

    #[must_use]
    pub const fn config(&self) -> Mmc3Config {
        self.config
    }

    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.config.payload_sha256
    }

    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.prg_rom.len()
    }

    #[must_use]
    pub fn chr_len(&self) -> usize {
        self.chr_rom.len()
    }

    #[must_use]
    pub const fn prg_ram_len(&self) -> usize {
        self.config.prg_ram_len
    }

    #[must_use]
    pub const fn battery(&self) -> bool {
        self.config.prg_battery
    }

    #[must_use]
    pub const fn prg_ram_block(&self) -> Option<&MemBlock> {
        self.prg_ram.as_ref()
    }

    pub const fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.prg_ram.as_mut()
    }

    #[must_use]
    pub const fn chr_ram_block(&self) -> Option<&MemBlock> {
        self.chr_ram.as_ref()
    }

    pub const fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.chr_ram.as_mut()
    }

    /// Immutable wiring and the revision of the deterministic latch boot policy.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 5] {
        [
            b'M',
            1,
            self.config.revision as u8,
            self.config.mirroring as u8,
            u8::from(self.config.chr_battery),
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Mmc3State {
        self.state
    }

    /// Validate latches against the mounted wiring.
    ///
    /// # Errors
    /// Refuses invalid or revision-incompatible latched state.
    pub fn validate_state(&self, state: Mmc3State) -> Result<(), StateError> {
        let revision = self.config.revision;
        if !state.valid_shape()
            || state.select & !revision.select_mask() != 0
            || state.ram_protect & !revision.protect_mask() != 0
            || state
                .banks
                .iter()
                .enumerate()
                .any(|(reg, &bank)| bank & !revision.bank_mask(reg) != 0)
            || (self.fixed_mirroring() && state.mirroring != self.config.mirroring as u8)
            || (!self.fixed_mirroring() && state.mirroring == Mirroring::FourScreen as u8)
            || (revision != Mmc3Revision::McAcc && state.prescaler != 0)
            || (revision == Mmc3Revision::McAcc && state.a12_low_edges != 0)
            || (revision.is_namco108()
                && (state.signals | state.irq_counter | state.irq_latch | state.a12_low_edges) != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Restore the cartridge's continuation.
    ///
    /// # Errors
    /// Refuses invalid or revision-incompatible latched state.
    pub fn load_state(&mut self, state: Mmc3State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = state;
        Ok(())
    }

    fn fixed_mirroring(&self) -> bool {
        self.config.revision.is_namco108() || self.config.mirroring == Mirroring::FourScreen
    }

    fn prg_offset(&self, addr: u16) -> usize {
        if self.config.revision == Mmc3Revision::DxRomFixed {
            return usize::from(addr & 0x7fff);
        }
        let count = self.prg_rom.len() / PRG_BANK_BYTES;
        let bank = self.state.prg_bank(usize::from((addr >> 13) & 3), count);
        bank * PRG_BANK_BYTES + (usize::from(addr) & (PRG_BANK_BYTES - 1))
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let bank = self.state.chr_bank(usize::from(addr >> 10));
        usize::from(bank) * CHR_BANK_BYTES + (usize::from(addr) & (CHR_BANK_BYTES - 1))
    }

    /// Whether the current RAM protection pins accept a CPU WRAM write.
    #[must_use]
    pub fn prg_ram_write_enabled(&self, addr: u16) -> bool {
        self.prg_ram_access(addr, true).is_some()
    }

    /// Whether the IRQ output is enabled, independent of the pending latch.
    #[must_use]
    pub const fn irq_enabled(&self) -> bool {
        self.state.has(IRQ_ENABLED)
    }

    fn prg_ram_access(&self, addr: u16, write: bool) -> Option<usize> {
        if self.config.prg_ram_len == 0 || !(0x6000..0x8000).contains(&addr) {
            return None;
        }
        let protect = self.state.ram_protect;
        if self.config.revision == Mmc3Revision::Mmc6 {
            if addr < 0x7000 || self.state.select & 0x20 == 0 {
                return None;
            }
            let mask = if addr & 0x0200 == 0 { 0x20 } else { 0x80 };
            let required = if write { mask | (mask >> 1) } else { mask };
            return (protect & required == required).then_some(usize::from(addr & 0x03ff));
        }
        let enabled = protect & 0x80 != 0 && (!write || protect & 0x40 == 0);
        enabled.then_some(usize::from(addr - 0x6000) % self.config.prg_ram_len)
    }
}

fn ram_block(key: u8, durable: bool, len: usize) -> Option<MemBlock> {
    let class = if durable {
        MemClass::Durable
    } else {
        MemClass::Volatile
    };
    (len != 0).then(|| {
        MemBlock::new(
            MemId {
                path: CART_MEM_PATH,
                key,
            },
            class,
            len,
        )
    })
}

pub(super) fn confirmed(ram: Option<&MemBlock>, durable: bool) -> Option<Box<[u8]>> {
    ram.filter(|_| durable).map(|ram| Box::from(ram.bytes()))
}

pub(super) fn nvram_changed(ram: Option<&MemBlock>, baseline: Option<&[u8]>) -> bool {
    baseline.is_some_and(|bytes| ram.is_some_and(|ram| ram.bytes() != bytes))
}

pub(super) fn acknowledge(ram: Option<&MemBlock>, baseline: Option<&mut [u8]>) {
    if let Some((ram, bytes)) = ram.zip(baseline) {
        bytes.copy_from_slice(ram.bytes());
    }
}

impl NesBoardTrait for Mmc3Board {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        if addr >= 0x8000 {
            let fixed = self.fixed_mirroring();
            self.state
                .write_register(self.config.revision, fixed, addr, value);
        } else if let Some((offset, ram)) =
            self.prg_ram_access(addr, true).zip(self.prg_ram.as_mut())
        {
            let written = ram.set(offset, value);
            debug_assert!(written);
        }
        None
    }

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg_rom.get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        (addr >= 0x8000)
            .then(|| self.prg_offset(addr))
            .filter(|&offset| offset < self.prg_rom_len())
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        let data = if addr >= 0x8000 {
            self.prg_rom.get(self.prg_offset(addr)).copied()
        } else {
            self.prg_ram_access(addr, false)
                .zip(self.prg_ram.as_ref())
                .and_then(|(offset, ram)| ram.get(offset))
        };
        data.map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn observe_ppu_addr(&mut self, addr14: u16, _m2_cycle: u64) {
        self.state.observe_a12(self.config.revision, addr14);
    }

    fn tick_m2(&mut self, _m2_cycle: u64) {
        if !matches!(
            self.config.revision,
            Mmc3Revision::DxRom | Mmc3Revision::DxRomFixed | Mmc3Revision::McAcc
        ) {
            self.state.tick_a12_low();
        }
    }

    fn irq_asserted(&self) -> bool {
        self.state.pending()
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        match addr14 & 0x3fff {
            addr @ 0..=0x1fff => {
                let offset = self.chr_offset(addr);
                if let Some(ram) = &self.chr_ram {
                    ram.get(offset % ram.len()).unwrap_or(0)
                } else {
                    self.chr_rom[offset % self.chr_rom.len()]
                }
            }
            addr @ 0x2000..=0x3eff => ciram[ciram_index(addr, self.mirroring()) & 0x07ff],
            _ => 0,
        }
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        match addr14 & 0x3fff {
            addr @ 0..=0x1fff => {
                let offset = self.chr_offset(addr);
                if let Some(ram) = self.chr_ram.as_mut() {
                    let written = ram.set(offset % ram.len(), value);
                    debug_assert!(written);
                }
            }
            addr @ 0x2000..=0x3eff => ciram[ciram_index(addr, self.mirroring()) & 0x07ff] = value,
            _ => {}
        }
    }

    fn mirroring(&self) -> Mirroring {
        Mirroring::from_u8(self.state.mirroring).unwrap_or(self.config.mirroring)
    }

    fn nvram_dirty(&self) -> bool {
        nvram_changed(self.prg_ram.as_ref(), self.confirmed_prg_ram.as_deref())
            || nvram_changed(self.chr_ram.as_ref(), self.confirmed_chr_ram.as_deref())
    }

    fn clear_nvram_dirty(&mut self) {
        acknowledge(self.prg_ram.as_ref(), self.confirmed_prg_ram.as_deref_mut());
        acknowledge(self.chr_ram.as_ref(), self.confirmed_chr_ram.as_deref_mut());
    }
}
