// SPDX-License-Identifier: MPL-2.0
//! Translate host events to fitted board devices before journaling.

use alloc::vec::Vec;
use top_core::{
    SubmitError, Time,
    a7800::{A7800Ext, Input},
    cartridge::a7800::Controller,
};
use top_host_api::{ControlError, EventError, HostEventKind, PortDevice, PortSet};

use super::A7800Session;

// Only the two low phase bits reach the mouse encoder. Reducing the full
// host axis first keeps large motions and i32::MIN well defined.
fn mouse_phase(delta: i32) -> i16 {
    i16::from(delta.to_le_bytes()[0] & 3)
}

/// The 7800 codes of `HostEventKind::AtariAttach`, which movies store.
const ATTACH_CODES: [Controller; 12] = [
    Controller::None,
    Controller::ProLine,
    Controller::LightGun,
    Controller::Paddles,
    Controller::Trackball,
    Controller::Joystick,
    Controller::Driving,
    Controller::Keypad,
    Controller::StMouse,
    Controller::AmigaMouse,
    Controller::AtariVox,
    Controller::Snes2Atari,
];

/// The controller an attach code names.
pub(super) fn attached(code: u8) -> Option<Controller> {
    ATTACH_CODES.get(usize::from(code)).copied()
}

fn attach_code(controller: Controller) -> Option<u8> {
    (0_u8..)
        .zip(ATTACH_CODES)
        .find_map(|(code, candidate)| (candidate == controller).then_some(code))
}

pub(super) fn board_input(event: &HostEventKind) -> Result<Input, SubmitError> {
    let jack = |port: u32| {
        if port < 2 {
            u8::try_from(port).map_err(|_| SubmitError::Invalid)
        } else {
            Err(SubmitError::Invalid)
        }
    };
    Ok(match *event {
        HostEventKind::Pad { port, buttons } => Input::Pad {
            port: jack(port)?,
            buttons,
        },
        HostEventKind::Gun {
            port,
            secondary: false,
            input,
        } if input.buttons & !1 == 0 => Input::Gun {
            port: jack(port)?,
            x: input.x,
            y: input.y,
            offscreen: input.offscreen,
            trigger: input.buttons & 1 != 0,
        },
        HostEventKind::AtariPaddles {
            port,
            resistance,
            fire,
        } => Input::Paddles {
            port: jack(port)?,
            resistance,
            fire,
        },
        HostEventKind::AtariDriving { port, steps, fire } => Input::Driving {
            port: jack(port)?,
            steps,
            fire,
        },
        HostEventKind::AtariKeypad { port, rows } if rows.iter().all(|&row| row <= 7) => {
            Input::Keypad {
                port: jack(port)?,
                rows,
            }
        }
        HostEventKind::Trackball { port, input } => Input::Trackball {
            port: jack(port)?,
            dx: input.delta[0],
            dy: input.delta[1],
            fire: input.buttons != 0,
        },
        HostEventKind::Mouse {
            port,
            dx,
            dy,
            buttons,
        } => Input::Mouse {
            port: jack(port)?,
            dx: mouse_phase(dx),
            dy: -mouse_phase(dy),
            fire: buttons != 0,
        },
        HostEventKind::AtariSwitches {
            reset,
            select,
            difficulty_a,
            ..
        } => Input::Switches {
            reset,
            select,
            left_difficulty_a: difficulty_a[0],
            right_difficulty_a: difficulty_a[1],
        },
        HostEventKind::AtariPause { pressed } => Input::Pause { pressed },
        HostEventKind::AtariAttach { port, device } => Input::Attach {
            port: jack(port)?,
            controller: attached(device).ok_or(SubmitError::Invalid)?,
        },
        _ => return Err(SubmitError::Invalid),
    })
}

pub(super) fn event_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}

fn port_device(controller: Controller) -> PortDevice {
    let (id, label) = match controller {
        Controller::ProLine => (1, "ProLine"),
        Controller::Joystick => (257, "Atari joystick"),
        Controller::Paddles => (513, "Atari paddles"),
        Controller::LightGun => (4, "XG-1"),
        Controller::Driving => (769, "Driving controller"),
        Controller::Keypad => (1025, "Atari keypad"),
        Controller::Trackball => (1281, "Trak-Ball"),
        Controller::StMouse => (258, "Atari ST mouse"),
        Controller::AmigaMouse => (514, "Amiga mouse"),
        Controller::Snes2Atari => (1537, "SNES2Atari"),
        Controller::AtariVox => (1792, "SaveKey / AtariVox"),
        Controller::None | Controller::Mega7800 => (0, "Disconnected"),
    };
    PortDevice {
        id,
        label: label.into(),
    }
}

