// SPDX-License-Identifier: MPL-2.0
//! Tier-1 cartridge windows and latches (cartridge specification §§1–5).

use alloc::{boxed::Box, collections::VecDeque};
use top_6502::{Direction, Proposal};
use top_bus::CycleBacking;
use top_state::{MemBlock, MemClass, MemId, Pod, file::PowerOn};

use super::{Bank, BankWindow, Cartridge, Hotspot, MapperError, Scheme, tape::Tape};

mod arm;
mod dpc;
mod elfboard;
mod supercharger;
mod tier2;

pub use arm::{ArmDebug, ArmExit};
pub use supercharger::FastLoad;

const HOTSPOT_CAPACITY: usize = 64;

use tier2::Loc;

#[derive(Clone, Copy, Pod)]
pub struct Latches {
    #[id(1)]
    pub(super) rom: [u8; 3],
    #[id(2)]
    high_ram: u8,
    #[id(3)]
    fe_armed: bool,
    /// 3E/3EX: RAM bank of the low window in slot 0. 3E+: one selector per
    /// 1 KiB segment, a ROM bank below `RAM_SEGMENT` or `RAM_SEGMENT | bank`.
    #[id(4)]
    pub(super) seg: [u16; 4],
    /// FC: bank staged for the next commit read.
    #[id(5)]
    pub(super) staged: u16,
    /// Bit 0: 3E/3EX low window is RAM; MDM selector locked.
    #[id(6)]
    pub(super) flags: u8,
    /// Multicart: index of the mounted slice.
    #[id(7)]
    pub(super) game: u8,
    /// WD and FA2: CPU cycles seen so far, the clock of their delays.
    #[id(8)]
    pub(super) stamp: u64,
    /// WD: cycle of the pending layout's hotspot read. FA2: cycle at which a
    /// started flash command completes.
    #[id(9)]
    pub(super) mark: u64,
    /// 4A50: address and data of the previous cycle.
    #[id(10)]
    pub(super) last_addr: u16,
    #[id(11)]
    pub(super) last_data: u8,
    /// DPC fetchers, music oscillator and random-number generator.
    #[id(12)]
    pub(super) dpc: dpc::Dpc,
    /// DPC+, CDF, CDFJ and CDFJ+: music, registers, ARM time and the stall.
    #[id(13)]
    pub(super) arm: arm::ArmState,
}

const RAM_SEGMENT: u16 = 0x100;
const FLAG: u8 = 1;
/// 3E+ RAM banks of 512 bytes.
const PLUS_RAM_BANKS: u16 = 64;

/// Geometry that bounds restored latches.
#[derive(Clone, Copy)]
pub struct Geometry {
    pub banks: u16,
    pub ram_banks: u16,
}

impl Default for Latches {
    fn default() -> Self {
        Self::cold(0)
    }
}

impl Latches {
    const fn cold(game: u8) -> Self {
        Self {
            rom: [0; 3],
            high_ram: 0,
            fe_armed: false,
            seg: [0; 4],
            staged: 0,
            flags: 0,
            game,
            stamp: 0,
            mark: 0,
            last_addr: 0,
            last_data: 0,
            dpc: dpc::Dpc::ABSENT,
            arm: arm::ArmState::ABSENT,
        }
    }

    pub fn valid(self, scheme: Scheme, geometry: Geometry) -> bool {
        let Geometry { banks, ram_banks } = geometry;
        let games = scheme.multicart_games().unwrap_or(1);
        if !self.dpc.valid(scheme == Scheme::Dpc) {
            return false;
        }
        let family = arm::class(scheme);
        if !self.arm.valid(family) {
            return false;
        }
        if family.is_some() {
            return u16::from(self.rom[0]) < banks
                && self.rom[1..] == [0, 0]
                && self.high_ram == 0
                && !self.fe_armed
                && self.seg == [0; 4]
                && self.staged == 0
                && self.flags == 0
                && self.game == 0
                && self.stamp == 0
                && self.mark == 0
                && self.last_addr == 0
                && self.last_data == 0;
        }
        if let Some(ok) = self.valid_tier2(scheme, banks) {
            return ok
                && self.high_ram == 0
                && !self.fe_armed
                && self.staged == 0
                && self.game == 0;
        }
        let rom_ok = if scheme == Scheme::ThreeEPlus {
            self.rom == [0; 3]
        } else {
            u16::from(self.rom[0]) < banks
                && if scheme == Scheme::E0 {
                    self.rom[1] < 8 && self.rom[2] < 8
                } else {
                    self.rom[1..] == [0, 0]
                }
        };
        let seg_ok = match scheme {
            Scheme::ThreeE | Scheme::ThreeEx => self.seg[0] < ram_banks && self.seg[1..] == [0; 3],
            Scheme::ThreeEPlus => self.seg.iter().all(|&s| {
                if s & RAM_SEGMENT == 0 {
                    s < banks
                } else {
                    s & !RAM_SEGMENT < PLUS_RAM_BANKS
                }
            }),
            _ => self.seg == [0; 4],
        };
        let flag_ok = match scheme {
            Scheme::ThreeE | Scheme::ThreeEx | Scheme::Mdm => self.flags & !FLAG == 0,
            _ => self.flags == 0,
        };
        rom_ok
            && self.stamp == 0
            && self.mark == 0
            && self.last_addr == 0
            && self.last_data == 0
            && seg_ok
            && flag_ok
            && if scheme == Scheme::E7 {
                self.high_ram < 4
            } else {
                self.high_ram == 0
            }
            && (!self.fe_armed || scheme == Scheme::Fe)
            && if scheme == Scheme::Fc {
                // The first staging write holds a two-bit part even on a
                // one-bank image, before the second write reduces it.
                self.staged < banks.max(4)
            } else {
                self.staged == 0
            }
            && self.game < games
    }
}

