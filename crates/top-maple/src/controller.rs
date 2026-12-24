// SPDX-License-Identifier: MPL-2.0
//! # Standard controller
//!
//! ## Overview
//!
//! The controller sold with the console: a direction pad, five buttons, an
//! analogue stick and two analogue triggers, with two expansion sockets.
//! [`Controller`] implements the complete command set of the controller
//! function. (official \[5] §5, \[6])
//!
//! | Request | Reply |
//! |---|---|
//! | device request | device status, 28 words |
//! | all status request | device status and 80 bytes of free status |
//! | device reset, device kill | acknowledge |
//! | get condition of the controller function | the condition, 3 words |
//! | get condition of another function | function not supported |
//! | anything else | unknown command |
//!
//! ## Behaviour and quirks
//!
//! 1. After power-on, a port reset or a device reset the controller answers
//!    nothing until a device request comes. (official \[5] §5.1, confidence
//!    high)
//! 2. After a device kill it answers nothing until a port reset. (official
//!    \[5] §5.1, confidence high)
//! 3. Buttons that do not exist read as released and the two missing axes as
//!    centred. (official \[5] §4.1, \[6] §4.1, confidence high)
//! 4. The free status names the version, the controller chip and the
//!    analogue module. (text: official \[6] §4.5; padding to two fields of 40
//!    bytes: inferred, U-5274)
//!
//! The pad of a real controller cannot press opposite directions together
//! (\[5] §2.2). Which inputs reach [`Controller::set_input`] is the choice of
//! its owner. Routing to the sockets, and their bits in the sender address,
//! belong to the part that hosts the sub-devices.
//!
//! ## Known unknowns
//!
//! U-5274 for the replies to malformed requests and the free status. The
//! timeout of 1 ms without a signal change (\[5] §2.1) is not modelled: a
//! frame arrives whole.
//!
//! References are those of the crate header.

use top_state::Pod;

use crate::device::{ControllerCondition, Device, Reply};
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// Function definition word: the bits of the elements that exist, in the
/// order of the condition's fields. (official \[6] §3.1)
pub const DEFINITION: u32 = 0x000F_06FE;

/// Buttons that exist: the low half of [`DEFINITION`].
const BUTTONS: u16 = 0x06FE;

/// Bytes in each of the two fields of the free status.
const FREE_FIELD: usize = 40;

/// Whether the controller listens (quirks 1 and 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Mode {
    /// Waiting for a device request.
    #[default]
    Waiting = 0,
    Running = 1,
    /// Shut down by a device kill.
    Killed = 2,
}

/// The standard controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Controller {
    #[id(1)]
    condition: ControllerCondition,
    #[id(2)]
    mode: Mode,
}

impl Default for Controller {
    /// State after power-on with nothing pressed.
    fn default() -> Self {
        Self {
            condition: ControllerCondition::idle(),
            mode: Mode::Waiting,
        }
    }
}

impl Controller {
    /// Sets the state of the buttons, the triggers and the stick. Elements
    /// the controller lacks stay at rest (quirk 3).
    pub const fn set_input(&mut self, input: ControllerCondition) {
        let [x, y, _, _] = input.axes;
        self.condition = ControllerCondition {
            buttons: input.buttons | !BUTTONS,
            triggers: input.triggers,
            axes: [x, y, 0x80, 0x80],
        };
    }

    /// The condition a program would read now.
    #[must_use]
    pub const fn condition(&self) -> ControllerCondition {
        self.condition
    }

    /// The reset pattern on the port. The inputs keep their state.
    pub const fn port_reset(&mut self) {
        self.mode = Mode::Waiting;
    }

    /// The two fields of the free status as payload words.
    fn free_status() -> [u32; FREE_FIELD / 2] {
        let version: [u8; FREE_FIELD] = padded(b"Version 1.000,1998/05/11,315-6125-AB");
        let module: [u8; FREE_FIELD] = padded(b"Analog Module: The 4th Edition. 05/08");
        let mut words = [0; FREE_FIELD / 2];
        let bytes = version.chunks_exact(4).chain(module.chunks_exact(4));
        for (word, chunk) in words.iter_mut().zip(bytes) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }
}

/// Copies `data` to `out` from word `at` on.
fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

impl Device for Controller {
    /// The device status block. (official \[6] §4.4)
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::CONTROLLER,
            function_data: [DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Dreamcast Controller"),
            licence: padded(b"Produced By or Under License From SEGA ENTERPRISES,LTD."),
            standby_current: 430,
            maximum_current: 500,
        }
    }

    fn request(
        &mut self,
        command: u8,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
    ) -> Reply {
        let command = Command::from_byte(command);
        match (self.mode, command) {
            (Mode::Waiting, Some(Command::DeviceRequest)) => self.mode = Mode::Running,
            (Mode::Killed | Mode::Waiting, _) => return Reply::NONE,
            (Mode::Running, _) => {}
        }
        match command {
            Some(Command::DeviceRequest) => {
                put(out, 0, &self.info().to_words());
                Reply {
                    command: Command::DeviceStatus,
                    words: 28,
                }
            }
            Some(Command::AllStatusRequest) => {
                put(out, 0, &self.info().to_words());
                put(out, DEVICE_INFO_WORDS, &Self::free_status());
                Reply {
                    command: Command::DeviceAllStatus,
                    words: 48,
                }
            }
            Some(Command::DeviceReset) => {
                self.mode = Mode::Waiting;
                Reply::ACK
            }
            Some(Command::DeviceKill) => {
                self.mode = Mode::Killed;
                Reply::ACK
            }
            Some(Command::GetCondition) => {
                if payload.first() != Some(&FunctionSet::CONTROLLER.to_wire()) {
                    return Reply::UNSUPPORTED;
                }
                put(out, 0, &self.condition.to_words());
                Reply {
                    command: Command::DataTransfer,
                    words: 3,
                }
            }
            _ => Reply::UNKNOWN,
        }
    }
}
