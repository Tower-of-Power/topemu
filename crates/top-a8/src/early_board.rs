// SPDX-License-Identifier: MPL-2.0
//! Atari 400/800 board wiring: the 800 right slot, the split I/O bus, the
//! System Reset request and the four controller jacks (ADR-0039 §§2–3, 5).
//!
//! 1. Only the 800 has a right slot. It takes cartridges wired for it. It
//!    sees the lower window and cartridge control, never the upper window.
//! 2. The left slot wins where both slots drive the bus. A control strobe
//!    reaches both.
//! 3. A System Reset press becomes an ANTIC RNMI level at the first (248,7)
//!    opening strictly after it. The button changes no other state.
//! 4. Jacks 1–4 feed POT0–7 in pairs. Boards with two jacks ground POT4–7.
//!
//! The 800 main and I/O bytes are both held in [`crate::board::BoardState`].
//! See the board notes in `top-machine-a8/src/lib.rs`. Physical sampling of
//! the reset button is unresolved (U-3302).

use top_cart::a8::{CartEdge, Claims, Driven, Select, Slot, SlotConstraint};
use top_state::pod_struct;

use crate::{
    controller::{ControllerDevice, PotDrive},
    mmu::Region,
    profile::{BoardProfile, LaunchError, Model},
};

/// The 800's lower-window cartridge connector. It stays empty on every
/// other model.
#[derive(Clone, Debug, Default)]
pub struct RightSlot(Slot);

impl RightSlot {
    /// Fit a cartridge before boot. An empty slot is accepted everywhere.
    ///
    /// # Errors
    ///
    /// Refuses a cartridge on a board without the connector, and one wired
    /// for the left slot.
    pub fn mount(profile: BoardProfile, slot: Slot) -> Result<Self, LaunchError> {
        if let Slot::Mounted(cart) = &slot {
            let required = cart.scheme().geometry().slot;
            if profile.model() != Model::Atari800 || required != SlotConstraint::Right800 {
                return Err(LaunchError::WrongConnector {
                    model: profile.model(),
                    required,
                });
            }
        }
        Ok(Self(slot))
    }

    #[must_use]
    pub const fn slot(&self) -> &Slot {
        &self.0
    }

    /// Only RD4 is wired from this connector.
    #[must_use]
    pub fn claims(&self) -> Claims {
        Claims {
            rd4: self.0.claims().rd4,
            rd5: false,
        }
    }

    pub(crate) fn read(&mut self, edge: CartEdge) -> Driven {
        if wired(edge.address) {
            self.0.read(edge)
        } else {
            Driven::OPEN
        }
    }

    pub(crate) fn write(&mut self, edge: CartEdge, value: u8) {
        if wired(edge.address) {
            self.0.write(edge, value);
        }
    }

    pub(crate) fn peek(&self, address: u16) -> Driven {
        if wired(address) {
            self.0.peek(address)
        } else {
            Driven::OPEN
        }
    }
}

const fn wired(address: u16) -> bool {
    matches!(
        Select::decode(address),
        Some((Select::Lower | Select::Control, _))
    )
}

/// Resolve both connectors' drive, with the left slot taking priority.
pub(crate) const fn arbitrate(left: Driven, right: Driven) -> Driven {
    Driven {
        value: (left.value & left.mask) | (right.value & right.mask & !left.mask),
        mask: left.mask | right.mask,
    }
}

/// Whether a transfer also travels on the 800's secondary data bus.
pub(crate) const fn on_io_bus(address: u16, region: Region) -> bool {
    matches!(region, Region::Cartridge(_))
        || matches!(address, 0xc000..=0xcfff | 0xd100..=0xd3ff | 0xd500..=0xffff)
}

/// A qualified System Reset press waiting for ANTIC's vertical blank.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RnmiRequest {
    pending: bool,
    pressed_at: u64,
}

pod_struct!(RnmiRequest {
    1 => pending: bool,
    2 => pressed_at: u64,
});

impl RnmiRequest {
    /// Queue an accepted press. Presses before delivery merge into the
    /// oldest one.
    pub const fn press(&mut self, tick: u64) {
        if !self.pending {
            self.pending = true;
            self.pressed_at = tick;
        }
    }

    #[must_use]
    pub const fn pending(self) -> bool {
        self.pending
    }

    /// Call before every (248,7) slot, with its opening tick, and pass the
    /// result to `Antic::set_rnmi`. A press is delivered once, so the call
    /// one field later releases the line.
    pub const fn level_at(&mut self, opening: u64) -> bool {
        let asserted = self.pending && self.pressed_at < opening;
        if asserted {
            *self = Self {
                pending: false,
                pressed_at: 0,
            };
        }
        asserted
    }
}

/// Board connection of one POKEY POT input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PotLine {
    /// No jack on this input: the board holds it at ground.
    Grounded,
    /// Whatever the fitted jack drives, including an open input.
    Jack(PotDrive),
}

