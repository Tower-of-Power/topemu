// SPDX-License-Identifier: MPL-2.0
//! Intellivision firmware selection for a desktop or headless launch
//! (ADR-0050). A model selects its Executive. The GROM and the optional
//! Intellivoice resident ROM are common to all three consoles.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use top_content::{
    firmware::{
        Folder, Slot,
        intv::{image, slots},
    },
    intv::{BoardProfile, Firmware, firmware},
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

/// Launch media with their verified slots for the diagnostic log.
#[derive(Clone, Debug)]
pub struct ResolvedFirmware {
    pub console: Firmware,
    pub speech_rom: Option<Box<[u8]>>,
    pub paths: Vec<(Slot, PathBuf)>,
}

fn images(profile: BoardProfile) -> Vec<(Slot, FirmwareIdentity)> {
    slots(profile.model)
        .into_iter()
        .chain(profile.voice.then_some(Slot::IntvSpeech))
        .filter_map(|slot| Some((slot, *image(slot)?)))
        .collect()
}

/// Read only the slots connected at power-on. An explicit selection takes
/// precedence over a file identified in the BIOS folder.
///
/// # Errors
/// Lists every image that is missing, or says why a chosen file is refused.
pub fn resolve_firmware<'a>(
    profile: BoardProfile,
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<ResolvedFirmware, FirmwareError> {
    let folder = Folder::scan(bios_dir).unwrap_or_default();
    let mut missing = Vec::new();
    let mut files = Vec::new();
    let mut paths = Vec::new();
    let mut speech_rom = None;
    for (slot, image) in images(profile) {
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
        if slot == Slot::IntvSpeech {
            speech_rom = Some(bytes.into_boxed_slice());
        } else {
            files.push(bytes);
        }
        paths.push((slot, path));
    }
    if !missing.is_empty() {
        return Err(FirmwareError::Missing(missing));
    }
    let files: Vec<&[u8]> = files.iter().map(Vec::as_slice).collect();
    let console = firmware(profile, &files).map_err(|_| FirmwareError::Missing(images(profile)))?;
    Ok(ResolvedFirmware {
        console,
        speech_rom,
        paths,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::num::NonZeroU64;

    use top_content::intv::Model;
    use top_host_api::{CoreSession as _, DevicePath, KeySet};
    use top_session::intv::{IntvBoot, IntvSession};

    use super::*;
    use crate::input::{Button, Control, ControlChange, Input, InputProvider, declared_devices};

    #[test]
    fn a_refusal_names_the_images_of_the_model_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            let profile = BoardProfile {
                model,
                ..BoardProfile::default()
            };
            let error = resolve_firmware(profile, |_| None, dir.path()).unwrap_err();
            assert_eq!(error, FirmwareError::Missing(images(profile)));
            assert_eq!(images(profile).len(), 2);
            for (_, image) in images(profile) {
                assert!(error.to_string().contains(image.sha1));
                assert!(error.to_string().contains(&image.bytes.to_string()));
            }
        }

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let profile = BoardProfile::default();
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; 0x800]).unwrap();
        assert_eq!(
            resolve_firmware(profile, |_| None, dir.path()).unwrap_err(),
            FirmwareError::Missing(images(profile))
        );
        let grom = |slot| (slot == Slot::IntvGrom).then_some(path.as_path());
        let error = resolve_firmware(profile, grom, dir.path()).unwrap_err();
        let slot = Slot::IntvGrom;
        assert!(matches!(&error, FirmwareError::Unusable { slot: of, .. } if *of == slot));
        assert!(!error.to_string().contains("private-name"), "{error}");
    }

    #[test]
    fn intellivoice_checks_its_own_digest_only_when_attached() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, [0; 2048]).unwrap();
        let speech = Slot::IntvSpeech;
        let explicit = |slot| (slot == speech).then_some(path.as_path());
        let stock = BoardProfile::default();
        assert_eq!(
            resolve_firmware(stock, explicit, dir.path()).unwrap_err(),
            FirmwareError::Missing(images(stock))
        );
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            let profile = BoardProfile {
                model,
                voice: true,
                ..stock
            };
            let error = resolve_firmware(profile, |_| None, dir.path()).unwrap_err();
            assert_eq!(error, FirmwareError::Missing(images(profile)));
            assert!(
                error
                    .to_string()
                    .contains("618563e512ff5665183664f52270fa9606c9d289")
            );
            let error = resolve_firmware(profile, explicit, dir.path()).unwrap_err();
            assert!(matches!(&error, FirmwareError::Unusable { slot, .. } if *slot == speech));
            assert!(!error.to_string().contains("private-name"));
        }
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
            units: top_core::intv::Units::default(),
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
