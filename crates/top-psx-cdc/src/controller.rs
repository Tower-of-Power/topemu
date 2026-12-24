// SPDX-License-Identifier: MPL-2.0
//! The sub-CPU: it takes commands from the host interface, answers them and
//! keeps the drive settings (crate notes 8 to 15). Only the console without a disc is
//! written.

use top_state::{StateError, pod_struct};

use crate::{Cdc, Command, Interrupt, PARAMETER_SIZE, Request, error, stat};

/// Clocks from a command to its first response, with the motor off and on.
const FIRST_STOPPED: u32 = 0x5cf4;
const FIRST_RUNNING: u32 = 0xc4e1;
/// The same for the initialisation command.
const FIRST_INIT: u32 = 0x1_3cce;
/// Clocks from the first response to the second.
const SECOND_GET_ID: u32 = 0x4a00;
const SECOND_STOP: u32 = 0x1d7b;
const SECOND_PAUSE: u32 = 0x1df2;
const SECOND_INIT: u32 = 70_000;
const SECOND_READ_TOC: u32 = 26_000;

/// Drive settings after power on and after the initialisation command.
const MODE_INITIAL: u8 = 0x20;

/// The region a controller was made for, as its test command names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Area {
    /// Firmware `vC0` has no text.
    Unnamed,
    Japan,
    NorthAmerica,
    Europe,
}

impl Area {
    const fn text(self) -> Option<&'static [u8]> {
        match self {
            Self::Unnamed => None,
            Self::Japan => Some(b"for Japan"),
            Self::NorthAmerica => Some(b"for U/C"),
            Self::Europe => Some(b"for Europe"),
        }
    }
}

/// What distinguishes one controller from another. It is part of the
/// console, not of its state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    /// Year, month, day and version, as the test command returns them.
    pub version: [u8; 4],
    pub area: Area,
}

/// What is in the drive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tray {
    /// The lid is closed over an empty drive.
    Empty,
    /// The lid is open.
    Open,
}

/// Every stored value of the sub-CPU.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact of the drive"
)]
pub struct ControllerState {
    lid_open: bool,
    /// Status bit 4, which outlives the open lid.
    lid_seen: bool,
    /// The report of an opened lid waits to be delivered.
    lid_report: bool,
    muted: bool,
    mode: u8,
    filter: [u8; 2],
    /// Minute, second and frame of the last position command, in BCD.
    position: [u8; 3],
    /// A command is in work; `first` counts down to its response.
    working: bool,
    number: u8,
    parameters: [u8; PARAMETER_SIZE],
    parameter_count: u8,
    first: u32,
    /// The command whose second response is due, or zero.
    second_number: u8,
    second: u32,
}

pod_struct!(ControllerState {
    1 => lid_open: bool, 2 => lid_seen: bool, 3 => lid_report: bool, 4 => muted: bool,
    5 => mode: u8, 6 => filter: [u8; 2], 7 => position: [u8; 3], 8 => working: bool,
    9 => number: u8, 10 => parameters: [u8; PARAMETER_SIZE], 11 => parameter_count: u8,
    12 => first: u32, 13 => second_number: u8, 14 => second: u32,
});

impl ControllerState {
    const RESET: Self = Self {
        lid_open: false,
        lid_seen: false,
        lid_report: false,
        muted: false,
        mode: MODE_INITIAL,
        filter: [0; 2],
        position: [0; 3],
        working: false,
        number: 0,
        parameters: [0; PARAMETER_SIZE],
        parameter_count: 0,
        first: 0,
        second_number: 0,
        second: 0,
    };
}

impl Default for ControllerState {
    fn default() -> Self {
        Self::RESET
    }
}

/// The bytes of one response.
struct Reply {
    kind: Interrupt,
    bytes: [u8; 16],
    count: usize,
}

impl Reply {
    fn new(kind: Interrupt, bytes: &[u8]) -> Self {
        let mut reply = Self {
            kind,
            bytes: [0; 16],
            count: bytes.len().min(16),
        };
        reply.bytes[..reply.count].copy_from_slice(&bytes[..reply.count]);
        reply
    }
}

/// The sub-CPU of the CD-ROM controller.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Controller {
    identity: Identity,
    s: ControllerState,
}

