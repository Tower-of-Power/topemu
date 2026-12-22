// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit board memory decode, ROM overlays and fitted DRAM.
//!
//! The hardware page at $D000–D7FF remains selected with the OS off.
//! Cartridge selects take precedence over BASIC and the XEGS game at
//! $8000–BFFF. Self-test at $5000–57FF overrides either RAM view. CPU
//! writes under selected ROM never reach DRAM. The banked window at
//! $4000–7FFF, and the overlays it suppresses, follow the tables in
//! [`crate::expansion`]. See ADR-0039 §2 and the board address/PORTB
//! tables in `top-core/src/a8/mod.rs`.

extern crate alloc;

use alloc::sync::Arc;
use top_cart::a8::{Claims, Driven, Select};
use top_state::{MemBlock, MemClass, MemId, file::PowerOn};

use crate::{
    pia_wiring,
    profile::{BoardProfile, Boot, FirmwareRole, LaunchError},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusMaster {
    Cpu,
    Antic,
}

/// Page select and mirrored chip register. The PIA index is native RS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Io {
    Gtia(u8),
    Pokey(u8),
    Pia(u8),
    Antic(u8),
    Expansion,
}

/// Physical select for the strobe. It has the same decode on a read and
/// a write. Read drive and write acceptance are properties of the device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Ram(usize),
    ExtendedRam { bank: u8, offset: u16 },
    Os(u16),
    SelfTest(u16),
    Basic(u16),
    Game(u16),
    Cartridge(Select),
    Io(Io),
    Unmapped,
}

/// Firmware slices already resolved by content identity. The XEGS
/// combined ROM is normalized to these slices before reaching the board.
#[derive(Clone, Debug, Default)]
pub struct RomImages {
    pub os: Option<Arc<[u8]>>,
    pub basic: Option<Arc<[u8]>>,
    pub game: Option<Arc<[u8]>>,
}

impl RomImages {
    fn validate(&self, profile: BoardProfile, boot: Boot) -> Result<(), LaunchError> {
        let sockets = [
            (
                FirmwareRole::Os,
                &self.os,
                true,
                true,
                if profile.has_mmu() { 0x4000 } else { 0x2800 },
            ),
            (
                FirmwareRole::Basic,
                &self.basic,
                profile.has_mmu(),
                boot == Boot::Basic,
                0x2000,
            ),
            (
                FirmwareRole::Game,
                &self.game,
                profile.has_game_rom(),
                boot == Boot::Game,
                0x2000,
            ),
        ];
        for (role, image, fitted, required, expected) in sockets {
            if !fitted && (required || image.is_some()) {
                return Err(LaunchError::IncompatibleFirmware {
                    model: profile.model(),
                    role,
                });
            }
            if let Some(image) = image {
                if image.len() != expected {
                    return Err(LaunchError::WrongFirmwareSize {
                        role,
                        actual: image.len(),
                        expected,
                    });
                }
            } else if required {
                return Err(LaunchError::MissingFirmware { role });
            }
        }
        Ok(())
    }
}

const WINDOW_SIZE: usize = 0x4000;
const WARM_START_FIRST: usize = 0x033d;

/// Motherboard memory sockets and fitted writable storage.
pub struct Mmu {
    profile: BoardProfile,
    rom: RomImages,
    ram: MemBlock,
}

impl Mmu {
    /// Validate resolved firmware and initialize DRAM from the durable seed.
    ///
    /// # Errors
    ///
    /// Refuses missing, wrong-size and physically incompatible firmware.
    pub fn new(
        profile: BoardProfile,
        boot: Boot,
        rom: RomImages,
        power: PowerOn,
        ram_id: MemId,
    ) -> Result<Self, LaunchError> {
        rom.validate(profile, boot)?;
        let mut ram = MemBlock::new(
            ram_id,
            MemClass::Volatile,
            usize::from(profile.ram_kib()) * 1024,
        );
        for offset in 0..ram.len() {
            let byte = if profile.has_mmu() && offset == WARM_START_FIRST {
                0
            } else {
                power.byte(ram_id.path, 0, u16::from(ram_id.key), offset as u64)
            };
            let written = ram.set(offset, byte);
            debug_assert!(written);
        }
        Ok(Self { profile, rom, ram })
    }

    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    pub(crate) const fn has_game_image(&self) -> bool {
        self.rom.game.is_some()
    }