/// Route the jacks to POT0–7. Devices passed for absent jacks are ignored.
#[must_use]
pub fn pot_lines(profile: BoardProfile, ports: [ControllerDevice; 4]) -> [PotLine; 8] {
    let fitted = profile.controller_ports();
    core::array::from_fn(|line| {
        let port = line / 2;
        if port < fitted {
            PotLine::Jack(ports[port].pot_drives()[line % 2])
        } else {
            PotLine::Grounded
        }
    })
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use crate::{
        board::Board,
        controller::{Direction, Joystick, Paddle},
        keyboard::{KeyboardConnector, KeyboardMatrix},
        mmu::{BusMaster, RomImages},
        pia_wiring,
        profile::{Boot, FirmwareRole, ResetCircuit, VideoStandard},
    };
    use alloc::vec;
    use top_cart::a8::{Cartridge, Scheme};
    use top_pia::Samples;
    use top_state::{MemId, file::PowerOn};
    use top_time::Time;

    const PINS: Samples = Samples { pa: 0xff, pb: 0xff };

    fn edge(address: u16) -> CartEdge {
        CartEdge {
            time: Time::md(90),
            address,
        }
    }

    fn cart(scheme: Scheme, fill: u8) -> Slot {
        let rom = vec![fill; scheme.geometry().bytes].into();
        Slot::Mounted(Cartridge::new(scheme, rom).unwrap())
    }

    fn profile(model: Model, kib: Option<u16>) -> BoardProfile {
        BoardProfile::new(model, VideoStandard::Pal, kib).unwrap()
    }

    fn board(model: Model, kib: Option<u16>, primary: Slot) -> Board {
        let rom = RomImages {
            os: Some(vec![0xa0; 0x2800].into()),
            ..RomImages::default()
        };
        Board::new(
            profile(model, kib),
            Boot::BasicOff,
            rom,
            primary,
            PowerOn::default(),
            MemId {
                path: [1, 0, 0, 0],
                key: 1,
            },
            [2, 0, 0, 0],
        )
        .unwrap()
    }

    fn read(board: &mut Board, address: u16) -> u8 {
        board
            .read(BusMaster::Cpu, edge(address), PINS, |io| {
                panic!("unexpected read of {io:?}")
            })
            .value
    }

    fn write(board: &mut Board, address: u16, value: u8) {
        board.write(edge(address), value, |io, _| {
            panic!("unexpected write to {io:?}")
        });
    }

    #[test]
    fn right_slot_takes_right_cartridges_on_the_800_only() {
        for scheme in [Scheme::Right4, Scheme::Right8] {
            assert!(RightSlot::mount(profile(Model::Atari800, None), cart(scheme, 0)).is_ok());
            for model in [Model::Atari400, Model::Atari800Xl, Model::Xegs] {
                assert_eq!(
                    RightSlot::mount(profile(model, None), cart(scheme, 0)).err(),
                    Some(LaunchError::WrongConnector {
                        model,
                        required: SlotConstraint::Right800,
                    })
                );
                assert!(RightSlot::mount(profile(model, None), Slot::Empty).is_ok());
            }
        }
        assert_eq!(
            board(Model::Atari800, None, Slot::Empty)
                .mount_right(cart(Scheme::Standard8, 0))
                .err(),
            Some(LaunchError::WrongConnector {
                model: Model::Atari800,
                required: SlotConstraint::Primary,
            })
        );
    }

    #[test]
    fn right_slot_maps_the_lower_window_only() {
        let mut board = board(Model::Atari800, None, Slot::Empty);
        write(&mut board, 0x8000, 0x11);
        write(&mut board, 0xa000, 0x22);
        board.mount_right(cart(Scheme::Right8, 0x5a)).unwrap();
        assert!(board.state().claims().rd4);
        assert!(!board.state().claims().rd5);
        let before = board.state();
        let peek = board.peek(BusMaster::Antic, edge(0x8000), PINS, |_| Driven::OPEN);
        assert_eq!(peek.value, 0x5a);
        assert_eq!(board.state(), before);
        assert_eq!(read(&mut board, 0x8000), 0x5a);
        assert_eq!(read(&mut board, 0xa000), 0x22);
        // The window is ROM: the RAM underneath keeps its byte.
        write(&mut board, 0x8000, 0x99);
        assert_eq!(board.ram().get(0x8000), Some(0x11));
        assert_eq!(read(&mut board, 0xd500), 0x99, "retained I/O byte");
    }

    #[test]
    fn left_slot_wins_the_lower_window() {
        let mut board = board(Model::Atari800, None, cart(Scheme::Standard16, 0xc3));
        board.mount_right(cart(Scheme::Right8, 0x5a)).unwrap();
        assert_eq!(read(&mut board, 0x8000), 0xc3);
        assert_eq!(
            arbitrate(
                Driven {
                    value: 0xf0,
                    mask: 0xf0
                },
                Driven::byte(0x0a)
            ),
            Driven::byte(0xfa)
        );
    }

    #[test]
    fn io_latch_is_separate_from_the_main_bus() {
        let mut board = board(Model::Atari800, None, Slot::Empty);
        board.mount_right(cart(Scheme::Right8, 0x5a)).unwrap();
        assert_eq!(read(&mut board, 0x9fff), 0x5a);
        write(&mut board, 0x1000, 0xa7);
        assert_eq!(board.refresh_sample(), 0xa7);
        let io = board.peek(BusMaster::Cpu, edge(0xd100), PINS, |_| Driven::OPEN);
        assert_eq!(io.value, 0x5a);
        let restored = board.state();
        write(&mut board, 0xd600, 0x01);
        board.restore_state(restored).unwrap();
        assert_eq!(read(&mut board, 0xd100), 0x5a);
    }

    #[test]
    fn early_boards_fit_contiguous_ram_and_only_an_os() {
        for (model, sizes) in [
            (Model::Atari400, &[8, 16][..]),
            (Model::Atari800, &[8, 16, 24, 32, 40, 48][..]),
        ] {
            for &kib in sizes {
                let board = board(model, Some(kib), Slot::Empty);
                let bytes = usize::from(kib) * 1024;
                assert_eq!(board.ram().len(), bytes);
                assert_eq!(board.decode(BusMaster::Cpu, 0xd800), Region::Os(0));
                let last = u16::try_from(bytes - 1).unwrap();
                assert_eq!(board.decode(BusMaster::Cpu, last), Region::Ram(bytes - 1));
                assert_eq!(board.decode(BusMaster::Cpu, last + 1), Region::Unmapped);
            }
        }
        for (boot, role) in [
            (Boot::Basic, FirmwareRole::Basic),
            (Boot::Game, FirmwareRole::Game),
        ] {
            let result = Board::new(
                profile(Model::Atari800, None),
                boot,
                RomImages {
                    os: Some(vec![0; 0x2800].into()),
                    ..RomImages::default()
                },
                Slot::Empty,
                PowerOn::default(),
                MemId {
                    path: [1, 0, 0, 0],
                    key: 1,
                },
                [2, 0, 0, 0],
            );
            assert_eq!(
                result.err(),
                Some(LaunchError::IncompatibleFirmware {
                    model: Model::Atari800,
                    role,
                })
            );
        }
    }

    #[test]
    fn four_jacks_reach_the_pia_triggers_and_pots() {
        let mut ports = [ControllerDevice::Empty; 4];
        for (port, direction) in ports.iter_mut().zip([
            Direction::Up,
            Direction::Down,
            Direction::Left,
            Direction::Right,
        ]) {
            let mut stick = Joystick::default();
            stick.set_direction(direction, true);
            stick.set_trigger(direction == Direction::Left);
            *port = ControllerDevice::Joystick(stick);
        }
        let early = profile(Model::Atari800, None);
        assert_eq!(
            pia_wiring::samples(early, ports),
            Samples { pa: 0xde, pb: 0x7b }
        );
        let board = board(Model::Atari400, None, Slot::Empty);
        assert_eq!(
            board.trigger_levels(ports, KeyboardConnector::Early(KeyboardMatrix::default())),
            [true, true, false, true]
        );

        ports[3] = ControllerDevice::Paddles(
            [Paddle {
                position: 0,
                pressed: false,
            }; 2],
        );
        let lines = pot_lines(early, ports);
        assert_eq!(lines[..6], [PotLine::Jack(PotDrive::Open); 6]);
        assert_eq!(lines[6..], [PotLine::Jack(PotDrive::Position(1 << 16)); 2]);
        let two_jacks = pot_lines(profile(Model::Atari800Xl, None), ports);
        assert_eq!(two_jacks[..4], [PotLine::Jack(PotDrive::Open); 4]);
        assert_eq!(two_jacks[4..], [PotLine::Grounded; 4]);
    }

    #[test]
    fn rnmi_waits_for_the_first_opening_after_the_press() {
        let mut request = RnmiRequest::default();
        assert!(!request.level_at(1000));
        request.press(1000);
        request.press(1500);
        assert!(!request.level_at(1000), "a press at the edge waits a field");
        let saved = request;
        assert!(request.level_at(1001));
        assert!(!request.pending());
        assert!(!request.level_at(5000), "the line releases a field later");
        assert_eq!(request, RnmiRequest::default());
        let mut restored = saved;
        assert!(restored.pending());
        assert!(restored.level_at(1001));
    }

    #[test]
    fn reset_on_an_early_board_leaves_the_board_alone() {
        let mut board = board(Model::Atari800, None, Slot::Empty);
        board.mount_right(cart(Scheme::Right4, 0x5a)).unwrap();
        let before = board.state();
        assert_eq!(board.reset_button(90), ResetCircuit::AnticRnmi);
        assert_eq!(board.state(), before);
    }
}