/// A cartridge with optional debugger history.
pub struct Mapper {
    /// Board in effect. A multicart runs the board of its mounted slice.
    scheme: Scheme,
    /// Scheme the machine was configured with.
    outer: Scheme,
    rom: Box<[u8]>,
    /// Whole multicart image, from which `rom` is the mounted slice.
    image: Option<Box<[u8]>>,
    boot_latches: Latches,
    cv_ram_image: Option<Box<[u8]>>,
    ram_banks: u16,
    /// FA2's guest flash.
    pub flash: Option<MemBlock>,
    /// Multicart slice currently copied into `rom`.
    mounted: u8,
    pub latches: Latches,
    /// DPC and Supercharger: time and tick rate of the bus cycle in progress.
    /// Refreshed before every cycle, so it is not state.
    bus_time: (u64, u64),
    pub ram: Option<MemBlock>,
    hotspots: Option<VecDeque<Hotspot>>,
    /// Supercharger: the cassette. `rom` holds the BIOS.
    tape: Option<Tape>,
    /// Supercharger: the cycle in progress accesses $1FF8 and commits the
    /// held byte after its data phase.
    ar_commit: bool,
    /// DPC+, CDF, CDFJ and CDFJ+: the family and the cycle in progress.
    arm: Option<arm::Board>,
    /// ELF: the cartridge runtime. Its board record is `arm` with `Family::Elf`.
    elf: Option<Box<super::elf::Runtime>>,
    /// ELF: the byte that the board ORs into every cycle that the cartridge does not answer.
    /// Not state: it follows the queue, which is.
    drive_or: u8,
}

impl Mapper {
    /// Validate an image for its scheme. A Supercharger needs a cassette and
    /// a BIOS that this constructor cannot take.
    fn check_media(scheme: Scheme, rom: &[u8]) -> Result<(), MapperError> {
        if scheme == Scheme::Ar {
            return Err(MapperError::MissingFirmware(scheme));
        }
        scheme.validate(rom)
    }

    /// Initialize documented boot banks and seed the physical RAM. Enabling
    /// boot bank variation derives movable banks from the same durable seed.
    ///
    /// # Errors
    /// Rejects unsupported schemes and images with invalid geometry.
    pub fn new(
        scheme: Scheme,
        rom: Box<[u8]>,
        path: [u8; 4],
        power: PowerOn,
        vary_banks: bool,
    ) -> Result<Self, MapperError> {
        Self::with_game(scheme, rom, path, power, vary_banks, 0)
    }

    /// As [`Mapper::with_elf_options`] with the documented ELF options
    /// (`tier1` on, the fast profile off).
    ///
    /// # Errors
    /// Rejects unsupported schemes, invalid geometry and a game number past
    /// the wrapper's slice count.
    pub fn with_game(
        outer: Scheme,
        rom: Box<[u8]>,
        path: [u8; 4],
        power: PowerOn,
        vary_banks: bool,
        game: u8,
    ) -> Result<Self, MapperError> {
        Self::with_elf_options(
            outer,
            rom,
            path,
            power,
            vary_banks,
            game,
            super::ElfOptions::default(),
        )
    }