    /// Fitted writable block for the state visitor.
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    /// Decode from already published PORTB and cartridge claims.
    #[must_use]
    pub fn decode(&self, master: BusMaster, address: u16, portb: u8, claims: Claims) -> Region {
        let xl = self.profile.has_mmu();
        let os = !xl || portb & 1 != 0;
        // ROM suppression comes from either master's window, before any
        // overlay is chosen.
        let window = self.profile.bank_scheme().map(|s| s.resolve(portb));
        let basic_selected = xl && portb & 2 == 0 && !window.is_some_and(|w| w.basic_suppressed);
        let self_test_selected =
            xl && os && portb & 0x80 == 0 && !window.is_some_and(|w| w.self_test_suppressed);
        let game_selected = self.profile.has_game_rom() && !basic_selected && portb & 0x40 == 0;
        match address {
            0xd000..=0xd0ff => Region::Io(Io::Gtia((address & 0x1f) as u8)),
            0xd100..=0xd1ff | 0xd600..=0xd7ff => Region::Io(Io::Expansion),
            0xd200..=0xd2ff => Region::Io(Io::Pokey((address & 0x0f) as u8)),
            0xd300..=0xd3ff => Region::Io(Io::Pia(pia_wiring::register(address))),
            0xd400..=0xd4ff => Region::Io(Io::Antic((address & 0x0f) as u8)),
            0xd500..=0xd5ff => Region::Cartridge(Select::Control),
            0x8000..=0x9fff if claims.rd4 => Region::Cartridge(Select::Lower),
            0xa000..=0xbfff if claims.rd5 => Region::Cartridge(Select::Upper),
            0xa000..=0xbfff if basic_selected && self.rom.basic.is_some() => {
                Region::Basic(address - 0xa000)
            }
            0xa000..=0xbfff if game_selected && self.rom.game.is_some() => {
                Region::Game(address - 0xa000)
            }
            0xc000..=0xcfff if xl && os => Region::Os(address - 0xc000),
            0xd800..=0xffff if os => Region::Os(address - if xl { 0xc000 } else { 0xd800 }),
            0x5000..=0x57ff if self_test_selected => Region::SelfTest(address - 0x4000),
            0x4000..=0x7fff => match window {
                Some(window)
                    if match master {
                        BusMaster::Cpu => window.cpu,
                        BusMaster::Antic => window.antic,
                    } =>
                {
                    Region::ExtendedRam {
                        bank: window.bank,
                        offset: address - 0x4000,
                    }
                }
                _ => self.base_ram(address),
            },
            _ => self.base_ram(address),
        }
    }

    fn base_ram(&self, address: u16) -> Region {
        let offset = usize::from(address);
        if offset < self.profile.base_ram_bytes() {
            Region::Ram(offset)
        } else {
            Region::Unmapped
        }
    }

    fn ram_offset(&self, region: Region) -> Option<usize> {
        match region {
            Region::Ram(offset) => Some(offset),
            Region::ExtendedRam { bank, offset } => Some(
                self.profile.base_ram_bytes()
                    + usize::from(bank) * WINDOW_SIZE
                    + usize::from(offset),
            ),
            _ => None,
        }
    }

    /// Read a decoded motherboard memory select without side effects.
    /// Other regions contribute no data from the memory sockets.
    #[must_use]
    pub fn peek(&self, region: Region) -> Driven {
        let value = match region {
            Region::Os(offset) | Region::SelfTest(offset) => {
                rom_byte(self.rom.os.as_deref(), offset)
            }
            Region::Basic(offset) => rom_byte(self.rom.basic.as_deref(), offset),
            Region::Game(offset) => rom_byte(self.rom.game.as_deref(), offset),
            _ => self
                .ram_offset(region)
                .and_then(|offset| self.ram.get(offset)),
        };
        value.map_or(Driven::OPEN, Driven::byte)
    }

    /// Write only through a decoded RAM select.
    pub(crate) fn write(&mut self, region: Region, value: u8) {
        if let Some(offset) = self.ram_offset(region) {
            let written = self.ram.set(offset, value);
            debug_assert!(written);
        }
    }
}

