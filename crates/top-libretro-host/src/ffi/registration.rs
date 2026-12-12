// SPDX-License-Identifier: MPL-2.0
use top_host_api::{OptionCategory, OptionDef, OptionValue, PortDevice};
use top_libretro_abi as abi;

use super::{PORTS, string};

#[derive(Default)]
pub(super) struct Registration {
    pub categories: Vec<OptionCategory>,
    pub options: Vec<OptionDef>,
    pub controllers: [Vec<PortDevice>; PORTS],
    pub inputs: Vec<InputDescription>,
}

/// A name supplied by the core for one `RetroPad` control.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InputDescription {
    pub port: u32,
    pub device: u32,
    pub index: u32,
    pub id: u32,
    pub label: String,
}

impl Registration {
    pub unsafe fn options(&mut self, data: *const abi::CoreOptionsV2) {
        // SAFETY: the trusted core supplies the two terminated arrays in the
        // published v2 structure. Copy strings before returning to the core.
        let Some(data) = (unsafe { data.as_ref() }) else {
            self.categories.clear();
            self.options.clear();
            return;
        };
        let mut categories = Vec::new();
        let mut options = Vec::new();
        let mut category = data.categories.cast_const();
        while let Some(row) = unsafe { category.as_ref() }.filter(|row| !row.key.is_null()) {
            categories.push(OptionCategory {
                key: string(row.key),
                label: string(row.desc),
                description: string(row.info),
            });
            // SAFETY: a non-terminator is followed by another row.
            category = unsafe { category.add(1) };
        }
        let mut definition = data.definitions.cast_const();
        while let Some(row) = unsafe { definition.as_ref() }.filter(|row| !row.key.is_null()) {
            options.push(OptionDef {
                key: string(row.key),
                label: string(row.desc),
                description: string(row.info),
                category: (!row.category_key.is_null()).then(|| string(row.category_key)),
                values: row
                    .values
                    .iter()
                    .take_while(|value| !value.value.is_null())
                    .map(|value| OptionValue {
                        key: string(value.value),
                        label: string(value.label),
                    })
                    .collect(),
                default: string(row.default_value),
                // libretro exposes this information as prose only.
                takes_effect_on_load: false,
                enhancement: None,
            });
            // SAFETY: a non-terminator is followed by another row.
            definition = unsafe { definition.add(1) };
        }
        self.categories = categories;
        self.options = options;
    }

    pub unsafe fn controllers(&mut self, mut data: *const abi::ControllerInfo) {
        self.controllers = Default::default();
        for port in &mut self.controllers {
            // SAFETY: the trusted core's array has a zero terminator.
            let Some(info) = (unsafe { data.as_ref() }).filter(|row| !row.types.is_null()) else {
                break;
            };
            // SAFETY: the core lends the advertised records for this call.
            let types = unsafe { std::slice::from_raw_parts(info.types, info.num_types as usize) };
            port.extend(types.iter().map(|row| PortDevice {
                id: row.id,
                label: string(row.desc),
            }));
            // SAFETY: a non-terminator is followed by another row.
            data = unsafe { data.add(1) };
        }
    }

    pub unsafe fn inputs(&mut self, mut data: *const abi::InputDescriptor) {
        self.inputs.clear();
        // SAFETY: the trusted core's array terminates with a null description.
        while let Some(row) = unsafe { data.as_ref() }.filter(|row| !row.description.is_null()) {
            self.inputs.push(InputDescription {
                port: row.port,
                device: row.device,
                index: row.index,
                id: row.id,
                label: string(row.description),
            });
            // SAFETY: a non-terminator is followed by another row.
            data = unsafe { data.add(1) };
        }
    }
}