    /// As [`Mapper::new`], mounting slice `game` of a multicart image.
    /// `elf_options` apply only to an ELF image and take effect at this power-on.
    ///
    /// # Errors
    /// Rejects unsupported schemes, invalid geometry and a game number past
    /// the wrapper's slice count.
    ///
    /// # Panics
    /// Panics if the allocated RAM disagrees with the validated geometry.
    #[allow(
        clippy::too_many_lines,
        reason = "one constructor lists every board's power-on state"
    )]
    pub fn with_elf_options(
        outer: Scheme,
        mut rom: Box<[u8]>,
        path: [u8; 4],
        power: PowerOn,
        vary_banks: bool,
        game: u8,
        elf_options: super::ElfOptions,
    ) -> Result<Self, MapperError> {
        Self::check_media(outer, &rom)?;
        let mut scheme = outer;
        let mut image = None;
        if game != 0 && outer.multicart_games().is_none() {
            return Err(MapperError::InvalidImage {
                scheme: outer,
                len: rom.len(),
            });
        }
        if let Some(games) = outer.multicart_games() {
            if game >= games {
                return Err(MapperError::InvalidImage {
                    scheme: outer,
                    len: rom.len(),
                });
            }
            let slice = rom.len() / usize::from(games);
            scheme = Scheme::multicart_slice_board(slice).expect("validated multicart slice");
            let whole = rom;
            rom = slice_of(&whole, game, slice);
            image = Some(whole);
        }
        let family = arm::Family::of(scheme, &rom);
        let (ram_len, ram_banks) = ram_geometry(scheme, &rom);
        let ram = (ram_len != 0)
            .then(|| MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, ram_len));
        let rom = Self::normalize(scheme, rom);
        let mut rom = match family {
            Some(family) => Self::arm_normalize(family, rom),
            None => rom,
        };
        let cv_ram_image = (scheme == Scheme::Cv && rom.len() == 4096).then(|| rom[..1024].into());
        match (scheme, rom.len()) {
            (Scheme::Rom2K, 4096) => rom = rom[..2048].into(),
            (Scheme::Rom4K, 8192) => rom = rom[..4096].into(),
            (Scheme::Cv, 4096) => rom = rom[2048..].into(),
            (Scheme::Rom2K | Scheme::Cv, len) if !len.is_power_of_two() => {
                // R-CART specifies zero padding for 2K. CV follows it pending U-1459.
                let mut padded = rom.into_vec();
                padded.resize(len.next_power_of_two(), 0);
                rom = padded.into_boxed_slice();
            }
            _ => {}
        }
        let mut mapper = Self {
            scheme,
            outer,
            rom,
            image,
            boot_latches: Latches::cold(game),
            cv_ram_image,
            ram_banks,
            flash: Self::flash_block(scheme, path),
            mounted: game,
            latches: Latches::cold(game),
            bus_time: (0, 0),
            ram,
            hotspots: None,
            tape: None,
            ar_commit: false,
            arm: family.map(arm::Board::new),
            elf: None,
            drive_or: 0,
        };
        if scheme == Scheme::Elf {
            mapper
                .elf_attach(path, power, elf_options)
                .map_err(|_| MapperError::InvalidImage {
                    scheme,
                    len: mapper.rom.len(),
                })?;
        }
        let last = mapper.last_bank();
        let mut rom_latches = match scheme {
            _ if mapper.arm.is_some() => [family.map_or(0, arm::Family::start_bank), 0, 0],
            Scheme::E0 => [4, 5, 6],
            Scheme::F8 | Scheme::F8Sc | Scheme::Dpc | Scheme::Ef | Scheme::Bf => [1, 0, 0],
            Scheme::Fa | Scheme::EfSc | Scheme::Df | Scheme::DfSc | Scheme::BfSc | Scheme::F0 => {
                [boot_bank(scheme), 0, 0]
            }
            Scheme::Sb => [last, 0, 0],
            Scheme::Cm => [3, 0, 0],
            _ => [0; 3],
        };
        if vary_banks
            && mapper.arm.is_none()
            && !matches!(scheme, Scheme::ThreeEPlus | Scheme::S4A50)
        {
            let windows = if scheme == Scheme::E0 { 3 } else { 1 };
            let count = mapper.bank_count();
            for (i, bank) in rom_latches[..windows].iter_mut().enumerate() {
                *bank = select_bank(power.byte(path, 2, 1, i as u64), count);
            }
            if scheme == Scheme::E7 {
                mapper.latches.high_ram = power.byte(path, 2, 2, 0) & 3;
            }
        }
        mapper.latches.rom = rom_latches;
        if let Some(family) = family {
            mapper.latches.arm = arm::ArmState::cold(family);
        }
        if scheme == Scheme::Dpc {
            mapper.latches.dpc = dpc::Dpc::COLD;
        }
        if scheme == Scheme::ThreeEPlus {
            // Segment 3 holds ROM bank 0; the others are undefined at power-on.
            let count = mapper.bank_count();
            for (i, seg) in mapper.latches.seg[..3].iter_mut().enumerate() {
                *seg = u16::from(select_bank(power.byte(path, 2, 3, i as u64), count));
            }
        }
        mapper.boot_latches = mapper.latches;
        mapper.reset(power);
        Ok(mapper)
    }

    /// Power cycle. A multicart advances its slice index once, modulo the
    /// number of games, before the new slice boots (cartridge spec §9).
    pub fn power_cycle(&mut self, power: PowerOn) {
        if let Some(games) = self.outer.multicart_games() {
            self.boot_latches.game = (self.latches.game + 1) % games;
        }
        let kept = self.latches;
        self.reset(power);
        if self.scheme == Scheme::Ar {
            self.ar_keep_transport(&kept);
        }
    }

    fn reset(&mut self, power: PowerOn) {
        let boot = self.boot_latches;
        self.restore(&boot);
        if let Some(board) = self.arm {
            if board.family == arm::Family::Elf {
                self.elf_power_on(power);
            } else {
                self.arm_init_sram(board.family);
            }
            return;
        }
        if let Some(ram) = &mut self.ram {
            if let Some(image) = &self.cv_ram_image {
                assert!(ram.write(0, image));
            } else {
                let path = ram.id().path;
                for i in 0..ram.len() {
                    assert!(ram.set(i, power.byte(path, 1, 1, i as u64)));
                }
            }
        }
    }

    pub fn bank_count(&self) -> u16 {
        if let Some(board) = self.arm {
            return board.family.banks();
        }
        let size = match self.scheme {
            Scheme::Rom2K | Scheme::Cv => return 1,
            // A cassette's banks are its loads.
            Scheme::Ar => {
                return self.tape.as_ref().map_or(1, |tape| {
                    u16::try_from(tape.loads().len()).expect("at most 32 loads")
                });
            }
            Scheme::E0 | Scheme::ThreeEPlus | Scheme::Wd | Scheme::WdSw => 1024,
            Scheme::E7 | Scheme::ThreeF | Scheme::ThreeE | Scheme::ThreeEx => 2048,
            _ => 4096,
        };
        u16::try_from(self.rom.len() / size).expect("at most 256 ROM banks")
    }

    /// Number of selectable RAM banks for the RAM-banked 3E family.
    pub const fn ram_bank_count(&self) -> u16 {
        self.ram_banks
    }

    fn last_bank(&self) -> u8 {
        u8::try_from(self.bank_count() - 1).expect("last ROM bank fits in a byte")
    }

    /// Mount slice `game` of a multicart image.
    fn mount(&mut self, game: u8) {
        if let Some(image) = self.image.as_ref().filter(|_| {
            self.outer
                .multicart_games()
                .is_some_and(|games| game < games)
        }) {
            let slice = self.rom.len();
            self.rom = slice_of(image, game, slice);
            self.mounted = game;
        }
    }

    /// The mounted ROM image, every bank in order. A multicart shows the
    /// mounted game's slice.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// Write cartridge RAM bytes for a debugger. False, changing nothing, when the
    /// cartridge has no RAM or the range lies outside it.
    pub fn debug_write_ram(&mut self, offset: usize, bytes: &[u8]) -> bool {
        self.ram
            .as_mut()
            .is_some_and(|ram| ram.write(offset, bytes))
    }

    pub fn set_hotspot_logging(&mut self, enabled: bool) {
        if enabled != self.hotspots.is_some() {
            self.hotspots = enabled.then(|| VecDeque::with_capacity(HOTSPOT_CAPACITY));
        }
    }

    pub fn restore(&mut self, latches: &Latches) {
        if latches.game != self.mounted {
            self.mount(latches.game);
        }
        self.latches = *latches;
        if let Some(log) = self.hotspots.as_mut() {
            log.clear();
        }
        if self.elf.is_some() {
            self.elf_restore();
        }
    }

    fn log(&mut self, cycle: Proposal, window: BankWindow) {
        if let Some(log) = self.hotspots.as_mut() {
            if log.len() == HOTSPOT_CAPACITY {
                log.pop_front();
            }
            log.push_back(Hotspot { cycle, window });
        }
    }

    /// 3E-family bank commands: W $3F selects ROM and W $3E selects RAM.
    fn command_3e(&mut self, cycle: Proposal, byte: u8) {
        let rom_banks = self.bank_count();
        if self.scheme == Scheme::ThreeEPlus {
            let slot = usize::from(byte >> 6);
            let index = u16::from(byte & 63);
            // An absent ROM bank wraps into RAM: index minus ROM count (U-1445).
            let sel = if cycle.pin_address == 0x3e {
                RAM_SEGMENT | index
            } else if index < rom_banks {
                index
            } else {
                RAM_SEGMENT | ((index - rom_banks) % PLUS_RAM_BANKS)
            };
            self.latches.seg[slot] = sel;
            self.log(cycle, plus_window(slot, sel));
        } else if cycle.pin_address == 0x3f {
            self.latches.flags &= !FLAG;
            self.select_rom(cycle, 0, select_bank(byte, rom_banks));
        } else {
            let bank = u16::from(byte) % self.ram_banks;
            self.latches.seg[0] = bank;
            self.latches.flags |= FLAG;
            self.log(cycle, ram_window(0x1000, 0x17ff, bank.to_le_bytes()[0]));
        }
    }

    /// FC stages a bank over two writes and commits it on a read of $1FFC.
    fn stage_fc(&mut self, address: u16, byte: u8) {
        let count = self.bank_count();
        match address {
            0x1ff8 => self.latches.staged = u16::from(byte & 3),
            0x1ff9 => {
                let shifted = u16::from(byte) << 2;
                self.latches.staged = if shifted < count {
                    (self.latches.staged + shifted) % count
                } else {
                    u16::from(byte) % count
                };
            }
            _ => {}
        }
    }

    fn select_rom(&mut self, cycle: Proposal, slot: usize, bank: u8) {
        self.latches.rom[slot] = bank;
        let window = match self.scheme {
            Scheme::E0 => {
                let base = 0x1000 + u16::try_from(slot).expect("E0 slot") * 1024;
                rom_window(base, base + 1023, bank)
            }
            Scheme::E7 if bank == self.last_bank() => ram_window(0x1000, 0x17ff, 0),
            Scheme::E7 | Scheme::ThreeF | Scheme::ThreeE | Scheme::ThreeEx => {
                rom_window(0x1000, 0x17ff, bank)
            }
            _ => rom_window(self.linear_rom_start(), 0x1fff, bank),
        };
        self.log(cycle, window);
    }

    fn linear_rom_start(&self) -> u16 {
        match self.scheme {
            Scheme::Rom4KSc
            | Scheme::F8Sc
            | Scheme::F6Sc
            | Scheme::F4Sc
            | Scheme::EfSc
            | Scheme::DfSc
            | Scheme::BfSc => 0x1100,
            Scheme::Fa | Scheme::Fa2 => 0x1200,
            // The chip's registers take $1000–107F.
            Scheme::Dpc | Scheme::DpcPlus => 0x1080,
            _ => 0x1000,
        }
    }

    fn ram_port(&self, address: u16) -> Option<Port> {
        // Every scheme that decodes a RAM port allocates its RAM, so a
        // cartridge without RAM never reaches the scheme match.
        self.ram.as_ref()?;
        match (self.scheme, address) {
            (
                Scheme::Rom4KSc
                | Scheme::F8Sc
                | Scheme::F6Sc
                | Scheme::F4Sc
                | Scheme::EfSc
                | Scheme::DfSc
                | Scheme::BfSc,
                0x1000..=0x10ff,
            ) => Some(split(address, 128, 0)),
            // 3E: read $1000–13FF, write $1400–17FF, as CV.
            (Scheme::ThreeE | Scheme::ThreeEx, 0x1000..=0x17ff)
                if self.latches.flags & FLAG != 0 =>
            {
                Some(split(
                    address ^ 0x0400,
                    1024,
                    usize::from(self.latches.seg[0]) * 1024,
                ))
            }
            // 3E+: each RAM segment reads its low 512 bytes, writes its high 512.
            (Scheme::ThreeEPlus, 0x1000..=0x1fff) => {
                let sel = self.latches.seg[usize::from((address >> 10) & 3)];
                (sel & RAM_SEGMENT != 0)
                    .then(|| split(address ^ 0x0200, 512, usize::from(sel & !RAM_SEGMENT) * 512))
            }
            (Scheme::Fa | Scheme::Fa2, 0x1000..=0x11ff) => Some(split(address, 256, 0)),
            (Scheme::E7, 0x1000..=0x17ff) if self.latches.rom[0] == self.last_bank() => {
                Some(split(address, 1024, 0))
            }
            (Scheme::E7, 0x1800..=0x19ff) => Some(split(
                address,
                256,
                1024 + usize::from(self.latches.high_ram) * 256,
            )),
            (Scheme::Cv, 0x1000..=0x17ff) => Some(split(address ^ 0x0400, 1024, 0)),
            _ => self
                .wd_ram_port(address)
                .or_else(|| self.cm_ram_port(address))
                .or_else(|| self.s4a50_ram_port(address)),
        }
    }

    /// The storage a CPU access to the cartridge window reaches, with no side effect.
    /// The boards whose data is no plain image offset report nothing: the cassette, the
    /// DPC chip, the 4A50 and the ARM boards, and a flash status read.
    pub fn backing(&self, address: u16, write: bool) -> Option<CycleBacking> {
        if address & 0x1000 == 0
            || self.arm.is_some()
            || matches!(self.scheme, Scheme::Ar | Scheme::Dpc | Scheme::S4A50)
            || self.fa2_status(address).is_some()
        {
            return None;
        }
        let ram = |offset: usize| {
            u32::try_from(offset).ok().map(|offset| CycleBacking {
                space: crate::BACKING_CART_RAM,
                offset,
                bank: 0,
            })
        };
        match self.ram_port(address) {
            Some(Port::Read(offset)) => (!write).then(|| ram(offset)).flatten(),
            Some(Port::Write(offset)) => write.then(|| ram(offset)).flatten(),
            Some(Port::Both(offset, lands)) => (!write || lands).then(|| ram(offset)).flatten(),
            None if write => None,
            None => {
                let offset = self.rom_offset(address);
                let banks = usize::from(self.bank_count()).max(1);
                let bank = offset / (self.rom.len() / banks).max(1);
                Some(CycleBacking {
                    space: crate::BACKING_ROM,
                    offset: u32::try_from(offset).ok()?,
                    bank: u16::try_from(bank).ok()?,
                })
            }
        }
    }

    fn rom_offset(&self, address: u16) -> usize {
        let addr = usize::from(address);
        let low_bank = usize::from(self.latches.rom[0]);
        match self.scheme {
            Scheme::Rom2K | Scheme::Cv => addr & (self.rom.len() - 1),
            Scheme::E0 => {
                let slot = (addr >> 10) & 3;
                let bank = self.latches.rom.as_slice().get(slot).copied().unwrap_or(7);
                usize::from(bank) * 1024 + (addr & 1023)
            }
            Scheme::Wd | Scheme::WdSw => self.wd_offset(addr),
            Scheme::S4A50 => match self.loc_4a50(address) {
                Loc::Rom(offset) => offset,
                Loc::Ram(_) => 0,
            },
            Scheme::ThreeEPlus => {
                let sel = self.latches.seg[(addr >> 10) & 3];
                usize::from(sel) * 1024 + (addr & 1023)
            }
            Scheme::E7 | Scheme::ThreeF | Scheme::ThreeE | Scheme::ThreeEx => {
                let bank = if addr & 2048 == 0 {
                    low_bank
                } else {
                    usize::from(self.last_bank())
                };
                bank * 2048 + (addr & 2047)
            }
            _ => low_bank * 4096 + (addr & 4095),
        }
    }
}

