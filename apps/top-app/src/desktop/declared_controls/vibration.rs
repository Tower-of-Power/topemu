// SPDX-License-Identifier: MPL-2.0
//! The strength of the motors on a declared page (ADR-0065 §11): one row for a
//! device with motors, and one for each unit with motors that fits in it.
use top_host_api::{DeviceControls, DevicePath, RumbleMotor};
use top_runtime::input::{InputProvider, scaled_rumble, vibration_key};
use top_ui::settings::{Vibration, VibrationEdit};

use super::{Desktop, Scope, Section, stored};

/// A device or a unit with motors.
struct Motor {
    path: DevicePath,
    controls: &'static DeviceControls,
    /// The name of a unit. `None` is the device of the section.
    unit: Option<&'static str>,
}

impl Motor {
    fn key(&self) -> String {
        vibration_key(self.path, self.controls.key)
    }
}

/// The place that holds the socket at `path`.
fn holder(path: DevicePath) -> Option<DevicePath> {
    let last = path.sockets.iter().rposition(|&socket| socket != 0)?;
    let mut outer = path;
    outer.sockets[last] = 0;
    Some(outer)
}

fn motors(scope: &Scope, section: Section) -> Vec<Motor> {
    let Some(own) = section.device().controls else {
        return Vec::new();
    };
    let path = section.port.path;
    let units = scope
        .ports
        .iter()
        .filter(|port| holder(port.path) == Some(path))
        .flat_map(|port| port.devices.iter().map(|device| (port.path, device)))
        .filter_map(|(path, device)| {
            Some(Motor {
                path,
                controls: device.controls?,
                unit: Some(device.label),
            })
        });
    let own = Motor {
        path,
        controls: own,
        unit: None,
    };
    [own]
        .into_iter()
        .chain(units)
        .filter(|motor| !motor.controls.motors.is_empty())
        .collect()
}

/// The settings of the motors of a section.
pub(super) fn keys(scope: &Scope, section: Section) -> Vec<String> {
    motors(scope, section).iter().map(Motor::key).collect()
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// The motors of the devices that the page shows, with the section and the
    /// controller of each.
    fn page_motors(&self, scope: &Scope) -> Vec<(usize, Option<u8>, Motor)> {
        let mut sections = self.declared_sections(scope);
        if let Some((index, chosen)) = self.declared_peripheral(scope, &sections) {
            sections[index] = chosen;
        }
        let pads = self.declared_pads(scope, &sections);
        sections
            .iter()
            .zip(pads)
            .enumerate()
            .flat_map(|(index, (&section, pad))| {
                motors(scope, section)
                    .into_iter()
                    .map(move |motor| (index, pad, motor))
            })
            .collect()
    }

    pub(super) fn vibration_rows(&self, scope: &Scope) -> Vec<Vibration> {
        let config = &self.config.settings;
        let every = stored(config, None);
        let own = scope
            .game
            .as_deref()
            .map(|game| (config.game_options.get(game), stored(config, Some(game))));
        self.page_motors(scope)
            .into_iter()
            .map(|(port, pad, motor)| {
                let global = every.vibration(motor.path, motor.controls.key);
                let (strength, overrides) =
                    own.as_ref().map_or((global, None), |(options, rows)| {
                        let has = options.is_some_and(|options| options.contains_key(&motor.key()));
                        let strength = rows.vibration(motor.path, motor.controls.key);
                        (strength, has.then_some(global))
                    });
                Vibration {
                    port,
                    unit: motor.unit.map(Into::into),
                    strength,
                    overrides,
                    testable: pad.is_some(),
                }
            })
            .collect()
    }

    pub(super) fn edit_vibration(&mut self, scope: &Scope, index: usize, edit: VibrationEdit) {
        let Some((_, pad, motor)) = self.page_motors(scope).into_iter().nth(index) else {
            return;
        };
        match edit {
            VibrationEdit::Strength(strength) => {
                self.store_options(scope, [(motor.key(), strength.to_string())]);
            }
            VibrationEdit::UseGlobal => self.forget_options(scope, &[motor.key()]),
            VibrationEdit::Test => {
                let rows = stored(&self.config.settings, scope.game.as_deref());
                let strength = rows.vibration(motor.path, motor.controls.key);
                let level = |kind| {
                    let has = motor.controls.motors.contains(&kind);
                    scaled_rumble(if has { u16::MAX } else { 0 }, strength)
                };
                if let Some(pad) = pad {
                    self.motors
                        .test(pad, [RumbleMotor::Strong, RumbleMotor::Weak].map(level));
                }
            }
        }
    }
}
