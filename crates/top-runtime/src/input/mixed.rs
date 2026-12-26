// SPDX-License-Identifier: MPL-2.0
//! One field of a machine where some ports have a declared device and the
//! others are read by the family's older layout (ADR-0065 §5).
//!
//! # Rules
//!
//! 1. The device decides, not the port or the family. What the session
//!    answers for a port at the cut ([`PortSet::controls`]) says which latch
//!    reads it, so a device that is swapped during play moves its port to the
//!    other latch at the cut of the swap.
//! 2. The host is polled once. Both latches see the same controls.
//! 3. The events come out in port order, whichever latch made them: first
//!    those of the console, then port by port. A recording does not depend on
//!    which ports are declared. The keys of ADR-0067 follow them all, as they
//!    do beside any other latch.
//! 4. One device has the mouse: the one in the first port that takes it.
//! 5. An event that the session refuses keeps the later ones out of this field.
//!    Both latches send what is missing again.
//!
//! [`PortSet::controls`]: top_host_api::PortSet::controls

use top_host_api::{DevicePath, EventError, HostEvent, HostEventKind, Time, a8};

use super::{Input, declared};

/// The port that an event belongs to. `None` is the console, and the seats of
/// linked machines, which have no older layout beside a declared device.
const fn port_of(kind: &HostEventKind) -> Option<u32> {
    match kind {
        HostEventKind::Device { path, .. }
        | HostEventKind::Keys { path, .. }
        | HostEventKind::Attach { path, .. }
        | HostEventKind::Insert { path, .. }
        | HostEventKind::Clock { path, .. } => {
            if path.port == DevicePath::CONSOLE.port {
                None
            } else {
                Some(path.port)
            }
        }
        HostEventKind::Pad { port, .. }
        | HostEventKind::Ps2Byte { port, .. }
        | HostEventKind::TenKey { port, .. }
        | HostEventKind::Activator { port, .. }
        | HostEventKind::TapPad { port, .. }
        | HostEventKind::Gun { port, .. }
        | HostEventKind::Mouse { port, .. }
        | HostEventKind::SaturnKey { port, .. }
        | HostEventKind::XbandKey { port, .. }
        | HostEventKind::PortDevice { port, .. }
        | HostEventKind::SaturnLeds { port, .. }
        | HostEventKind::Paddle { port, .. }
        | HostEventKind::Trackball { port, .. }
        | HostEventKind::AtariPaddles { port, .. }
        | HostEventKind::AtariDriving { port, .. }
        | HostEventKind::AtariKeypad { port, .. }
        | HostEventKind::AtariJoypadExtra { port, .. }
        | HostEventKind::AtariAttach { port, .. }
        | HostEventKind::AtariMindLink { port, .. }
        | HostEventKind::JagAttach { port, .. }
        | HostEventKind::JagTapSocket { port, .. }
        | HostEventKind::JagTapKeypad { port, .. } => Some(*port),
        HostEventKind::Atari5200(input) => Some(input.port as u32),
        HostEventKind::Atari8Bit(
            a8::Input::Paddles(a8::PaddleInput { port, .. })
            | a8::Input::Joystick(a8::JoystickInput { port, .. })
            | a8::Input::LightGun(a8::LightGunInput { port, .. })
            | a8::Input::Attach { port, .. },
        ) => Some(*port as u32),
        _ => None,
    }
}

impl Input {
    pub(super) fn latch_mixed(
        &mut self,
        field: u64,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        let holds = [0, 1].map(|port| self.declared.holds(port));
        let mouse = self.declared.mouse_port();
        let older_mouse = (0..)
            .zip(devices)
            .zip(holds)
            .find_map(|((port, id), held)| {
                (!held && id.is_some_and(|id| self.layout.takes_mouse(id))).then_some(port)
            });
        let declared_first = match (mouse, older_mouse) {
            (Some(declared), Some(older)) => declared < older,
            (declared, _) => declared.is_some(),
        };

        let held = self.pressed.clone();
        self.provider.share(self.declared.aim());
        self.provider.hide_mouse(declared_first);
        let mut events = Vec::new();
        let mut others = devices;
        for (device, held) in others.iter_mut().zip(holds) {
            device.take_if(|_| held);
        }
        let mut result = self.latch_older(field, cut, others, |event| {
            events.push(event);
            Ok(())
        });
        events.retain(|event| port_of(&event.kind).is_none_or(|port| !self.declared.holds(port)));

        self.provider.hide_mouse(!declared_first);
        let edges = declared::edges(held, &self.provider.changes);
        // Nothing has the samples yet. The session's answer is below.
        let _ = self.sample_declared(
            &edges,
            cut,
            |event| {
                events.push(event);
                Err(EventError::Full)
            },
            |_, _, changed| changed,
        );
        self.provider.unshare();

        events.sort_by_key(|event| {
            (
                matches!(event.kind, HostEventKind::Keys { .. }),
                port_of(&event.kind),
            )
        });
        for event in events {
            let device = match &event.kind {
                HostEventKind::Device { path, input } => Some((*path, *input)),
                _ => None,
            };
            if result.is_ok() {
                result = push(event);
                if let (Ok(()), Some((path, input))) = (result, device) {
                    self.declared.accept(path, input);
                }
            }
        }
        if result.is_err() {
            self.forget_older();
        }
        result
    }
}

#[cfg(test)]
mod tests;
