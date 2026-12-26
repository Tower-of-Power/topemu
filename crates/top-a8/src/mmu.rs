// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS memory decode, ROM overlays and fitted DRAM.
//!
//! The hardware page at $D000–D7FF remains selected with the OS off.
//! Cartridge selects take precedence over BASIC and the built-in game at
//! $8000–BFFF. Self-test at $5000–57FF overrides RAM. CPU writes under
//! selected ROM leave DRAM intact. See the address and PORTB tables in
//! `top-machine-a8/src/lib.rs`.
//!
//! Proved read shortcut for `Mmu::decode` followed by `Mmu::peek`. Outside
//! the self-test, cartridge and hardware windows only PORTB bit 0 can
//! overlay RAM, and only in the two OS windows. A missing byte or any
//! excluded address leaves the full strobe to the caller.

extern crate alloc;

use alloc::sync::Arc;
use top_cart::a8::{Claims, Driven, Select};
use top_state::{MemBlock, MemClass, MemId, file::PowerOn};

use crate::{
    pia_wiring,
    profile::{Boot, FirmwareRole, LaunchError},
};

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
    Os(u16),
    SelfTest(u16),
    Basic(u16),
    Game(u16),
    Cartridge(Select),
    Io(Io),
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
    fn validate(&self, boot: Boot) -> Result<(), LaunchError> {
        let sockets = [
            (FirmwareRole::Os, &self.os, true, 0x4000),
            (
                FirmwareRole::Basic,
                &self.basic,
                boot == Boot::Basic,
                0x2000,
            ),
            (FirmwareRole::Game, &self.game, boot == Boot::Game, 0x2000),
        ];
        for (role, image, required, expected) in sockets {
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

const RAM_SIZE: usize = 0x10000;
const WARM_START_FIRST: usize = 0x033d;

/// Motherboard memory sockets and fitted writable storage.
pub struct Mmu {
    rom: RomImages,
    ram: MemBlock,
}

impl Mmu {
    /// Validate resolved firmware and initialize DRAM from the durable seed.
    ///
    /// # Errors
    ///
    /// Refuses missing or wrong-size firmware.
    pub fn new(
        boot: Boot,
        rom: RomImages,
        power: PowerOn,
        ram_id: MemId,
    ) -> Result<Self, LaunchError> {
        rom.validate(boot)?;
        let mut ram = MemBlock::new(ram_id, MemClass::Volatile, RAM_SIZE);
        for offset in 0..ram.len() {
            let byte = if offset == WARM_START_FIRST {
                0
            } else {
                power.byte(ram_id.path, 0, u16::from(ram_id.key), offset as u64)
            };
            let written = ram.set(offset, byte);
            debug_assert!(written);
        }
        Ok(Self { rom, ram })
    }

    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    pub(crate) const fn rom_images(&self) -> &RomImages {
        &self.rom
    }

    pub(crate) const fn has_game_image(&self) -> bool {
        self.rom.game.is_some()
    }

    /// Fitted writable block for the state visitor.
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    /// Decode from already published PORTB and cartridge claims. The CPU and
    /// ANTIC see the same map.
    #[must_use]
    pub fn decode(&self, address: u16, portb: u8, claims: Claims) -> Region {
        let os = portb & 1 != 0;
        let basic_selected = portb & 2 == 0;
        let self_test_selected = os && portb & 0x80 == 0;
        let game_selected = !basic_selected && portb & 0x40 == 0;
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
            0xc000..=0xcfff | 0xd800..=0xffff if os => Region::Os(address - 0xc000),
            0x5000..=0x57ff if self_test_selected => Region::SelfTest(address - 0x4000),
            _ => Region::Ram(usize::from(address)),
        }
    }

    /// Return only bytes that drive all eight lines without device effects.
    #[inline]
    pub(crate) fn direct_read(&self, address: u16, portb: u8) -> Option<u8> {
        match address {
            0xc000..=0xcfff | 0xd800..=0xffff if portb & 1 != 0 => {
                rom_byte(self.rom.os.as_deref(), address - 0xc000)
            }
            0x5000..=0x57ff | 0x8000..=0xbfff | 0xd000..=0xd7ff => None,
            _ => self.ram.get(usize::from(address)),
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
            Region::Ram(offset) => self.ram.get(offset),
            Region::Cartridge(_) | Region::Io(_) => None,
        };
        value.map_or(Driven::OPEN, Driven::byte)
    }

    /// Write only through a decoded RAM select.
    pub(crate) fn write(&mut self, region: Region, value: u8) {
        if let Region::Ram(offset) = region {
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
    use alloc::vec;

    const RAM_ID: MemId = MemId {
        path: [1, 0, 0, 0],
        key: 1,
    };

    fn build(power: PowerOn) -> Mmu {
        let rom = RomImages {
            os: Some(vec![0x11; 0x4000].into()),
            basic: Some(vec![0x22; 0x2000].into()),
            game: Some(vec![0x33; 0x2000].into()),
        };
        Mmu::new(Boot::BasicOff, rom, power, RAM_ID).unwrap()
    }

    #[test]
    fn bank_matrix_for_every_portb_byte() {
        let mmu = build(PowerOn::default());
        assert_eq!(mmu.ram().len(), RAM_SIZE);
        for portb in 0..=u8::MAX {
            for rd4 in [false, true] {
                for rd5 in [false, true] {
                    check_map(&mmu, portb, Claims { rd4, rd5 });
                }
            }
        }
    }

    fn check_map(mmu: &Mmu, portb: u8, claims: Claims) {
        let os = portb & 1 == 1;
        let self_test = os && portb < 0x80;
        let basic = portb & 2 == 0;
        let game = !basic && portb & 0x40 == 0;
        let check = |address, expected| {
            assert_eq!(
                mmu.decode(address, portb, claims),
                expected,
                "PB={portb:02x} {claims:?} address={address:04x}"
            );
        };

        for address in [0x0000, 0x3fff] {
            check(address, Region::Ram(usize::from(address)));
        }
        for address in [0x4000, 0x4fff, 0x5000, 0x57ff, 0x5800, 0x7fff] {
            let expected = if self_test && (0x5000..=0x57ff).contains(&address) {
                Region::SelfTest(0x1000 + (address & 0x07ff))
            } else {
                Region::Ram(usize::from(address))
            };
            check(address, expected);
        }
        for address in [0x8000, 0x9fff] {
            check(
                address,
                if claims.rd4 {
                    Region::Cartridge(Select::Lower)
                } else {
                    Region::Ram(usize::from(address))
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
                Region::Ram(usize::from(address))
            };
            check(address, expected);
        }
        for address in [0xc000, 0xcfff] {
            check(
                address,
                if os {
                    Region::Os(address & 0x0fff)
                } else {
                    Region::Ram(usize::from(address))
                },
            );
        }
        for address in [0xd800, 0xfffc, 0xffff] {
            let offset = address & 0x3fff;
            check(
                address,
                if os {
                    Region::Os(offset)
                } else {
                    Region::Ram(usize::from(address))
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
    fn power_on_invalidates_the_warm_start_signature() {
        let same_a = build(PowerOn::default());
        let same_b = build(PowerOn::default());
        let other = build(PowerOn {
            seed: 1,
            ..PowerOn::default()
        });
        assert_eq!(same_a.ram().bytes(), same_b.ram().bytes());
        assert_ne!(same_a.ram().bytes(), other.ram().bytes());
        let ones = build(PowerOn {
            profile: top_state::file::FillProfile::Ones,
            ..PowerOn::default()
        });
        assert_eq!(&ones.ram().bytes()[0x033c..=0x033e], &[0xff, 0, 0xff]);
    }

    #[test]
    fn ram_and_firmware_refusals_are_typed() {
        use crate::profile::{BoardProfile, Model, VideoStandard};
        use FirmwareRole::{Basic, Game, Os};
        assert_eq!("800XL".parse::<Model>(), Err(LaunchError::UnsupportedModel));
        assert_eq!(
            BoardProfile::new(Model::Xegs, VideoStandard::Ntsc, Some(128)),
            Err(LaunchError::InvalidRamProfile {
                model: Model::Xegs,
                kib: 128
            }),
        );
        let missing = RomImages::default();
        assert_eq!(
            missing.validate(Boot::BasicOff),
            Err(LaunchError::MissingFirmware { role: Os })
        );
        let short = RomImages {
            os: Some(vec![0; 1].into()),
            ..RomImages::default()
        };
        assert_eq!(
            short.validate(Boot::BasicOff),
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
            os_only.validate(Boot::Basic),
            Err(LaunchError::MissingFirmware { role: Basic })
        );
        assert_eq!(
            os_only.validate(Boot::Game),
            Err(LaunchError::MissingFirmware { role: Game })
        );
    }
}