impl Controller {
    /// A controller after power on, with the lid closed over an empty drive.
    #[must_use]
    pub const fn new(identity: Identity) -> Self {
        Self {
            identity,
            s: ControllerState::RESET,
        }
    }

    #[must_use]
    pub const fn state(&self) -> &ControllerState {
        &self.s
    }

    /// Replaces the stored state.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if a parameter count is larger than the
    /// queue, or if a second response is due for a command that has none.
    /// The live controller is untouched then.
    pub fn restore(&mut self, state: &ControllerState) -> Result<(), StateError> {
        let second = state.second_number == 0
            || Command::from_number(state.second_number).is_some_and(Command::has_second_response);
        if usize::from(state.parameter_count) > PARAMETER_SIZE || !second {
            return Err(StateError::InvalidScalar);
        }
        self.s = *state;
        Ok(())
    }

    /// The mode register.
    #[must_use]
    pub const fn mode(&self) -> u8 {
        self.s.mode
    }

    /// Whether the disc audio is muted by command.
    #[must_use]
    pub const fn muted(&self) -> bool {
        self.s.muted
    }

    #[must_use]
    pub const fn tray(&self) -> Tray {
        if self.s.lid_open {
            Tray::Open
        } else {
            Tray::Empty
        }
    }

    /// Opens or closes the lid (note 14).
    pub fn set_tray(&mut self, tray: Tray) {
        let open = tray == Tray::Open;
        if open && !self.s.lid_open {
            self.s.lid_seen = true;
            self.s.lid_report = true;
            self.s.second_number = 0;
        }
        self.s.lid_open = open;
    }

    /// Clocks until the controller next does something by itself. `None`
    /// while it waits for the program.
    #[must_use]
    pub fn wait(&self) -> Option<u32> {
        if self.s.working {
            Some(self.s.first)
        } else if self.s.second_number != 0 && self.s.second > 0 {
            Some(self.s.second)
        } else {
            None
        }
    }

    /// Lets time pass. The owner steps at most [`Controller::wait`] at once,
    /// and steps by zero after a write to the interface.
    pub fn step(&mut self, clocks: u32, host: &mut Cdc) {
        self.s.second = self.s.second.saturating_sub(clocks);
        if self.s.working {
            self.s.first = self.s.first.saturating_sub(clocks);
            if self.s.first > 0 {
                return;
            }
            self.s.working = false;
            self.execute(host);
            // A dropped command leaves the interface free, and the response
            // it held back may be due already (note 12).
        }
        if host.pending() {
            return;
        }
        if let Some(request) = host.take_command() {
            self.accept(&request);
        } else if self.s.lid_report {
            self.s.lid_report = false;
            host.respond(
                Interrupt::Error,
                &[self.status() | stat::ERROR, error::LID_OPENED],
            );
        } else if self.s.second_number != 0 && self.s.second == 0 {
            let number = core::mem::take(&mut self.s.second_number);
            let reply = self.second(number);
            host.respond(reply.kind, &reply.bytes[..reply.count]);
        }
    }

    /// The status byte that most responses start with. The motor does not
    /// turn without a disc.
    const fn status(&self) -> u8 {
        if self.s.lid_open || self.s.lid_seen {
            stat::SHELL_OPEN
        } else {
            0
        }
    }

    fn accept(&mut self, request: &Request) {
        let parameters = request.parameters();
        self.s.working = true;
        self.s.number = request.number;
        self.s.parameters = [0; PARAMETER_SIZE];
        self.s.parameters[..parameters.len()].copy_from_slice(parameters);
        self.s.parameter_count = parameters.len() as u8;
        self.s.first = match Command::from_number(request.number) {
            Some(Command::Init | Command::ReadToc) => FIRST_INIT,
            _ if self.status() & stat::MOTOR_ON != 0 => FIRST_RUNNING,
            _ => FIRST_STOPPED,
        };
    }

    /// Runs the command in work and delivers its first response.
    fn execute(&mut self, host: &mut Cdc) {
        let command = Command::from_number(self.s.number);
        if command == Some(Command::Init) && self.s.second_number == self.s.number {
            // Note 12.
            host.release();
            return;
        }
        // Note 11.
        self.s.second_number = 0;
        let parameters = self.s.parameters;
        let count = self.s.parameter_count;
        let reply = match command {
            None => self.refuse(error::BAD_COMMAND),
            Some(command) => {
                let (least, most) = command.parameter_counts();
                if (least..=most).contains(&count) {
                    self.first(command, &parameters[..usize::from(count)])
                } else {
                    self.refuse(error::WRONG_COUNT)
                }
            }
        };
        host.respond(reply.kind, &reply.bytes[..reply.count]);
    }

