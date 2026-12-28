// SPDX-License-Identifier: MPL-2.0
//! # Expansion Module #1, the 2600 adapter
//!
//! ## Overview
//!
//! A second board enters through the expansion connector. It has a 6507,
//! a RIOT, a TIA-compatible part, its own cartridge edge, two controller
//! jacks and panel switches \[1] (`single-source`). The RF modulator takes
//! both picture and sound from the selected board \[2] (`official`).
//!
//! ## Register and port map
//!
//! No Z80 address or I/O port selects a guest register. On the module's
//! 13-bit bus A12 selects the cartridge, otherwise A7 selects RIOT over TIA
//! and A9 separates RIOT registers from RAM \[3]. SWCHA ($0280) reads the
//! left and right sticks in the high and low nibbles. INPT4/5 ($0C/$0D)
//! read fire on bit 7. SWCHB ($0282) has active-low Game Reset and Select
//! on bits 0 and 1, colour on bit 3 and left/right difficulty A on 6/7 \[4].
//!
//! ## Behaviour and quirks
//!
//! 1. The switch is fixed at power-on \[5]. Only the module has a scheduler.
//!    The console retains its cold Z80, RAM, VDP and PSG. Its firmware is
//!    fitted and identified as usual but never fetched. There is no host
//!    picture, sound mix, interrupt or controller polling to interleave.
//! 2. Use the matching 2600 NTSC or PAL clock, detector, raster and PCM
//!    grid \[3]. A PAL program can deliver 312 lines even though the console
//!    VDP would produce 313. The program supplies VSYNC.
//! 3. A hand controller plugged into a module jack grounds directions on
//!    pins 1–4 and left fire on pin 6 \[4,6]. There is no keypad select.
//!    Game Reset changes a pin. Only a power cycle restarts the processor.
//! 4. The connector is occupied exclusively. The immutable host and path
//!    enter the module identity. All mutable state belongs to the running
//!    board, whose paths are local to the unit, including pending inputs.
//!
//! ## Known unknowns
//!
//! U-4013 covers the host reset line and oscillator. U-4016 covers the
//! jack wiring, regional pairing and differences from Atari silicon.
//!
//! ## References
//!
//! 1. `docs/research/coleco/README.md:230-239,412-413`, adapter inventory.
//! 2. Coleco Industries, *`ColecoVision` Technical Manual*, III, RF Modulator.
//! 3. `crates/top-core/src/a2600/mod.rs:19-53`, ADR-0020, clocks and fields.
//! 4. `crates/top-a2600/src/io.rs:18-38,228-239` (Atari pin consensus),
//!    `crates/top-core/src/a2600/ext.rs:80-86` (switches).
//! 5. `docs/research/coleco/plan.md:40`, D9 (scheduling policy).
//! 6. `crates/top-coleco/src/controller.rs:10-27` (hand controller).

use alloc::boxed::Box;
use core::{fmt, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_core::{
    System,
    a2600::{self, A2600, CartridgeHost},
};

use crate::{
    Board, Cartridge, Config, Expansion, Firmware, LaunchError, Machine, Parameters, VideoStandard,
};

/// ADR-0045 §3, second unit of expansion connector 5.
pub const PATH: [u8; 4] = [5, 2, 0, 0];

/// The module profile paired with this console (U-4013, U-4016).
#[must_use]
pub const fn standard(video: VideoStandard) -> a2600::VideoStandard {
    match video {
        VideoStandard::Ntsc => a2600::VideoStandard::Ntsc,
        VideoStandard::Pal => a2600::VideoStandard::Pal,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    NotFitted,
    Host(LaunchError),
    Region,
    UnsupportedEquipment,
    Cartridge(a2600::PowerOnError),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFitted => out.write_str("Expansion Module #1 is not fitted"),
            Self::Host(error) => error.fmt(out),
            Self::Region => out.write_str("module and console video standards disagree"),
            Self::UnsupportedEquipment => {
                out.write_str("unsupported Expansion Module #1 equipment")
            }
            Self::Cartridge(error) => error.fmt(out),
        }
    }
}

impl core::error::Error for Error {}

/// The switched assembly. The console has no mutable access after power-on.
pub struct ExpansionModule1 {
    host: Box<Machine>,
    unit: System<A2600>,
}

