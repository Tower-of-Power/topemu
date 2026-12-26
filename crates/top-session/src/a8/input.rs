// SPDX-License-Identifier: MPL-2.0
//! Guest event validation and dispatch (ADR-0039 §§3, 7).

use alloc::vec::Vec;
use top_core::a8::{
    A8Ext, A8SessionExt, ConsoleInput, ConsoleKey, ControllerChange, ControllerInput,
    ControllerKind, Direction, GuestInput, InputError, Joystick, KeyboardInput, KeyboardModifier,
    MatrixKey, Paddle, PowerOnError, Xg1Levels,
};
use top_host_api::{
    DeviceInput, DevicePath, EventError, HostEvent, HostEventKind, ResetKind, Time, a8,
    controls::admit_device, keys::admit_keys,
};

use super::{A8Operation, A8Refusal, A8Session, controls, keys};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8EventError {
    Refused(A8Refusal),
    Timestamp,
    Declared(EventError),
    Unsupported,
    Machine(InputError),
    Power(PowerOnError),
}

impl A8EventError {
    pub(super) const fn host(self, cut: Time, at: Time) -> EventError {
        match self {
            Self::Declared(error) => error,
            Self::Timestamp | Self::Machine(InputError::Time) if at.edge < cut.edge => {
                EventError::Past
            }
            Self::Machine(InputError::QueueFull) => EventError::Full,
            Self::Refused(_) => EventError::Refused,
            _ => EventError::Unsupported,
        }
    }
}

fn controller_kind(device: a8::Controller) -> ControllerKind {
    match device {
        a8::Controller::Empty => ControllerKind::Empty,
        a8::Controller::Joystick => ControllerKind::Joystick,
        a8::Controller::Paddles => ControllerKind::Paddles,
        a8::Controller::LightGun => ControllerKind::LightGun,
    }
}

pub(super) fn check_shape(kind: &HostEventKind) -> Result<(), A8EventError> {
    match kind {
        HostEventKind::Atari8Bit(event) => {
            if let GuestInput::Controller(controller) = input(*event)?
                && controller.port >= 2
            {
                return Err(A8EventError::Machine(InputError::Port));
            }
            Ok(())
        }
        HostEventKind::Device { path, .. } if path.is_valid() => Ok(()),
        HostEventKind::Keys { path, down } if *path == top_host_api::DevicePath::CONSOLE => {
            keys::KEYBOARD.check(down).map_err(A8EventError::Declared)
        }
        HostEventKind::Gun {
            port: 0..=1,
            secondary: false,
            ..
        }
        | HostEventKind::Reset(_) => Ok(()),
        _ => Err(A8EventError::Unsupported),
    }
}

fn input(input: a8::Input) -> Result<GuestInput, A8EventError> {
    let controller = |port, change| GuestInput::Controller(ControllerInput { port, change });
    Ok(match input {
        a8::Input::Attach { port, device } => {
            controller(port, ControllerChange::attach(controller_kind(device)))
        }
        a8::Input::Joystick(levels) => {
            let mut stick = Joystick::default();
            for (direction, pressed) in [
                (Direction::Up, levels.up),
                (Direction::Down, levels.down),
                (Direction::Left, levels.left),
                (Direction::Right, levels.right),
            ] {
                stick.set_direction(direction, pressed);
            }
            stick.set_trigger(levels.trigger);
            controller(levels.port, ControllerChange::joystick(stick))
        }
        a8::Input::Paddles(levels) => controller(
            levels.port,
            ControllerChange::paddles(core::array::from_fn(|i| Paddle {
                position: levels.positions[i],
                pressed: levels.buttons[i],
            })),
        ),
        a8::Input::LightGun(levels) => {
            let aim = (!levels.offscreen).then_some([levels.x, levels.y]);
            controller(
                levels.port,
                ControllerChange::light_gun(
                    Xg1Levels::new(aim, levels.trigger).ok_or(A8EventError::Unsupported)?,
                ),
            )
        }
        a8::Input::Console { key, pressed } => GuestInput::Console(ConsoleInput {
            key: match key {
                a8::ConsoleKey::Start => ConsoleKey::Start,
                a8::ConsoleKey::Select => ConsoleKey::Select,
                a8::ConsoleKey::Option => ConsoleKey::Option,
            },
            pressed,
        }),
        a8::Input::KeyboardConnected(connected) => {
            GuestInput::Keyboard(KeyboardInput::Connected(connected))
        }
        a8::Input::Key { key, pressed } => GuestInput::Keyboard(match key {
            a8::Key::Matrix(contact) => KeyboardInput::Key {
                key: MatrixKey::from_scan_code(contact.scan_code())
                    .ok_or(A8EventError::Unsupported)?,
                pressed,
            },
            key => KeyboardInput::Modifier {
                modifier: match key {
                    a8::Key::Control => KeyboardModifier::Control,
                    a8::Key::Shift => KeyboardModifier::Shift,
                    a8::Key::Break => KeyboardModifier::Break,
                    a8::Key::Matrix(_) => unreachable!(),
                },
                pressed,
            },
        }),
    })
}