fn rom_byte(image: Option<&[u8]>, offset: u16) -> Option<u8> {
    image?.get(usize::from(offset)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expansion::Expansion;
    use crate::pia_wiring;
    use crate::profile::{Model, VideoStandard};
    use alloc::vec;

    fn expected_ram(kib: u16, address: u16) -> Region {
        let offset = usize::from(address);
        if offset < usize::from(kib) * 1024 {
            Region::Ram(offset)
        } else {
            Region::Unmapped
        }
    }

    #[test]
    fn stock_bank_matrix_for_every_portb_byte_and_both_masters() {
        let profiles = [
            (Model::Atari400, 16, false, false, false),
            (Model::Atari800, 48, false, false, false),
            (Model::Atari600Xl, 16, true, false, false),
            (Model::Atari800Xl, 64, true, false, false),
            (Model::Atari65Xe, 64, true, false, false),
            (Model::Atari800Xe, 64, true, false, false),
            (Model::Atari130Xe, 64, true, true, false),
            (Model::Xegs, 64, true, false, true),
        ];
        for stock @ (model, kib, xl, extended, xegs) in profiles {
            let profile = BoardProfile::new(model, VideoStandard::Ntsc, None).unwrap();
            assert_eq!(profile.ram_kib(), if extended { 128 } else { kib });
            let rom = RomImages {
                os: Some(vec![0x11; if xl { 0x4000 } else { 0x2800 }].into()),
                basic: xl.then(|| vec![0x22; 0x2000].into()),
                game: xegs.then(|| vec![0x33; 0x2000].into()),
            };
            let mmu = Mmu::new(
                profile,
                Boot::BasicOff,
                rom,
                PowerOn::default(),
                MemId {
                    path: [1, 0, 0, 0],
                    key: 1,
                },
            )
            .unwrap();

            for portb in 0..=u8::MAX {
                for (master, enable) in [(BusMaster::Cpu, 0x10), (BusMaster::Antic, 0x20)] {
                    for rd4 in [false, true] {
                        for rd5 in [false, true] {
                            check_map(&mmu, stock, portb, master, enable, Claims { rd4, rd5 });
                        }
                    }
                }
            }
        }
    }

    fn check_map(
        mmu: &Mmu,
        (model, kib, xl, extended, xegs): (Model, u16, bool, bool, bool),
        portb: u8,
        master: BusMaster,
        enable: u8,
        claims: Claims,
    ) {
        let os = !xl || portb & 1 == 1;
        let self_test = xl && os && portb < 0x80;
        let basic = xl && portb & 2 == 0;
        let game = xegs && !basic && portb & 0x40 == 0;
        let bank = [3, 2, 1, 0][usize::from(portb / 4 % 4)];
        let check = |address, expected| {
            assert_eq!(
                mmu.decode(master, address, portb, claims),
                expected,
                "{model:?} {master:?} PB={portb:02x} {claims:?} address={address:04x}"
            );
        };

        for address in [0x0000, 0x3fff] {
            check(address, Region::Ram(usize::from(address)));
        }
        for address in [0x4000, 0x4fff, 0x5000, 0x57ff, 0x5800, 0x7fff] {
            let expected = if self_test && (0x5000..=0x57ff).contains(&address) {
                Region::SelfTest(0x1000 + (address & 0x07ff))
            } else if extended && portb & enable == 0 {
                Region::ExtendedRam {
                    bank,
                    offset: address & 0x3fff,
                }
            } else {
                expected_ram(kib, address)
            };
            check(address, expected);
        }
        for address in [0x8000, 0x9fff] {
            check(
                address,
                if claims.rd4 {
                    Region::Cartridge(Select::Lower)
                } else {
                    expected_ram(kib, address)
                },
            );
        }
        for address in [0xa000, 0xbfff] {
            let expected = if claims.rd5 {
                Region::Cartridge(Select::Upper)
            } else if basic {
                Region::Basic(address & 0x1fff)
            } else if game {
                Region::Game(address & 0x1fff)
            } else {
                expected_ram(kib, address)
            };
            check(address, expected);
        }
        for address in [0xc000, 0xcfff] {
            check(
                address,
                if xl && os {
                    Region::Os(address & 0x0fff)
                } else {
                    expected_ram(kib, address)
                },
            );
        }
        for address in [0xd800, 0xfffc, 0xffff] {
            let offset = address & 0x3fff;
            check(
                address,
                if os {
                    Region::Os(if xl { offset } else { offset - 0x1800 })
                } else {
                    expected_ram(kib, address)
                },
            );
        }
        check_io(check);
    }

    fn check_io(check: impl Fn(u16, Region)) {
        for (address, region) in [
            (0xd0ff, Region::Io(Io::Gtia(31))),
            (0xd100, Region::Io(Io::Expansion)),
            (0xd2fe, Region::Io(Io::Pokey(14))),
            (0xd3fd, Region::Io(Io::Pia(2))),
            (0xd3fe, Region::Io(Io::Pia(1))),
            (0xd4ff, Region::Io(Io::Antic(15))),
            (0xd500, Region::Cartridge(Select::Control)),
            (0xd5ff, Region::Cartridge(Select::Control)),
            (0xd600, Region::Io(Io::Expansion)),
            (0xd7ff, Region::Io(Io::Expansion)),
        ] {
            check(address, region);
        }
    }

    #[test]
    fn fitted_ram_and_seed_are_independent_of_firmware() {
        let early = BoardProfile::new(Model::Atari800, VideoStandard::Pal, Some(24)).unwrap();
        let xl = BoardProfile::default();
        let id = MemId {
            path: [7, 0, 0, 0],
            key: 1,
        };
        let build = |profile: BoardProfile, power| {
            let rom = RomImages {
                os: Some(vec![0xff; if profile.has_mmu() { 0x4000 } else { 0x2800 }].into()),
                ..RomImages::default()
            };
            Mmu::new(profile, Boot::BasicOff, rom, power, id).unwrap()
        };
        let mmu = build(early, PowerOn::default());
        let claims = Claims::default();
        assert_eq!(mmu.ram().len(), 24 * 1024);
        assert_eq!(
            mmu.decode(BusMaster::Cpu, 0x5fff, 0, claims),
            Region::Ram(0x5fff)
        );
        assert_eq!(
            mmu.decode(BusMaster::Antic, 0x6000, 0, claims),
            Region::Unmapped
        );
        let same_a = build(xl, PowerOn::default());
        let same_b = build(xl, PowerOn::default());
        let other = build(
            xl,
            PowerOn {
                seed: 1,
                ..PowerOn::default()
            },
        );
        assert_eq!(same_a.ram().bytes(), same_b.ram().bytes());
        assert_ne!(same_a.ram().bytes(), other.ram().bytes());
        let ones = build(
            xl,
            PowerOn {
                profile: top_state::file::FillProfile::Ones,
                ..PowerOn::default()
            },
        );
        assert_eq!(&ones.ram().bytes()[0x033c..=0x033e], &[0xff, 0, 0xff]);
    }

    #[test]
    fn ram_and_firmware_refusals_are_typed() {
        use FirmwareRole::{Basic, Game, Os};
        assert_eq!(
            "1200XL".parse::<Model>(),
            Err(LaunchError::UnsupportedModel)
        );
        assert_eq!(
            BoardProfile::new(Model::Atari130Xe, VideoStandard::Ntsc, Some(64)),
            Err(LaunchError::InvalidRamProfile {
                model: Model::Atari130Xe,
                kib: 64
            }),
        );
        let profile = BoardProfile::default();
        let missing = RomImages::default();
        assert_eq!(
            missing.validate(profile, Boot::BasicOff),
            Err(LaunchError::MissingFirmware { role: Os })
        );
        let short = RomImages {
            os: Some(vec![0; 1].into()),
            ..RomImages::default()
        };
        assert_eq!(
            short.validate(profile, Boot::BasicOff),
            Err(LaunchError::WrongFirmwareSize {
                role: Os,
                actual: 1,
                expected: 0x4000
            })
        );
        let os_only = RomImages {
            os: Some(vec![0; 0x4000].into()),
            ..RomImages::default()
        };
        assert_eq!(
            os_only.validate(profile, Boot::Basic),
            Err(LaunchError::MissingFirmware { role: Basic })
        );
        assert_eq!(
            os_only.validate(profile, Boot::Game),
            Err(LaunchError::IncompatibleFirmware {
                model: Model::Atari800Xl,
                role: Game
            })
        );
        let xegs = BoardProfile::new(Model::Xegs, VideoStandard::Ntsc, None).unwrap();
        assert_eq!(
            os_only.validate(xegs, Boot::Game),
            Err(LaunchError::MissingFirmware { role: Game })
        );
    }

    /// Selector bits from the least significant, CPU enable, ANTIC enable,
    /// BASIC suppressed, self-test suppressed. Restated from the spec.
    type Row = (&'static [u8], u8, u8, bool, bool);

    fn row(expansion: Expansion) -> Row {
        match expansion {
            Expansion::Rambo320 => (&[2, 3, 5, 6], 4, 4, false, false),
            Expansion::Compy320 => (&[2, 3, 6, 7], 4, 5, false, true),
            Expansion::Rambo576 => (&[2, 3, 5, 6, 1], 4, 4, true, false),
            Expansion::Compy576 => (&[2, 3, 6, 7, 1], 4, 5, true, true),
            Expansion::Rambo1088 => (&[2, 3, 5, 6, 1, 7], 4, 4, true, true),
        }
    }

    const HOSTS: [Model; 5] = [
        Model::Atari800Xl,
        Model::Atari65Xe,
        Model::Atari800Xe,
        Model::Atari130Xe,
        Model::Xegs,
    ];

    fn expanded(model: Model, expansion: Expansion) -> Mmu {
        let profile = BoardProfile::new(model, VideoStandard::Ntsc, None)
            .and_then(|profile| profile.expanded(expansion))
            .unwrap();
        let rom = RomImages {
            os: Some(vec![0x11; 0x4000].into()),
            basic: Some(vec![0x22; 0x2000].into()),
            game: profile.has_game_rom().then(|| vec![0x33; 0x2000].into()),
        };
        let id = MemId {
            path: [1, 0, 0, 0],
            key: 1,
        };
        Mmu::new(profile, Boot::BasicOff, rom, PowerOn::default(), id).unwrap()
    }

    #[test]
    fn expansion_bank_matrix_for_every_portb_byte_and_both_masters() {
        for expansion in Expansion::ALL {
            for model in HOSTS {
                let mmu = expanded(model, expansion);
                for portb in 0..=u8::MAX {
                    for master in [BusMaster::Cpu, BusMaster::Antic] {
                        for claimed in [false, true] {
                            check_expanded(&mmu, expansion, portb, master, claimed);
                        }
                    }
                }
            }
        }
    }

    fn check_expanded(
        mmu: &Mmu,
        expansion: Expansion,
        portb: u8,
        master: BusMaster,
        claimed: bool,
    ) {
        let (selectors, cpu, antic, no_basic, no_self_test) = row(expansion);
        let low = |bit: u8| portb & (1 << bit) == 0;
        let extended = low(cpu) || low(antic);
        let banked = match master {
            BusMaster::Cpu => low(cpu),
            BusMaster::Antic => low(antic),
        };
        let mut bank = 0;
        for (index, &bit) in selectors.iter().enumerate() {
            bank += u8::from(low(bit)) << index;
        }
        let os = !low(0);
        let self_test = os && low(7) && !(no_self_test && extended);
        let basic = low(1) && !(no_basic && extended);
        let game = mmu.profile.has_game_rom() && !basic && low(6);
        let claims = Claims {
            rd4: claimed,
            rd5: claimed,
        };
        let check = |address: u16, expected| {
            assert_eq!(
                mmu.decode(master, address, portb, claims),
                expected,
                "{expansion:?} {:?} {master:?} PB={portb:02x} {claimed} {address:04x}",
                mmu.profile.model()
            );
        };
        for address in [0x0000, 0x3fff] {
            check(address, Region::Ram(usize::from(address)));
        }
        for address in [0x4000, 0x4fff, 0x5000, 0x57ff, 0x5800, 0x7fff] {
            check(
                address,
                if self_test && (0x5000..=0x57ff).contains(&address) {
                    Region::SelfTest(address - 0x4000)
                } else if banked {
                    Region::ExtendedRam {
                        bank,
                        offset: address - 0x4000,
                    }
                } else {
                    Region::Ram(usize::from(address))
                },
            );
        }
        for address in [0x8000, 0x9fff] {
            check(
                address,
                if claimed {
                    Region::Cartridge(Select::Lower)
                } else {
                    Region::Ram(usize::from(address))
                },
            );
        }
        for address in [0xa000, 0xbfff] {
            check(
                address,
                if claimed {
                    Region::Cartridge(Select::Upper)
                } else if basic {
                    Region::Basic(address - 0xa000)
                } else if game {
                    Region::Game(address - 0xa000)
                } else {
                    Region::Ram(usize::from(address))
                },
            );
        }
        for address in [0xc000, 0xd800, 0xffff] {
            check(
                address,
                if os {
                    Region::Os(address - 0xc000)
                } else {
                    Region::Ram(usize::from(address))
                },
            );
        }
        check_io(check);
    }

    #[test]
    fn expansion_banks_have_their_own_storage_for_both_masters() {
        for expansion in Expansion::ALL {
            let (selectors, cpu, antic, ..) = row(expansion);
            let mut mmu = expanded(Model::Atari800Xl, expansion);
            let banks = 1_u8 << selectors.len();
            assert_eq!(mmu.ram().len(), usize::from(expansion.ram_kib()) * 1024);
            assert_eq!(usize::from(banks) * 16 + 64, mmu.ram().len() / 1024);
            // Both enables low, selectors encode the bank.
            let portb = |bank: u8| {
                let mut value = !(1_u8 << cpu | 1 << antic);
                for (index, &bit) in selectors.iter().enumerate() {
                    if bank & (1 << index) != 0 {
                        value &= !(1 << bit);
                    }
                }
                value
            };
            let at = |mmu: &Mmu, master, bank, address| {
                mmu.decode(master, address, portb(bank), Claims::default())
            };
            mmu.write(Region::Ram(0x4000), 0xee);
            for bank in 0..banks {
                for address in [0x4000, 0x7fff] {
                    let region = at(&mmu, BusMaster::Cpu, bank, address);
                    mmu.write(region, bank);
                }
            }
            for bank in 0..banks {
                for master in [BusMaster::Cpu, BusMaster::Antic] {
                    for address in [0x4000, 0x7fff] {
                        let region = at(&mmu, master, bank, address);
                        assert_eq!(mmu.peek(region), Driven::byte(bank), "{expansion:?}");
                    }
                }
            }
            assert_eq!(mmu.peek(Region::Ram(0x4000)), Driven::byte(0xee));
        }
    }

    #[test]
    fn expansion_ram_extends_the_seeded_fill_of_the_stock_board() {
        let stock = {
            let rom = RomImages {
                os: Some(vec![0x11; 0x4000].into()),
                ..RomImages::default()
            };
            let id = MemId {
                path: [1, 0, 0, 0],
                key: 1,
            };
            let power = PowerOn::default();
            Mmu::new(BoardProfile::default(), Boot::BasicOff, rom, power, id).unwrap()
        };
        let big = expanded(Model::Atari800Xl, Expansion::Rambo1088);
        let (base, extra) = big.ram().bytes().split_at(0x10000);
        assert_eq!(base, stock.ram().bytes());
        // The extension is filled, not left clear or mirrored from the base.
        assert_ne!(&extra[..0x10000], base);
        assert!(extra[extra.len() - 0x4000..].iter().any(|&byte| byte != 0));
    }

    #[test]
    fn expansion_hosts_refusals_and_pull_ups() {
        for expansion in Expansion::ALL {
            for model in [Model::Atari400, Model::Atari800, Model::Atari600Xl] {
                let profile = BoardProfile::new(model, VideoStandard::Ntsc, None).unwrap();
                assert_eq!(
                    profile.expanded(expansion),
                    Err(LaunchError::InvalidRamProfile {
                        model,
                        kib: expansion.ram_kib()
                    })
                );
            }
            for model in HOSTS {
                let profile = expanded(model, expansion).profile;
                assert_eq!(profile.expansion(), Some(expansion));
                assert_eq!(profile.ram_kib(), expansion.ram_kib());
                let (selectors, cpu, antic, ..) = row(expansion);
                let mut mask = 0x83 | 1 << cpu | 1 << antic;
                if model == Model::Xegs {
                    mask |= 0x40;
                }
                for &bit in selectors {
                    mask |= 1 << bit;
                }
                assert_eq!(pia_wiring::mapping_mask(profile), mask);
            }
        }
    }
}
