// SPDX-License-Identifier: MPL-2.0
//! The Channel F: two hand controllers and the buttons of the panel.

use top_core::channelf::Model;
use top_host_api::{DevicePath, EnhancementClass, OptionDef, OptionValue};
use top_session::channelf::{CHANNELF_HAND, CONSOLE, HAND};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Channelf;

struct Channelf;

pub const MODEL_KEY: &str = "channelf.model";

const MODELS: [(Model, &str, &str); 4] = [
    (Model::FirstNtsc, "ntsc", "Channel F (NTSC)"),
    (Model::SecondNtsc, "system2", "Channel F System II (NTSC)"),
    (Model::FirstPal, "pal", "First generation (PAL)"),
    (Model::SecondPal, "pal2", "Second generation (PAL)"),
];

#[must_use]
pub fn model(value: Option<&str>) -> Model {
    MODELS
        .into_iter()
        .find(|(_, key, _)| Some(*key) == value)
        .map_or(Model::FirstNtsc, |(model, ..)| model)
}

#[must_use]
pub fn model_name(model: Model) -> &'static str {
    MODELS[model as usize].2
}

/// No other device was made for the controller ports.
const HANDS: &[DeviceDecl] = &[DeviceDecl {
    id: CHANNELF_HAND,
    label: "Hand Controller",
    controls: Some(&HAND),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Right controller",
        devices: HANDS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Left controller",
        devices: HANDS,
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console buttons",
            controls: Some(&CONSOLE),
            keys: None,
        }],
    },
];

impl FamilyRuntime for Channelf {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn options(&self) -> Vec<OptionDef> {
        vec![OptionDef {
            key: MODEL_KEY.into(),
            label: "Console".into(),
            description: "System II requires SL90025. Changes take effect on the next launch."
                .into(),
            category: None,
            values: MODELS
                .into_iter()
                .map(|(_, key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: "ntsc".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        }]
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::CoreSession as _;

    use super::{super::check_ports, *};

    #[test]
    fn the_console_option_selects_four_profiles_and_defaults_to_original_ntsc() {
        assert_eq!(model(None), Model::FirstNtsc);
        assert_eq!(model(Some("unknown")), Model::FirstNtsc);
        let options = RUNTIME.options();
        let row = &options[0];
        assert_eq!(row.key, MODEL_KEY);
        assert!(row.takes_effect_on_load);
        assert_eq!(row.values.len(), 4);
        for value in &row.values {
            assert_eq!(model_name(model(Some(&value.key))), value.label);
        }
    }

    #[test]
    fn the_list_is_what_the_session_answers() {
        let mut session = crate::launch::channelf::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for port in &PORTS[..2] {
            let offered = session.ports().devices(port.path.port);
            assert_eq!(offered[0].label, port.devices[0].label);
        }
    }
}
