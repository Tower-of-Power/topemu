// SPDX-License-Identifier: MPL-2.0
//! Baseline `ProLine` pads and console switches. See the pin map in `io.rs`.

use top_state::Pod;
use top_time::{A7800Timebase, Time};

use super::{A7800, System};
use crate::SubmitError;

/// Board input accepted by the flat-cartridge configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    /// Libretro directions and the B (left) and A (right) `ProLine` buttons.
    Pad {
        port: u8,
        buttons: u16,
    },
    Switches {
        reset: bool,
        select: bool,
        left_difficulty_a: bool,
        right_difficulty_a: bool,
    },
    Pause {
        pressed: bool,
    },
}

const PAD_MASK: u16 = 0x01f1;
pub(super) const HOST_SLOTS: usize = 32;

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct InputEdge {
    #[id(1)]
    pub(super) at: u64,
    #[id(2)]
    target: u8,
    #[id(3)]
    value: u16,
}

impl InputEdge {
    pub(super) const fn valid(self) -> bool {
        self.at < u64::MAX
            && match self.target {
                0 | 1 => self.value & !PAD_MASK == 0,
                2 => self.value & !0xc3 == 0,
                3 => self.value <= 1,
                _ => false,
            }
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Ports {
    #[id(1)]
    pads: [u16; 2],
    #[id(2)]
    pub(super) switches: u8,
}

impl Ports {
    pub(super) fn cold(left_a: bool, right_a: bool) -> Self {
        Self {
            pads: [0; 2],
            switches: 0x3f | (u8::from(left_a) << 6) | (u8::from(right_a) << 7),
        }
    }

    pub(super) fn apply(&mut self, edge: InputEdge) {
        let [value, _] = edge.value.to_le_bytes();
        match edge.target {
            0 | 1 => self.pads[usize::from(edge.target)] = edge.value,
            2 => self.switches = (self.switches & !0xc3) | value,
            _ => self.switches = (self.switches & !8) | (value << 3),
        }
    }

    pub(super) const fn valid(self) -> bool {
        self.pads[0] & !PAD_MASK == 0
            && self.pads[1] & !PAD_MASK == 0
            && self.switches & 0x34 == 0x34
    }

    pub(super) fn swcha(self) -> u8 {
        let directions = self.pads.map(|p| p.to_le_bytes()[0] >> 4);
        !((directions[0] << 4) | directions[1])
    }

    pub(super) const fn analog(self, index: u8) -> bool {
        let buttons = self.pads[(index / 2) as usize];
        buttons & if index & 1 == 0 { 0x100 } else { 1 } != 0
    }

    pub(super) fn trigger_pins(self, riot: top_riot::Registers, tia_selected: bool) -> u8 {
        let port = riot.view();
        let driven_low = port.direction[1] & !port.latch[1];
        let two_button = if tia_selected { 0 } else { driven_low };
        let mut pins = 3;
        for (port, mode) in [4, 16].into_iter().enumerate() {
            if two_button & mode == 0 && self.pads[port] & 0x101 != 0 {
                pins &= !(1 << port);
            }
        }
        pins
    }
}

impl System<A7800> {
    /// Queue a board input. Equal-edge events retain submission order.
    ///
    /// # Errors
    /// Refuses a foreign or past timestamp, an invalid port or a full queue.
    pub fn a7800_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        if !A7800Timebase::is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge
            || (at == self.cut() && self.machine.sys.maria.dma_bus() == top_maria::DmaBus::Granted)
        {
            return Err(SubmitError::Past);
        }
        let (target, value) = match input {
            Input::Pad {
                port: port @ 0..=1,
                buttons,
            } => (port, buttons & PAD_MASK),
            Input::Pad { .. } => return Err(SubmitError::Invalid),
            Input::Switches {
                reset,
                select,
                left_difficulty_a,
                right_difficulty_a,
            } => (
                2,
                u16::from(!reset)
                    | (u16::from(!select) << 1)
                    | (u16::from(left_difficulty_a) << 6)
                    | (u16::from(right_difficulty_a) << 7),
            ),
            Input::Pause { pressed } => (3, u16::from(!pressed)),
        };
        let queue = &mut self.machine.sys.board.inputs;
        if queue[HOST_SLOTS - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let insert = queue.partition_point(|edge| edge.is_some_and(|edge| edge.at <= at.edge));
        queue[insert..].rotate_right(1);
        queue[insert] = Some(InputEdge {
            at: at.edge,
            target,
            value,
        });
        Ok(())
    }
}