/// What each jack can hold now. The save device needs its memory, whose store
/// is opened at power-on.
pub(super) fn choices(eeprom: bool) -> [Vec<PortDevice>; 2] {
    [0, 1].map(|port| {
        ATTACH_CODES
            .into_iter()
            .filter(|&controller| controller != Controller::AtariVox || (port == 1 && eeprom))
            .map(port_device)
            .collect()
    })
}

impl A7800Session {
    /// Plug `controller` into a jack at the next edge. It is a recorded input,
    /// so movies replay it and states carry it; the machine is never rebuilt.
    pub(super) fn attach(&mut self, port: usize, controller: Controller) -> Result<(), EventError> {
        if self.system.a7800_controllers().get(port) == Some(&controller) {
            return Ok(());
        }
        if self.active_integrity_claim() == Some(crate::IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        let event = HostEventKind::AtariAttach {
            port: u32::try_from(port).map_err(|_| EventError::Unsupported)?,
            device: attach_code(controller).ok_or(EventError::Unsupported)?,
        };
        // MARIA can hold the bus at the cut itself.
        let cut = self.cut();
        let at = Time {
            edge: cut.edge + 1,
            ..cut
        };
        self.submit_input(at, event).map_err(event_error)
    }

    /// Queue input in the resolved board profile at an exclusive reference edge.
    ///
    /// # Errors
    /// Refuses a foreign or past edge, a mismatched device or a full queue.
    pub fn submit_input(&mut self, at: Time, event: HostEventKind) -> Result<(), SubmitError> {
        if self.active_integrity_claim() == Some(crate::IntegrityClaim::Verify) {
            return Err(SubmitError::Invalid);
        }
        let input = board_input(&event)?;
        let accepted_at = self.cut();
        self.system.a7800_submit_input(at, input)?;
        self.input_submitted = true;
        if at == accepted_at
            && let Some(debugger) = &mut self.debugger
        {
            debugger.invalidate_resume();
        }
        if let Some(movie) = &mut self.movie {
            movie.record(accepted_at, at, event);
        }
        Ok(())
    }
}

impl PortSet for A7800Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        self.ports.get(port as usize).map_or(&[], Vec::as_slice)
    }

    fn device(&self, port: u32) -> Option<u32> {
        let controllers = self.system.a7800_controllers();
        controllers
            .get(port as usize)
            .map(|&controller| port_device(controller).id)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if !self.devices(port).iter().any(|choice| choice.id == device) {
            return Err(ControlError::Unsupported);
        }
        let controller = ATTACH_CODES
            .into_iter()
            .find(|&controller| port_device(controller).id == device)
            .ok_or(ControlError::Unsupported)?;
        self.attach(port as usize, controller)
            .map_err(|error| match error {
                EventError::Unsupported => ControlError::Invalid,
                _ => ControlError::Refused,
            })
    }
}

/// Whether every recorded input fits the jacks it meets, starting from
/// `controllers`. An attach changes what the later samples must match.
pub(super) fn inputs_fit<'a>(
    mut controllers: [Controller; 2],
    eeprom: bool,
    events: impl IntoIterator<Item = &'a HostEventKind>,
) -> bool {
    events.into_iter().all(|event| match board_input(event) {
        Ok(Input::Attach { port, controller }) => {
            let fits = controller != Controller::AtariVox || (port == 1 && eeprom);
            if let Some(jack) = controllers.get_mut(usize::from(port)) {
                *jack = controller;
            }
            fits
        }
        Ok(input) => validate_device(controllers, input).is_ok(),
        Err(_) => false,
    })
}

fn validate_device(controllers: [Controller; 2], input: Input) -> Result<(), SubmitError> {
    let valid = match input {
        Input::Pad { port, .. } => matches!(
            controllers.get(usize::from(port)),
            Some(Controller::ProLine | Controller::Joystick | Controller::Snes2Atari)
        ),
        Input::Paddles { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::Paddles)
        }
        Input::Gun { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::LightGun)
        }
        Input::Driving { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::Driving)
        }
        Input::Keypad { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::Keypad)
        }
        Input::Trackball { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::Trackball)
        }
        Input::Mouse { port, .. } => matches!(
            controllers.get(usize::from(port)),
            Some(Controller::StMouse | Controller::AmigaMouse)
        ),
        Input::Switches { .. } | Input::Pause { .. } | Input::Attach { .. } => true,
    };
    valid.then_some(()).ok_or(SubmitError::Invalid)
}