/// Cartridge RAM size in bytes and the number of selectable RAM banks.
fn ram_geometry(scheme: Scheme, rom: &[u8]) -> (usize, u16) {
    match scheme {
        Scheme::Rom4KSc
        | Scheme::F8Sc
        | Scheme::F6Sc
        | Scheme::F4Sc
        | Scheme::EfSc
        | Scheme::DfSc
        | Scheme::BfSc => (128, 0),
        Scheme::Fa | Scheme::Fa2 => (256, 0),
        Scheme::Ar => (supercharger::RAM_LEN, 0),
        Scheme::Wd | Scheme::WdSw => (64, 0),
        Scheme::S4A50 | Scheme::CdfJPlus => (32 * 1024, 0),
        Scheme::Cv => (1024, 0),
        Scheme::E7 | Scheme::Cm => (2048, 0),
        Scheme::DpcPlus | Scheme::Cdf | Scheme::CdfJ => (8 * 1024, 0),
        Scheme::ThreeE => (32 * 1024, 32),
        // One plus the byte six bytes from the end, 1 KiB per bank.
        Scheme::ThreeEx => {
            let banks = u16::from(rom[rom.len() - 6]) + 1;
            (usize::from(banks) * 1024, banks)
        }
        Scheme::ThreeEPlus => (usize::from(PLUS_RAM_BANKS) * 512, PLUS_RAM_BANKS),
        _ => (0, 0),
    }
}

