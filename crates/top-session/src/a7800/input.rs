// SPDX-License-Identifier: MPL-2.0
//! Translate host events to fitted board devices before journaling.

use top_core::{SubmitError, Time, a7800::Input, cartridge::a7800::Controller};
use top_host_api::{ControlError, EventError, HostEventKind, PortDevice, PortSet};

use super::A7800Session;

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

pub(super) fn devices(controllers: [Controller; 2]) -> [PortDevice; 2] {
    controllers.map(|controller| {
        let (id, label) = match controller {
            Controller::ProLine => (1, "ProLine"),
            Controller::Joystick => (257, "Atari joystick"),
            Controller::Paddles => (513, "Atari paddles"),
            Controller::LightGun => (4, "XG-1"),
            _ => (0, "Disconnected"),
        };
        PortDevice {
            id,
            label: label.into(),
        }
    })
}

impl A7800Session {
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
        if let Some(movie) = &mut self.movie {
            movie.record(accepted_at, at, event);
        }
        Ok(())
    }
}

impl PortSet for A7800Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        self.ports
            .get(port as usize)
            .map_or(&[], core::slice::from_ref)
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.ports.get(port as usize).map(|device| device.id)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        match self.device(port) {
            Some(id) if id == device => Ok(()),
            _ => Err(ControlError::Unsupported),
        }
    }
}

pub(super) fn validate_device(
    controllers: [Controller; 2],
    input: Input,
) -> Result<(), SubmitError> {
    let valid = match input {
        Input::Pad { port, .. } => matches!(
            controllers.get(usize::from(port)),
            Some(Controller::ProLine | Controller::Joystick)
        ),
        Input::Paddles { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::Paddles)
        }
        Input::Gun { port, .. } => {
            controllers.get(usize::from(port)) == Some(&Controller::LightGun)
        }
        Input::Switches { .. } | Input::Pause { .. } => true,
    };
    valid.then_some(()).ok_or(SubmitError::Invalid)
}
