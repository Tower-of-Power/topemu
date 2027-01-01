// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 devices that declare their controls (ADR-0065 §13, step 10).
//!
//! | Unit | Contacts | Axes |
//! | --- | --- | --- |
//! | A pair of paddles | button of the first (bit 0) and of the second (8) | the two knobs (0, 1), 0 to 65,535 steps of resistance |
//!
//! The resistance falls while a player turns the knob to the right, and games
//! put the object at the right for a low one. So the left end of a knob is
//! 65,535 and the right end is 0, as for the paddles of the Atari 8-bit.
//!
//! A `Device` sample becomes the machine's paddle sample, the same one that the
//! older `AtariPaddles` event gives. That event stays. The other controllers
//! of a jack have no declaration yet.
//!
//! The machine starts a jack without a sample, at the lowest resistance. No
//! player has put the knobs there, so the session says that they are in the
//! middle until the first sample. A state has their place.

use top_core::a2600::{A2600Ext as _, Controller};
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, EventError, HostEventKind, PortSet as _, Time,
    controls::{ControlKind, ControlSpec, Hint, Rest, admit_device},
};

use super::A2600Session;

/// Action bits, which are also the joypad ids of the default buttons.
const FIRST: u8 = 0;
const SECOND: u8 = 8;
const MIDDLE: i32 = 32_768;

const fn knob(key: &'static str, label: &'static str, slot: u8) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 65_535,
            high: 0,
            rest: Rest::Stays,
            travel: None,
        },
        hint: Hint::Knob,
    }
}

const fn button(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint: Hint::Pad(bit),
    }
}

/// The two paddles on one plug.
pub const A2600_PADDLE_PAIR: DeviceControls = DeviceControls {
    key: "a2600-paddles",
    controls: &[
        knob("first-knob", "First paddle", 0),
        knob("second-knob", "Second paddle", 1),
        button("first-button", "First paddle button", FIRST),
        button("second-button", "Second paddle button", SECOND),
    ],
    motors: &[],
};

impl A2600Session {
    /// The jack at `path`, while it holds paddles.
    pub(super) fn paddle_jack(&self, path: DevicePath) -> Option<usize> {
        let jack = usize::try_from(path.port).ok()?;
        (path.sockets == [0; 3] && self.controllers().get(jack) == Some(&Controller::Paddles))
            .then_some(jack)
    }

    pub(super) fn paddle_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let jack = self.paddle_jack(path)?;
        let mut state = DeviceInput::default();
        state.axes[..2].fill(MIDDLE);
        if self.paddles_placed[jack]
            && let Some(paddles) = self.system.a2600_paddles(jack)
        {
            for ((axis, bit), (place, down)) in
                state.axes.iter_mut().zip([FIRST, SECOND]).zip(paddles)
            {
                *axis = place.into();
                state.actions |= u32::from(down) << bit;
            }
        }
        Some(state)
    }

    /// The event as the machine takes it: a `Device` sample is that of its
    /// jack.
    pub(super) fn older_event(
        &self,
        at: Option<Time>,
        kind: &HostEventKind,
    ) -> Result<HostEventKind, EventError> {
        let HostEventKind::Device { path, input } = kind else {
            return Ok(kind.clone());
        };
        admit_device(self, self.system.cut(), at, *path, input)?;
        let place = |axis: usize| u16::try_from(input.axes[axis]).map_err(|_| EventError::Refused);
        Ok(HostEventKind::AtariPaddles {
            port: path.port,
            resistance: [place(0)?, place(1)?],
            fire: [FIRST, SECOND].map(|bit| input.actions & (1 << bit) != 0),
        })
    }

    /// Follow what an accepted event says about the place of the paddles. An
    /// attach is not in [`Self::controllers`] yet.
    pub(super) fn note_paddles(&mut self, kind: &HostEventKind) {
        let (&port, placed) = match kind {
            HostEventKind::AtariPaddles { port, .. } => (port, true),
            // The machine ignores the device that is there already.
            HostEventKind::AtariAttach { port, device }
                if self.device(*port) != Some((*device).into()) =>
            {
                (port, false)
            }
            _ => return,
        };
        let jack = usize::try_from(port).ok();
        if let Some(jack) = jack.and_then(|jack| self.paddles_placed.get_mut(jack)) {
            *jack = placed;
        }
    }
}