impl ExpansionModule1 {
    /// Fit a cartridge in the adapter. The console cartridge socket is empty.
    ///
    /// # Errors
    /// Requires the selected connector, console firmware, a matching regional
    /// board and a valid cartridge. Tape, persistent jack memory and fast
    /// loader profiles have no launch or storage path here.
    pub fn power_on(
        config: Config,
        firmware: Option<Firmware>,
        module: a2600::Config,
        image: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, Error> {
        if config.expansion != Expansion::Module1 {
            return Err(Error::NotFitted);
        }
        if module.standard != standard(config.profile.video()) {
            return Err(Error::Region);
        }
        if module.has_eeprom_slot()
            || module.scheme == a2600::Scheme::Ar
            || module.fast_tape_load
            || module.elf_fast
        {
            return Err(Error::UnsupportedEquipment);
        }
        let params = Parameters::new(config, firmware.as_deref(), &Cartridge::Empty);
        let board = Board::assemble(config, firmware, Cartridge::Empty).map_err(Error::Host)?;
        let host = Box::new(Machine::from_board(params, board));
        let mut hash = Sha256::new();
        hash.update(b"CLCO Expansion Module #1 v1");
        hash.update(PATH);
        // The adapter uses the original cold host identity. Its Atari
        // output never traverses the console PSG projection.
        hash.update(host.params.fingerprint_for(2));
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        let rom = host.params.firmware();
        let identity = CartridgeHost {
            fingerprint,
            firmware_hash: rom.hash,
            firmware_len: rom.len,
        };
        let unit =
            A2600::power_on_hosted(module, image, identity, instance).map_err(Error::Cartridge)?;
        Ok(Self { host, unit })
    }

    /// Hand both boards to the session. Only the unit can advance.
    #[must_use]
    pub fn into_parts(self) -> (Box<Machine>, System<A2600>) {
        (self.host, self.unit)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use top_coleco::memory::FIRMWARE_LEN;

    use super::*;
    use crate::{Coleco, PowerOnError};

    #[test]
    fn em1_requires_a_fitted_pair_and_exclusive_connector() {
        let config = Config {
            expansion: Expansion::Module1,
            ..Config::default()
        };
        let firmware = || Some(Firmware::from(vec![0; FIRMWARE_LEN]));
        let boot = |config, firmware, module| {
            ExpansionModule1::power_on(
                config,
                firmware,
                module,
                vec![0; 4096].into(),
                NonZeroU64::MIN,
            )
            .err()
        };
        let module = a2600::Config::default();
        for expansion in [Expansion::None, Expansion::SuperGameModule] {
            assert_eq!(
                boot(
                    Config {
                        expansion,
                        ..config
                    },
                    firmware(),
                    module
                ),
                Some(Error::NotFitted)
            );
        }
        assert!(matches!(
            Coleco::power_on(config, firmware(), Cartridge::Empty, NonZeroU64::MIN),
            Err(PowerOnError::Launch(LaunchError::MissingExpansionUnit))
        ));
        assert!(matches!(
            boot(config, None, module),
            Some(Error::Host(LaunchError::MissingFirmware { .. }))
        ));
        assert!(matches!(
            boot(config, Some(vec![0; 32].into()), module),
            Some(Error::Host(LaunchError::WrongFirmwareSize { .. }))
        ));
        let pal = a2600::Config {
            standard: a2600::VideoStandard::Pal,
            ..module
        };
        assert_eq!(boot(config, firmware(), pal), Some(Error::Region));
        for other in [
            a2600::Config {
                eeprom_slot: true,
                ..module
            },
            a2600::Config {
                fast_tape_load: true,
                ..module
            },
            a2600::Config {
                scheme: a2600::Scheme::Ar,
                ..module
            },
            a2600::Config {
                elf_fast: true,
                ..module
            },
        ] {
            assert_eq!(
                boot(config, firmware(), other),
                Some(Error::UnsupportedEquipment)
            );
        }
        for jack in [a2600::Controller::SaveKey, a2600::Controller::AtariVox] {
            let mut other = module;
            other.controllers[1] = jack;
            assert_eq!(
                boot(config, firmware(), other),
                Some(Error::UnsupportedEquipment)
            );
        }
    }
}
