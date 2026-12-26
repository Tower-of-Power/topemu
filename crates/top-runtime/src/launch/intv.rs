// SPDX-License-Identifier: MPL-2.0
//! Intellivision firmware selection for a desktop or headless launch
//! (ADR-0050). The console runs with the Executive of its model and the
//! graphics ROM only.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use top_content::{
    firmware::{
        Folder, Slot,
        intv::{image, slots},
    },
    intv::{BoardProfile, Firmware, Model, firmware},
};
use top_core::intv::FirmwareIdentity;

/// Why the firmware could not be read. The text names an image by its length
/// and digest and never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// These images were not found.
    Missing(Vec<(Slot, FirmwareIdentity)>),
    /// The file chosen for a slot is not its image, or cannot be read.
    Unusable {
        slot: Slot,
        image: FirmwareIdentity,
        detail: String,
    },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |f: &mut fmt::Formatter<'_>, slot: Slot, image: &FirmwareIdentity| {
            let (key, bytes, sha1) = (slot.key(), image.bytes, image.sha1);
            write!(f, " {key} ({bytes} bytes, SHA-1 {sha1})")
        };
        match self {
            Self::Missing(images) => {
                f.write_str("Missing Intellivision firmware:")?;
                images
                    .iter()
                    .try_for_each(|(slot, image)| name(f, *slot, image))
            }
            Self::Unusable {
                slot,
                image,
                detail,
            } => {
                f.write_str("Unusable Intellivision firmware:")?;
                name(f, *slot, image)?;
                write!(f, ": {detail}")
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// The images a model starts from, each with its slot.
fn images(model: Model) -> Vec<(Slot, FirmwareIdentity)> {
    slots(model)
        .into_iter()
        .filter_map(|slot| Some((slot, *image(slot)?)))
        .collect()
}

/// Read the images of a model: a file chosen for a slot, or else the BIOS
/// folder's. The paths are the Executive's and the graphics ROM's.
///
/// # Errors
/// Lists every image that is missing, or says why a chosen file is refused.
pub fn resolve_firmware<'a>(
    model: Model,
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<(Firmware, Vec<PathBuf>), FirmwareError> {
    let folder = Folder::scan(bios_dir).unwrap_or_default();
    let mut missing = Vec::new();
    let mut files = Vec::new();
    let mut paths = Vec::new();
    for (slot, image) in images(model) {
        let Some(path) = explicit(slot)
            .map(Path::to_owned)
            .or_else(|| folder.detected(slot).map(|dump| dump.path.clone()))
        else {
            missing.push((slot, image));
            continue;
        };
        let bytes = slot.read(&path).map_err(|error| FirmwareError::Unusable {
            slot,
            image,
            detail: error.to_string(),
        })?;
        files.push(bytes);
        paths.push(path);
    }
    if !missing.is_empty() {
        return Err(FirmwareError::Missing(missing));
    }
    let files: Vec<&[u8]> = files.iter().map(Vec::as_slice).collect();
    let profile = BoardProfile {
        model,
        ..BoardProfile::default()
    };
    // Each slot has verified its image, so the model has all it needs.
    firmware(profile, &files)
        .map(|firmware| (firmware, paths))
        .map_err(|_| FirmwareError::Missing(images(model)))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::num::NonZeroU64;

    use top_host_api::{CoreSession as _, DevicePath, KeySet};
    use top_session::intv::{IntvBoot, IntvSession};

    use super::*;
    use crate::input::{Button, Control, ControlChange, Input, InputProvider, declared_devices};

    #[test]
    fn a_refusal_names_the_images_of_the_model_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            let error = resolve_firmware(model, |_| None, dir.path()).unwrap_err();
            assert_eq!(error, FirmwareError::Missing(images(model)));
            assert_eq!(images(model).len(), 2);
            for (_, image) in images(model) {
                assert!(error.to_string().contains(image.sha1));
                assert!(error.to_string().contains(&image.bytes.to_string()));
            }
        }

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let model = Model::default();
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; 0x800]).unwrap();
        assert_eq!(
            resolve_firmware(model, |_| None, dir.path()).unwrap_err(),
            FirmwareError::Missing(images(model))
        );
        let grom = |slot| (slot == Slot::IntvGrom).then_some(path.as_path());
        let error = resolve_firmware(model, grom, dir.path()).unwrap_err();
        let slot = Slot::IntvGrom;
        assert!(matches!(&error, FirmwareError::Unusable { slot: of, .. } if *of == slot));
        assert!(!error.to_string().contains("private-name"), "{error}");
    }

    /// What a player holds down.
    struct Held(Vec<Control>);

    impl InputProvider for Held {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for control in self.0.drain(..) {
                change(ControlChange {
                    control,
                    pressed: true,
                });
            }
        }
    }

    pub(crate) fn session() -> IntvSession {
        let boot = IntvBoot {
            profile: BoardProfile::default(),
            firmware: Firmware {
                executive: vec![0; 0x1000].into(),
                grom: vec![0; 0x800].into(),
                extension: None,
            },
            cartridge: None,
        };
        IntvSession::boot(boot, NonZeroU64::MIN).unwrap()
    }

    /// One field of a player who holds these controls and nothing else.
    fn hold(session: &mut IntvSession, held: Vec<Control>) {
        let mut input = Input::new(Held(held), Vec::new());
        input.observe_declared(&declared_devices(session.ports()));
        let cut = session.cut();
        input
            .latch(0, cut, [None; 2], |event| session.push_event(event))
            .unwrap();
    }

    #[test]
    fn keys_and_a_direction_pad_drive_the_hand_controllers_without_a_table_here() {
        let mut session = session();
        let mut hold = |held| {
            hold(&mut session, held);
            [0, 1].map(|port| {
                let state = session.ports().device_state(DevicePath::port(port));
                let state = state.unwrap();
                ([state.axes[0], state.axes[1]], state.actions)
            })
        };
        let rest = ([0, 0], 0);
        // Up, right and the B button: both ends, so the north-east diagonal.
        let up_right = ([90, -90], 1);
        let keys = [0x52, 0x4f, 0x16].map(Control::Key);
        assert_eq!(hold(keys.into()), [up_right, rest]);
        let pad = [Button::Up, Button::Right, Button::B];
        let second = pad.map(|button| Control::Gamepad(1, button));
        assert_eq!(hold(second.into()), [rest, up_right]);
        // The top, bottom left and bottom right buttons of each player.
        for (keys, action) in [([0x04, 0x11], 1), ([0x16, 0x10], 0), ([0x07, 0x37], 8)] {
            let pressed = ([0, 0], 1 << action);
            assert_eq!(hold(keys.map(Control::Key).into()), [pressed; 2]);
        }
    }

    #[test]
    fn the_number_row_and_the_numeric_keypad_play_one_keypad_each() {
        let mut session = session();
        // `1` to `9`, `[`, `0` and `]`, and the same places of the numeric
        // keypad, in the order of the console's keys.
        let row = (0x1e..=0x26).chain([0x2f, 0x27, 0x30]);
        let numeric = (0x59..=0x61).chain([0x55, 0x62, 0x58]);
        let columns = [row.collect::<Vec<u16>>(), numeric.collect()];
        for (port, column) in columns.iter().enumerate() {
            for (code, usage) in (0..).zip(column) {
                hold(&mut session, vec![Control::Key(*usage)]);
                let mut expected = [Some(KeySet::EMPTY); 2];
                expected[port] = Some(KeySet::EMPTY.with(code));
                let held = [0, 1].map(|port| session.ports().key_state(DevicePath::port(port)));
                assert_eq!(held, expected, "{usage:#x}");
            }
        }
    }
}