fn slice_of(image: &[u8], game: u8, slice: usize) -> Box<[u8]> {
    image[usize::from(game) * slice..][..slice].into()
}

/// First bank of the linear schemes whose boot bank is not zero.
const fn boot_bank(scheme: Scheme) -> u8 {
    match scheme {
        Scheme::Fa => 2,
        _ => 15,
    }
}

fn select_bank(byte: u8, count: u16) -> u8 {
    // The remainder cannot exceed the byte supplied by the bus.
    (u16::from(byte) % count).to_le_bytes()[0]
}

enum Port {
    Read(usize),
    Write(usize),
    /// One port for reads and writes; the flag says whether writes land.
    Both(usize, bool),
}

fn split(address: u16, size: usize, base: usize) -> Port {
    let addr = usize::from(address);
    let offset = base + (addr & (size - 1));
    if addr & size == 0 {
        Port::Write(offset)
    } else {
        Port::Read(offset)
    }
}

fn plus_window(slot: usize, sel: u16) -> BankWindow {
    let start = 0x1000 + u16::try_from(slot).expect("3E+ segment") * 1024;
    let bank = sel.to_le_bytes()[0];
    if sel & RAM_SEGMENT == 0 {
        rom_window(start, start + 1023, bank)
    } else {
        ram_window(start, start + 1023, bank)
    }
}

