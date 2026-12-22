// SPDX-License-Identifier: MPL-2.0
//! XE Game System wiring, and the trigger pins it shares with XL and XE.
//!
//! 1. The built-in game is a third ROM overlay at `$A000–BFFF`, selected by
//!    PORTB b6 while BASIC is off. Its decode is in [`crate::mmu`].
//! 2. TRIG2 reads 1 while the detachable keyboard is connected, and always
//!    on XL and XE. TRIG3 is the live RD5 level on all three families.
//! 3. The firmware treats Select as "the other built-in program": BASIC is
//!    the default with a keyboard and the game without one.
//! 4. A board without the game image still boots the other choices. It
//!    reports the empty socket, and RAM shows where the game would be.
//!
//! References: ADR-0039 §§3 and 5, and board notes 4, 7 and 8 in
//! `top-machine-a8/src/lib.rs`.

use core::fmt;

use crate::{
    keyboard::KeyboardConnector,
    profile::{BoardProfile, Boot},
};

/// The XEGS was launched without its built-in game image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MissingGameRom;

impl fmt::Display for MissingGameRom {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("the XEGS built-in game ROM is missing")
    }
}

/// Report an empty game socket. Booting the game itself is refused earlier,
/// as missing firmware.
#[must_use]
pub const fn missing_game_rom(profile: BoardProfile, fitted: bool) -> Option<MissingGameRom> {
    if profile.has_game_rom() && !fitted {
        Some(MissingGameRom)
    } else {
        None
    }
}

/// Levels on TRIG2 and TRIG3 of an XL, XE or XEGS board.
#[must_use]
pub const fn sense_levels(
    profile: BoardProfile,
    keyboard: KeyboardConnector,
    rd5: bool,
) -> [bool; 2] {
    [!profile.has_game_rom() || keyboard.connected(), rd5]
}

/// Whether Select is held at boot to get the requested built-in program.
#[must_use]
pub const fn select_held(boot: Boot, keyboard: KeyboardConnector) -> bool {
    matches!(boot, Boot::Game) == keyboard.connected()
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use crate::{
        board::{Board, apply_boot_inputs},
        console::ConsolePanel,
        controller::ControllerDevice,
        keyboard::KeyboardMatrix,
        mmu::{BusMaster, Region, RomImages},
        profile::{LaunchError, Model, VideoStandard},
    };
    use alloc::vec;
    use top_cart::a8::{CartEdge, Cartridge, Driven, Scheme, Slot};
    use top_pia::Samples;
    use top_state::{MemId, file::PowerOn};
    use top_time::Time;

    fn profile(model: Model) -> BoardProfile {
        BoardProfile::new(model, VideoStandard::Ntsc, None).unwrap()
    }

    fn keyboard(connected: bool) -> KeyboardConnector {
        KeyboardConnector::Detachable {
            matrix: KeyboardMatrix::default(),
            connected,
        }
    }

    fn board(boot: Boot, game: bool, primary: Slot) -> Result<Board, LaunchError> {
        Board::new(
            profile(Model::Xegs),
            boot,
            RomImages {
                os: Some(vec![0xa0; 0x4000].into()),
                basic: Some(vec![0xba; 0x2000].into()),
                game: game.then(|| vec![0x6a; 0x2000].into()),
            },
            primary,
            PowerOn::default(),
            MemId {
                path: [1, 0, 0, 0],
                key: 1,
            },
            [2, 0, 0, 0],
        )
    }

    #[test]
    fn missing_game_rom_warns_unless_the_game_was_asked_for() {
        assert_eq!(
            board(Boot::BasicOff, false, Slot::Empty).unwrap().warning(),
            Some(MissingGameRom)
        );
        assert_eq!(
            board(Boot::Basic, true, Slot::Empty).unwrap().warning(),
            None
        );
        assert!(matches!(
            board(Boot::Game, false, Slot::Empty),
            Err(LaunchError::MissingFirmware { .. })
        ));
        assert_eq!(missing_game_rom(profile(Model::Atari800Xl), false), None);
    }

    #[test]
    fn game_overlays_the_window_under_a_cartridge() {
        let edge = CartEdge {
            time: Time::md(90),
            address: 0xa000,
        };
        for (fitted, expected) in [(true, Region::Game(0)), (false, Region::Ram(0xa000))] {
            let mut board = board(Boot::BasicOff, fitted, Slot::Empty).unwrap();
            board.write(
                CartEdge {
                    address: 0xd303,
                    ..edge
                },
                0,
                |_, _| {},
            );
            board.write(
                CartEdge {
                    address: 0xd301,
                    ..edge
                },
                0x43,
                |_, _| {},
            );
            board.write(
                CartEdge {
                    address: 0xd303,
                    ..edge
                },
                4,
                |_, _| {},
            );
            board.write(
                CartEdge {
                    address: 0xd301,
                    ..edge
                },
                0x83,
                |_, _| {},
            );
            board.publish_after_strobe();
            let before = board.state();
            let sample = board.peek(BusMaster::Cpu, edge, Samples { pa: 0xff, pb: 0xff }, |_| {
                Driven::OPEN
            });
            assert_eq!(sample.region, expected);
            assert_eq!(board.state(), before);
        }
    }

    #[test]
    fn keyboard_and_cartridge_are_sensed_on_the_trigger_pins() {
        let ports = [ControllerDevice::Empty; 4];
        let scheme = Scheme::Standard8;
        let cart = Cartridge::new(scheme, vec![0; scheme.geometry().bytes].into()).unwrap();
        for (slot, rd5) in [(Slot::Empty, false), (Slot::Mounted(cart), true)] {
            let board = board(Boot::BasicOff, true, slot).unwrap();
            for connected in [false, true] {
                assert_eq!(
                    board.trigger_levels(ports, keyboard(connected)),
                    [true, true, connected, rd5]
                );
            }
        }
        assert_eq!(
            sense_levels(profile(Model::Atari800Xl), keyboard(false), false),
            [true, false]
        );
    }

    #[test]
    fn select_picks_the_other_built_in_program() {
        for (boot, connected, held) in [
            (Boot::Basic, true, false),
            (Boot::Game, true, true),
            (Boot::Basic, false, true),
            (Boot::Game, false, false),
        ] {
            let mut panel = ConsolePanel::default();
            apply_boot_inputs(profile(Model::Xegs), boot, keyboard(connected), &mut panel);
            assert_eq!(panel.consol_levels() & 0b010 == 0, held, "{boot:?}");
        }
    }
}