    fn refuse(&self, code: u8) -> Reply {
        Reply::new(Interrupt::Error, &[self.status() | stat::ERROR, code])
    }

    fn accepted(&self) -> Reply {
        Reply::new(Interrupt::Acknowledge, &[self.status()])
    }

    /// Accepts a command that answers again after `clocks`.
    fn accepted_with_second(&mut self, clocks: u32) -> Reply {
        self.s.second_number = self.s.number;
        self.s.second = clocks;
        self.accepted()
    }

    fn first(&mut self, command: Command, parameters: &[u8]) -> Reply {
        match command {
            Command::Nop => {
                let reply = self.accepted();
                self.s.lid_seen = self.s.lid_open;
                reply
            }
            Command::Setloc => {
                let limits = [0x99, 0x59, 0x74];
                let valid = parameters
                    .iter()
                    .zip(limits)
                    .all(|(&value, limit)| value & 0xf <= 9 && value <= limit);
                if !valid {
                    return self.refuse(error::BAD_PARAMETER);
                }
                self.s.position.copy_from_slice(parameters);
                self.accepted()
            }
            Command::Mute | Command::Demute => {
                self.s.muted = command == Command::Mute;
                self.accepted()
            }
            Command::Setfilter => {
                self.s.filter.copy_from_slice(parameters);
                self.accepted()
            }
            Command::Setmode => {
                self.s.mode = parameters[0];
                self.accepted()
            }
            Command::Getparam => {
                let [file, channel] = self.s.filter;
                Reply::new(
                    Interrupt::Acknowledge,
                    &[self.status(), self.s.mode, 0, file, channel],
                )
            }
            Command::Init => {
                self.s.mode = MODE_INITIAL;
                self.s.muted = false;
                self.s.position = [0; 3];
                self.accepted_with_second(SECOND_INIT)
            }
            Command::Stop => self.accepted_with_second(SECOND_STOP),
            Command::Pause => self.accepted_with_second(SECOND_PAUSE),
            Command::ReadToc => self.accepted_with_second(SECOND_READ_TOC),
            Command::GetId if !self.s.lid_open => self.accepted_with_second(SECOND_GET_ID),
            Command::Reset => {
                let reply = self.accepted();
                self.s = ControllerState {
                    lid_open: self.s.lid_open,
                    // As if the lid had been opened and closed.
                    lid_seen: true,
                    ..ControllerState::RESET
                };
                reply
            }
            Command::Test => self.test(parameters[0]),
            // Without the hardware behind them (note 15).
            Command::VideoCd | Command::Secret(_) => self.refuse(error::BAD_COMMAND),
            // Everything else needs a disc.
            _ => self.refuse(error::NOT_READY),
        }
    }

    /// The test command (note 15).
    fn test(&self, function: u8) -> Reply {
        let acknowledge = |bytes: &[u8]| Reply::new(Interrupt::Acknowledge, bytes);
        match function {
            0x04 => self.accepted(),
            // No licence string was read.
            0x05 => acknowledge(&[0, 0]),
            0x20 => acknowledge(&self.identity.version),
            // The head rests at the innermost position.
            0x21 => acknowledge(&[1 | u8::from(self.s.lid_open) << 1]),
            0x22 => match self.identity.area.text() {
                Some(text) => acknowledge(text),
                None => self.refuse(error::BAD_PARAMETER),
            },
            _ => self.refuse(error::BAD_PARAMETER),
        }
    }

    /// The second response of a command.
    fn second(&self, number: u8) -> Reply {
        match Command::from_number(number) {
            Some(Command::GetId) => {
                // No disc: the missing flag, and status bit 3.
                let bytes = [self.status() | stat::ID_ERROR, 0x40, 0, 0, 0, 0, 0, 0];
                Reply::new(Interrupt::Error, &bytes)
            }
            _ => Reply::new(Interrupt::Complete, &[self.status()]),
        }
    }
}