const fn rom_window(start: u16, end: u16, bank: u8) -> BankWindow {
    BankWindow {
        start,
        end,
        bank: Bank::Rom(bank),
    }
}

const fn ram_window(start: u16, end: u16, bank: u8) -> BankWindow {
    BankWindow {
        start,
        end,
        bank: Bank::Ram(bank),
    }
}

// No `#[inline]` hints on the bus path: release builds use fat LTO, which inlines across
// the crate boundary on its own. Hints here moved the mapper helpers out of `read`/`data`
// and cost 0.4% host instructions per field (measured on PR #1155).
impl Cartridge for Mapper {
    fn address(&mut self, cycle: Proposal) {
        if self.scheme == Scheme::Ar {
            self.ar_address(cycle);
            return;
        }
        if self.arm.is_some() {
            self.arm_address(cycle);
            return;
        }
        self.tier2_address(cycle);
        let addr = cycle.pin_address;
        let bank = match (self.scheme, addr) {
            (Scheme::Fa2, _) if self.fa2_bank(addr).is_some() => self.fa2_bank(addr).unwrap_or(0),
            (Scheme::F8 | Scheme::F8Sc | Scheme::Dpc | Scheme::Fa, 0x1ff8..=0x1ffa)
                if addr != 0x1ffa || self.scheme == Scheme::Fa =>
            {
                addr - 0x1ff8
            }
            (Scheme::F6 | Scheme::F6Sc, 0x1ff6..=0x1ff9) => addr - 0x1ff6,
            (Scheme::F4 | Scheme::F4Sc, 0x1ff4..=0x1ffb) => addr - 0x1ff4,
            (Scheme::E0, 0x1fe0..=0x1ff7) => {
                self.select_rom(cycle, usize::from((addr - 0x1fe0) >> 3), (addr & 7) as u8);
                return;
            }
            (Scheme::E7, 0x1fe0..=0x1fe7) => match (self.bank_count(), addr & 7) {
                (4, 0..=3) => return,
                (4, index) => index - 4,
                (6, 0..=1) => addr & 1,
                (6, index) => index - 2,
                (_, index) => index,
            },
            (Scheme::E7, 0x1fe8..=0x1feb) => {
                self.latches.high_ram = (addr & 3) as u8;
                self.log(cycle, ram_window(0x1800, 0x19ff, 1 + self.latches.high_ram));
                return;
            }
            (Scheme::Ua | Scheme::UaSw, _) => {
                let bank = match addr & 0x1260 {
                    0x0220 => 0,
                    0x0240 => 1,
                    _ => return,
                };
                bank ^ u16::from(self.scheme == Scheme::UaSw)
            }
            (Scheme::S0840, _) => match addr & 0x1840 {
                0x0800 => 0,
                0x0840 => 1,
                _ => return,
            },
            (Scheme::Ef | Scheme::EfSc, 0x1fe0..=0x1fef) => addr - 0x1fe0,
            (Scheme::Df | Scheme::DfSc, 0x1fc0..=0x1fdf) => addr - 0x1fc0,
            (Scheme::Bf | Scheme::BfSc, 0x1f80..=0x1fbf) => addr - 0x1f80,
            (Scheme::F0, 0x1ff0) => (u16::from(self.latches.rom[0]) + 1) & 15,
            (Scheme::Fc, 0x1ffc) if cycle.direction == Direction::Read => {
                self.latches.staged % self.bank_count()
            }
            (Scheme::Mdm, _) if addr & 0x1c00 == 0x0800 => {
                if self.latches.flags & FLAG != 0 {
                    return;
                }
                // A selection of 128–255 locks out every later selection.
                self.latches.flags |= u8::from(addr & 0x80 != 0) * FLAG;
                (addr & 0xff) % self.bank_count()
            }
            (Scheme::Sb, _) if addr & 0x1800 == 0x0800 => addr & (self.bank_count() - 1),
            (Scheme::X07, _) if addr & 0x180f == 0x080d => (addr >> 4) & 15,
            (Scheme::X07, _) if addr & 0x1880 == 0 && matches!(self.latches.rom[0], 14 | 15) => {
                14 + ((addr >> 6) & 1)
            }
            _ => return,
        };
        self.select_rom(cycle, 0, bank.to_le_bytes()[0]);
    }

