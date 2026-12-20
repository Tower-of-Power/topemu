// SPDX-License-Identifier: MPL-2.0
use top_host_api::{OptionCategory, OptionDef, OptionValue, PortDevice};
use top_libretro_abi as abi;

use super::{PORTS, string};

#[derive(Clone, Default)]
pub(super) struct Registration {
    pub categories: Vec<OptionCategory>,
    pub options: Vec<OptionDef>,
    pub controllers: [Vec<PortDevice>; PORTS],
    pub inputs: Vec<InputDescription>,
    pub subsystems: Vec<SubsystemDescription>,
    pub controllers_registered: bool,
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

/// A subsystem and the content slots it declares.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubsystemDescription {
    pub id: u32,
    pub ident: String,
    pub description: String,
    pub roms: Vec<SubsystemRomDescription>,
}

/// One content slot in a subsystem.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubsystemRomDescription {
    pub description: String,
    pub valid_extensions: String,
    pub need_fullpath: bool,
    pub block_extract: bool,
    pub required: bool,
    pub memory: Vec<SubsystemMemoryDescription>,
}

/// Persistent memory associated with a subsystem content slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubsystemMemoryDescription {
    pub extension: String,
    pub memory_type: u32,
}

fn values(rows: &[abi::CoreOptionValue]) -> Vec<OptionValue> {
    rows.iter()
        .take_while(|value| !value.value.is_null())
        .map(|value| OptionValue {
            key: string(value.value),
            label: string(value.label),
        })
        .collect()
}

// The borrowed table and its elements must be valid for the call.
unsafe fn counted<'a, T>(data: *const T, len: u32) -> Option<&'a [T]> {
    let len = len as usize;
    if len == 0 {
        return Some(&[]);
    }
    if data.is_null() || len > isize::MAX as usize / size_of::<T>() {
        return None;
    }
    // SAFETY: the trusted core lends this counted array for registration.
    Some(unsafe { std::slice::from_raw_parts(data, len) })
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
                values: values(&row.values),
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

    pub unsafe fn options_v0(&mut self, mut data: *const abi::Variable) {
        self.categories.clear();
        self.options.clear();
        // SAFETY: the core lends a null-key-terminated option array.
        while let Some(row) = unsafe { data.as_ref() }.filter(|row| !row.key.is_null()) {
            let spec = string(row.value);
            if let Some((label, choices)) = spec.split_once(';') {
                let mut choices = choices.trim_start().split('|');
                if let Some(default) = choices.next().filter(|value| !value.is_empty()) {
                    self.options.push(OptionDef {
                        key: string(row.key),
                        label: label.to_owned(),
                        description: String::new(),
                        category: None,
                        values: std::iter::once(default)
                            .chain(choices)
                            .map(|value| OptionValue {
                                key: value.to_owned(),
                                label: value.to_owned(),
                            })
                            .collect(),
                        default: default.to_owned(),
                        takes_effect_on_load: false,
                        enhancement: None,
                    });
                }
            }
            // SAFETY: a non-terminator is followed by another row.
            data = unsafe { data.add(1) };
        }
    }

    pub unsafe fn options_v1(&mut self, mut data: *const abi::CoreOptionDefinition) {
        self.categories.clear();
        self.options.clear();
        // SAFETY: the core lends a null-key-terminated option array.
        while let Some(row) = unsafe { data.as_ref() }.filter(|row| !row.key.is_null()) {
            self.options.push(OptionDef {
                key: string(row.key),
                label: string(row.desc),
                description: string(row.info),
                category: None,
                values: values(&row.values),
                default: string(row.default_value),
                takes_effect_on_load: false,
                enhancement: None,
            });
            // SAFETY: a non-terminator is followed by another row.
            data = unsafe { data.add(1) };
        }
    }

    pub unsafe fn subsystems(&mut self, mut data: *const abi::SubsystemInfo) -> bool {
        let mut subsystems = Vec::new();
        // SAFETY: the core lends a null-description-terminated table.
        while let Some(row) = unsafe { data.as_ref() }.filter(|row| !row.desc.is_null()) {
            // SAFETY: all nested tables are borrowed for this call.
            let Some(roms) = (unsafe { counted(row.roms, row.num_roms) }) else {
                return false;
            };
            let mut slots = Vec::new();
            for rom in roms {
                // SAFETY: the same trusted registration owns the memory table.
                let Some(memory) = (unsafe { counted(rom.memory, rom.num_memory) }) else {
                    return false;
                };
                slots.push(SubsystemRomDescription {
                    description: string(rom.desc),
                    valid_extensions: string(rom.valid_extensions),
                    need_fullpath: rom.need_fullpath,
                    block_extract: rom.block_extract,
                    required: rom.required,
                    memory: memory
                        .iter()
                        .map(|region| SubsystemMemoryDescription {
                            extension: string(region.extension),
                            memory_type: region.r#type,
                        })
                        .collect(),
                });
            }
            subsystems.push(SubsystemDescription {
                id: row.id,
                ident: string(row.ident),
                description: string(row.desc),
                roms: slots,
            });
            // SAFETY: a non-terminator is followed by another row.
            data = unsafe { data.add(1) };
        }
        self.subsystems = subsystems;
        true
    }

    pub unsafe fn controllers(&mut self, mut data: *const abi::ControllerInfo) {
        self.controllers_registered = !data.is_null();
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