impl A8Session {
    /// Admit a host batch atomically. At each tick, apply attachments before
    /// levels. Equal-priority events keep their order in the batch.
    ///
    /// # Errors
    /// Refuses unsealed input during playback, invalid timestamps or payloads,
    /// and batches that would fill a machine queue.
    pub fn push_events(&mut self, events: &[HostEvent]) -> Result<(), A8EventError> {
        self.check_operation(A8Operation::LiveInput)
            .map_err(A8EventError::Refused)?;
        self.dispatch(events, false)
    }

    pub(super) fn dispatch(
        &mut self,
        events: &[HostEvent],
        sealed: bool,
    ) -> Result<(), A8EventError> {
        let cut = self.cut();
        let generation = self.staging.generation;
        let mut events = events.to_vec();
        for event in &mut events {
            let at = *event.at.get_or_insert(cut);
            if !matches!(
                event.kind,
                HostEventKind::Device { .. }
                    | HostEventKind::Gun { .. }
                    | HostEventKind::Keys { .. }
            ) && (at.domain != cut.domain || at.edge < cut.edge)
            {
                return Err(A8EventError::Timestamp);
            }
        }
        events.sort_by_key(|event| {
            let levels = !matches!(
                event.kind,
                HostEventKind::Atari8Bit(a8::Input::Attach { .. })
            );
            (event.at.unwrap_or(cut).edge, levels)
        });
        if let [
            HostEvent {
                at,
                kind: HostEventKind::Reset(ResetKind::PowerOn),
            },
        ] = events.as_slice()
        {
            if *at != Some(cut) {
                return Err(A8EventError::Timestamp);
            }
            self.system.a8_power_cycle().map_err(A8EventError::Power)?;
            self.after_power_cycle();
        } else {
            let mut inputs = Vec::with_capacity(events.len());
            let mut levels = Vec::new();
            let mut held = None;
            for event in &events {
                let at = event.at.unwrap_or(cut);
                match event.kind {
                    HostEventKind::Atari8Bit(event) => inputs.push((at, input(event)?)),
                    HostEventKind::Device { path, input } => {
                        let declaration = admit_device(self, cut, event.at, path, &input)
                            .map_err(A8EventError::Declared)?;
                        controls::levels(declaration, path, input, &mut levels)
                            .map_err(A8EventError::Declared)?;
                    }
                    HostEventKind::Keys { path, down } => {
                        admit_keys(self, cut, event.at, path, &down)
                            .map_err(A8EventError::Declared)?;
                        let before = held.replace(down).unwrap_or_else(|| keys::state(self));
                        keys::levels(before, down, &mut levels);
                    }
                    HostEventKind::Gun {
                        port,
                        secondary: false,
                        input,
                    } => {
                        let path = DevicePath::port(port);
                        let declaration =
                            admit_device(self, cut, event.at, path, &DeviceInput::default())
                                .map_err(A8EventError::Declared)?;
                        if declaration.key != controls::LIGHT_GUN.key {
                            return Err(A8EventError::Unsupported);
                        }
                        levels.push(controls::gun(port, input).map_err(A8EventError::Declared)?);
                    }
                    HostEventKind::Reset(ResetKind::Soft) => {
                        for pressed in [true, false] {
                            inputs.push((
                                at,
                                GuestInput::Console(ConsoleInput {
                                    key: ConsoleKey::Reset,
                                    pressed,
                                }),
                            ));
                        }
                    }
                    _ => return Err(A8EventError::Unsupported),
                }
            }
            if inputs.is_empty() && levels.is_empty() && held.is_none() {
                return Ok(());
            }
            self.system
                .a8_admit_batch(&inputs, &levels)
                .map_err(A8EventError::Machine)?;
        }
        if !sealed {
            self.record_batch(generation, cut, &events);
        }
        self.integrity_gate.invalidate_cold_boot();
        Ok(())
    }
}