    fn clock(&mut self, at: u64, ticks_per_second: u64) {
        if matches!(self.scheme, Scheme::Dpc | Scheme::Ar) {
            self.dpc_time(at, ticks_per_second);
        } else if self.arm.is_some() {
            self.arm_time(at, ticks_per_second);
        }
    }

    fn read(&mut self, address: u16, residue: u8) -> u8 {
        if self.arm.is_some() {
            return self.arm_read(address, residue);
        }
        if self.scheme == Scheme::Dpc {
            return self.dpc_read(address, residue);
        }
        self.peek(address, residue)
    }

    #[allow(clippy::inline_always)] // Per-cycle ROM read, shared by the bus transfer and the side-effect-free peek.
    #[inline(always)]
    fn peek(&self, address: u16, residue: u8) -> u8 {
        if address & 0x1000 == 0 {
            return residue;
        }
        if self.scheme == Scheme::Ar {
            return self.ar_value(address, residue);
        }
        if self.arm.is_some() {
            return self.arm_peek(address, residue);
        }
        if self.scheme == Scheme::Dpc {
            return self.dpc_value(address, residue);
        }
        if let Some(status) = self.fa2_status(address) {
            return status;
        }
        match self.ram_port(address) {
            Some(Port::Read(offset) | Port::Both(offset, _)) => self.ram()[offset],
            Some(Port::Write(_)) => residue,
            None => self.rom[self.rom_offset(address)],
        }
    }

    fn data(&mut self, cycle: Proposal, byte: u8) {
        if self.scheme == Scheme::Ar {
            self.ar_data(cycle);
            return;
        }
        if self.arm.is_some() {
            self.arm_data(cycle, byte);
            return;
        }
        let writing = matches!(cycle.direction, Direction::Write(_));
        match self.ram_port(cycle.pin_address) {
            Some(Port::Write(offset)) => assert!(
                self.ram
                    .as_mut()
                    .expect("decoded cartridge RAM")
                    .set(offset, byte)
            ),
            Some(Port::Both(offset, true)) if writing => assert!(
                self.ram
                    .as_mut()
                    .expect("decoded cartridge RAM")
                    .set(offset, byte)
            ),
            _ => {}
        }
        match self.scheme {
            Scheme::Fe if self.latches.fe_armed => {
                self.latches.fe_armed = false;
                // D7 and D6 gate the switch, whatever the cycle carries: a code
                // address, an opcode or data.
                if byte & 0xc0 == 0xc0 {
                    self.select_rom(cycle, 0, u8::from(byte & 0x20 == 0));
                }
            }
            Scheme::Fe => self.latches.fe_armed = cycle.pin_address == 0x01fe,
            Scheme::ThreeF
                if cycle.pin_address <= 0x003f
                    && matches!(cycle.direction, Direction::Write(_)) =>
            {
                self.select_rom(cycle, 0, select_bank(byte, self.bank_count()));
            }
            Scheme::ThreeE | Scheme::ThreeEx | Scheme::ThreeEPlus
                if matches!(cycle.pin_address, 0x003e | 0x003f)
                    && matches!(cycle.direction, Direction::Write(_)) =>
            {
                self.command_3e(cycle, byte);
            }
            Scheme::Fc if matches!(cycle.direction, Direction::Write(_)) => {
                self.stage_fc(cycle.pin_address, byte);
            }
            Scheme::Cm => self.cm_data(cycle, byte),
            Scheme::Dpc => self.dpc_write(cycle, byte),
            Scheme::S4A50 => self.s4a50_data(cycle, byte),
            _ => {}
        }
    }

    fn banks(&self) -> [Option<BankWindow>; 4] {
        if self.scheme == Scheme::Ar {
            return self.ar_banks();
        }
        let mut windows = [None; 4];
        let mut slots = windows.iter_mut();
        let mut visit = |window| *slots.next().expect("mapper window capacity") = Some(window);
        let start = self.linear_rom_start();
        let low = self.latches.rom[0];
        let last = self.last_bank();
        if self.arm_banks(&mut visit) || self.tier2_banks(&mut visit) {
            return windows;
        }
        match self.scheme {
            Scheme::E0 => {
                for (i, bank) in self.latches.rom.into_iter().chain([7]).enumerate() {
                    let base = 0x1000 + u16::try_from(i).expect("E0 slot") * 1024;
                    visit(rom_window(base, base + 1023, bank));
                }
            }
            Scheme::E7 => {
                visit(if low == last {
                    ram_window(0x1000, 0x17ff, 0)
                } else {
                    rom_window(0x1000, 0x17ff, low)
                });
                visit(ram_window(0x1800, 0x19ff, 1 + self.latches.high_ram));
                visit(rom_window(0x1a00, 0x1fff, last));
            }
            Scheme::ThreeF => {
                visit(rom_window(0x1000, 0x17ff, low));
                visit(rom_window(0x1800, 0x1fff, last));
            }
            Scheme::ThreeE | Scheme::ThreeEx => {
                visit(if self.latches.flags & FLAG != 0 {
                    ram_window(0x1000, 0x17ff, self.latches.seg[0].to_le_bytes()[0])
                } else {
                    rom_window(0x1000, 0x17ff, low)
                });
                visit(rom_window(0x1800, 0x1fff, last));
            }
            Scheme::ThreeEPlus => {
                for (i, sel) in self.latches.seg.into_iter().enumerate() {
                    visit(plus_window(i, sel));
                }
            }
            Scheme::Cv => {
                visit(ram_window(0x1000, 0x17ff, 0));
                visit(rom_window(0x1800, 0x1fff, 0));
            }
            // The chip's registers take $1000–107F.
            Scheme::Dpc => visit(rom_window(0x1080, 0x1fff, low)),
            _ => {
                if start > 0x1000 {
                    visit(ram_window(0x1000, start - 1, 0));
                }
                visit(rom_window(start, 0x1fff, low));
            }
        }
        windows
    }

    fn ram(&self) -> &[u8] {
        self.ram.as_ref().map_or(&[], MemBlock::bytes)
    }

    fn hotspots(&self) -> Option<&VecDeque<Hotspot>> {
        self.hotspots.as_ref()
    }

    fn drive(&self) -> Option<u8> {
        Some(self.drive_or)
    }
}
