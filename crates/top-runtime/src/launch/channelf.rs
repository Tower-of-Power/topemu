// SPDX-License-Identifier: MPL-2.0
//! Channel F firmware selection for a desktop or headless launch (ADR-0049
//! §8). The console needs both of its firmware chips.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use top_content::firmware::{
    Folder, Slot,
    channelf::{self, SLOTS},
};
use top_core::channelf::{Firmware, Model};

/// Why the firmware could not be read. The text names the images by length
/// and digest and never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// No image was found for these chips.
    Missing { model: Model, slots: Vec<Slot> },
    /// The file chosen for a chip is not one of its images, or cannot be read.
    Unusable {
        model: Model,
        slot: Slot,
        detail: String,
    },
}

/// The images a chip takes, without a word to translate:
/// `SL31253 (SHA-1 ...) / SL90025 (SHA-1 ...)`.
#[must_use]
pub fn accepted(model: Model, slot: Slot) -> String {
    let images: Vec<_> = channelf::accepted(model, slot)
        .map(|image| format!("{} (SHA-1 {})", image.name, image.sha1))
        .collect();
    images.join(" / ")
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |f: &mut fmt::Formatter<'_>, model: Model, slot: Slot| {
            let (key, bytes) = (slot.key(), slot.size());
            write!(f, " {key} ({bytes} bytes, {})", accepted(model, slot))
        };
        match self {
            Self::Missing { model, slots } => {
                f.write_str("Missing Channel F firmware:")?;
                slots.iter().try_for_each(|&slot| name(f, *model, slot))
            }
            Self::Unusable {
                model,
                slot,
                detail,
            } => {
                f.write_str("Unusable Channel F firmware:")?;
                name(f, *model, *slot)?;
                write!(f, ": {detail}")
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// Read the two chips: a file chosen for a slot, or else the BIOS folder's.
/// The paths are in the order of [`SLOTS`].
///
/// # Errors
/// Lists every chip without an image, or says why a chosen file is refused.
pub fn resolve_firmware<'a>(
    model: Model,
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<(Firmware, [PathBuf; 2]), FirmwareError> {
    let folder = Folder::scan(bios_dir).unwrap_or_default();
    let paths = SLOTS.map(|slot| {
        explicit(slot)
            .map(Path::to_owned)
            .or_else(|| channelf::detected(&folder, model, slot).map(|dump| dump.path.clone()))
    });
    let [Some(first), Some(second)] = paths else {
        let missing = SLOTS.into_iter().zip(paths);
        return Err(FirmwareError::Missing {
            model,
            slots: missing
                .filter_map(|(slot, path)| path.is_none().then_some(slot))
                .collect(),
        });
    };
    let read = |slot: Slot, path: &Path| {
        let (bytes, dump) =
            slot.read_identified(path)
                .map_err(|error| FirmwareError::Unusable {
                    model,
                    slot,
                    detail: error.to_string(),
                })?;
        if !channelf::accepted(model, slot).any(|image| image.sha1 == dump.sha1) {
            return Err(FirmwareError::Unusable {
                model,
                slot,
                detail: format!("SHA-1 {}", dump.sha1),
            });
        }
        Ok(bytes)
    };
    let chips = [read(SLOTS[0], &first)?, read(SLOTS[1], &second)?];
    // Each slot has verified its image, so the console takes both.
    Firmware::new(Some(&chips[0]), Some(&chips[1]))
        .map(|firmware| (firmware, [first, second]))
        .map_err(|_| FirmwareError::Missing {
            model,
            slots: SLOTS.to_vec(),
        })
}

/// Select the recorded console without changing the user's settings. Use
/// only the staged chips and known images in the local BIOS folder. The
/// driver checks the full manifest against the powered machine before play.
///
/// # Errors
/// Refuses a damaged manifest, a different system, unknown model tags or
/// a firmware pair that cannot be found.
pub fn from_movie(
    movie: &crate::movie::BenchMovie,
    selected: &Firmware,
    first_path: &Path,
    bios_dir: &Path,
) -> std::io::Result<(Model, Firmware, PathBuf)> {
    use crate::movie::{Mismatch, check_digests};
    use std::io::Error;
    use top_workbench::{DigestScheme, Manifest, Medium};

    let unsupported = || Error::other(Mismatch::Consoles);
    let Manifest::Bound { identity, seats } = &movie.manifest else {
        return Err(unsupported());
    };
    let [seat] = &seats[..] else {
        return Err(unsupported());
    };
    let [console] = &seat.consoles[..] else {
        return Err(unsupported());
    };
    if identity.seats.len() != 1 || seat.law.core != "channelf" || console.name != "channelf" {
        return Err(unsupported());
    }
    check_digests(&movie.manifest).map_err(Error::other)?;
    let [(key, geometry)] = &console.boot[..] else {
        return Err(unsupported());
    };
    if key != "geometry" || geometry.len() != 6 {
        return Err(unsupported());
    }
    let model = [
        Model::FirstNtsc,
        Model::SecondNtsc,
        Model::FirstPal,
        Model::SecondPal,
    ]
    .into_iter()
    .find(|model| *model as u8 == geometry[0])
    .ok_or_else(|| Error::other(Mismatch::Boot(key.clone())))?;
    let [first, second] = &console.firmware[..] else {
        return Err(unsupported());
    };
    let matches = |slot: Slot, chip: &Medium, (digest, size): ([u8; 32], u64)| {
        chip.role == slot.key()
            && chip.scheme == DigestScheme::Sha256
            && chip.digest == digest
            && chip.size == size
    };
    let missing = |slot: Slot| Error::other(Mismatch::Firmware(slot.key().into()));
    let [one, two] = selected.media();
    if !matches(SLOTS[1], second, two) {
        return Err(missing(SLOTS[1]));
    }
    if matches(SLOTS[0], first, one) {
        return Ok((model, selected.clone(), first_path.to_owned()));
    }
    let folder = Folder::scan(bios_dir).map_err(|_| missing(SLOTS[0]))?;
    for dump in folder.candidates(SLOTS[0]) {
        if !channelf::accepted(model, SLOTS[0]).any(|image| image.sha1 == dump.sha1) {
            continue;
        }
        if let Ok((bytes, _)) = SLOTS[0].read_identified(&dump.path)
            && let Ok(pair) = selected.with_first(&bytes)
            && matches(SLOTS[0], first, pair.media()[0])
        {
            return Ok((model, pair, dump.path.clone()));
        }
    }
    Err(missing(SLOTS[0]))
}

/// Bind replay to the same hardware and media as a state file (ADR-0042).
/// The cartridge digest covers the resolved payload. Geometry also binds
/// the board type and RAM range, including for two identical payloads.
pub(crate) fn console(machine: &top_core::channelf::Machine) -> top_workbench::Console {
    use top_workbench::{Console, DigestScheme, Medium};

    let [first, second, cart] = machine.media();
    let medium = |role: &str, (digest, size)| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest,
        size,
    };
    Console {
        name: "channelf".into(),
        media: (cart.1 != 0)
            .then(|| medium("cartridge", cart))
            .into_iter()
            .collect(),
        firmware: vec![
            medium(SLOTS[0].key(), first),
            medium(SLOTS[1].key(), second),
        ],
        boot: vec![("geometry".into(), machine.geometry().into())],
        ..Console::default()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        num::NonZeroU64,
        sync::{Arc, Mutex},
    };

    use top_content::firmware::channelf::images;
    use top_host_api::{
        CoreSession as _, DevicePath, ExecutionPhase, FrameOutputs, RunControl, RunOutcome,
        VideoOut,
    };
    use top_session::channelf::{ChannelFBoot, ChannelFSession};

    use super::*;
    use crate::input::{Button, Control, ControlChange, Input, InputProvider, declared_devices};

    #[test]
    fn a_refusal_names_every_image_a_chip_takes() {
        let model = Model::FirstNtsc;
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_firmware(model, |_| None, dir.path()).err().unwrap();
        assert_eq!(
            error,
            FirmwareError::Missing {
                model,
                slots: SLOTS.to_vec()
            }
        );
        let text = error.to_string();
        for image in SLOTS.into_iter().flat_map(images) {
            assert!(text.contains(image.sha1) && text.contains(image.name));
        }
        assert!(text.contains("1024 bytes"));

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, [0; 1024]).unwrap();
        assert_eq!(
            resolve_firmware(model, |_| None, dir.path()).err().unwrap(),
            FirmwareError::Missing {
                model,
                slots: SLOTS.to_vec()
            }
        );
        let [first, second] = SLOTS;
        let one = |slot| (slot == first).then_some(path.as_path());
        assert_eq!(
            resolve_firmware(model, one, dir.path()).err().unwrap(),
            FirmwareError::Missing {
                model,
                slots: vec![second]
            }
        );
        let error = resolve_firmware(model, |_| Some(path.as_path()), dir.path())
            .err()
            .unwrap();
        assert!(matches!(&error, FirmwareError::Unusable { slot, .. } if *slot == first));
        assert!(!error.to_string().contains("private-name"), "{error}");
    }

    #[test]
    fn system_ii_diagnostics_only_offer_sl90025_and_sl31254() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_firmware(Model::SecondNtsc, |_| None, dir.path())
            .err()
            .unwrap();
        let detail = error.to_string();
        assert!(detail.contains("SL90025") && detail.contains("SL31254"));
        assert!(!detail.contains("SL31253"));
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

    /// A console that runs no-operations in place of its firmware.
    pub(crate) fn session() -> ChannelFSession {
        let boot = ChannelFBoot {
            model: Model::FirstNtsc,
            firmware: Firmware::authored(&[]),
            cartridge: None,
        };
        ChannelFSession::boot(boot, NonZeroU64::MIN).unwrap()
    }

    #[test]
    fn a_pad_plays_the_controllers_and_the_panel_without_a_table_here() {
        let mut session = session();
        let mut hold = |held: Vec<Control>| {
            let mut input = Input::new(Held(held), Vec::new());
            input.observe_declared(&declared_devices(session.ports()));
            let cut = session.cut();
            input
                .latch(0, cut, [None; 2], |event| session.push_event(event))
                .unwrap();
            [
                DevicePath::port(0),
                DevicePath::port(1),
                DevicePath::CONSOLE,
            ]
            .map(|path| session.ports().device_state(path).unwrap().actions)
        };
        for (button, action) in [(Button::Up, 4), (Button::Right, 7)] {
            for player in 0..2 {
                let mut expected = [0; 3];
                expected[usize::from(player)] = 1 << action;
                assert_eq!(hold(vec![Control::Gamepad(player, button)]), expected);
            }
        }
        // The first player's Start button is the panel's.
        let start = hold(vec![Control::Gamepad(0, Button::Start)]);
        assert_eq!(start, [0, 0, 1 << 3]);
    }

    /// What the player does at the desk, as the desktop reports it.
    #[derive(Clone, Default)]
    struct Desk(Arc<Mutex<Vec<ControlChange>>>);

    impl Desk {
        fn set(&self, control: Control, pressed: bool) {
            let change = ControlChange { control, pressed };
            self.0.lock().unwrap().push(change);
        }
    }

    impl InputProvider for Desk {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            self.0.lock().unwrap().drain(..).for_each(change);
        }
    }

    struct Discard;

    impl top_host_api::AudioSink for Discard {
        fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
    }

    impl top_host_api::EffectSink for Discard {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    /// A field, with the input that the runtime latches before it.
    fn field(session: &mut ChannelFSession, input: &mut Input, turn: u64) -> Vec<u8> {
        input.observe_declared(&declared_devices(session.ports()));
        let cut = session.cut();
        input
            .latch(turn, cut, [None; 2], |event| session.push_event(event))
            .unwrap();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        let control = RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        assert!(matches!(
            session.run_frame(control, &mut out),
            RunOutcome::FrameDone
        ));
        let VideoOut::Software(frame) = out.video else {
            panic!("no picture");
        };
        frame.pixels.to_vec()
    }

    /// The real firmware waits at its first prompt for a button of the panel. It
    /// sees each of the four from the default keys, from the first controller
    /// and from a click, and nothing of a hand controller. Time and Mode start
    /// its two games; Hold and Start have none, so it clears the picture and
    /// asks again. The files come from `$TOP_CORPUS_DIR/bios/channel-f`; without
    /// them the test is skipped.
    #[test]
    fn the_default_controls_leave_the_prompt_of_the_real_firmware() {
        /// The prompt is complete before this field.
        const PRESS: u64 = 90;

        let folder = std::env::var_os("TOP_CORPUS_DIR")
            .map(|corpus| Path::new(&corpus).join("bios/channel-f"));
        let Some((firmware, _)) =
            folder.and_then(|folder| resolve_firmware(Model::FirstNtsc, |_| None, &folder).ok())
        else {
            eprintln!("skipped: no Channel F firmware in TOP_CORPUS_DIR");
            return;
        };
        // Whether the picture changes after `press`, which lasts one field.
        let reacts = |press: &dyn Fn(&Desk, &mut Input, bool)| {
            let boot = ChannelFBoot {
                model: Model::FirstNtsc,
                firmware: firmware.clone(),
                cartridge: None,
            };
            let mut session = ChannelFSession::boot(boot, NonZeroU64::MIN).unwrap();
            let desk = Desk::default();
            let mut input = Input::new(desk.clone(), Vec::new());
            let mut prompt = Vec::new();
            for turn in 0..PRESS {
                prompt = field(&mut session, &mut input, turn);
            }
            press(&desk, &mut input, true);
            (PRESS..PRESS + 60).any(|turn| {
                let picture = field(&mut session, &mut input, turn);
                if turn == PRESS {
                    press(&desk, &mut input, false);
                }
                picture != prompt
            })
        };
        let holds = |control| reacts(&|desk, _, down| desk.set(control, down));
        let pad = |button| Control::Gamepad(0, button);
        // Time, Mode, Hold and Start: A, W, R and Enter.
        for control in [0x04, 0x1a, 0x15, 0x28]
            .map(Control::Key)
            .into_iter()
            .chain([Button::Y, Button::X, Button::Select, Button::Start].map(pad))
        {
            assert!(holds(control), "{control:?} does nothing");
        }
        assert!(reacts(&|_, input, down| if down {
            input.set_control(DevicePath::CONSOLE, "time", 1);
        }));
        // J is Left on the second player's hand controller.
        for control in [
            Control::Key(0x0d),
            Control::Gamepad(1, Button::Left),
            pad(Button::B),
        ] {
            assert!(!holds(control), "{control:?} does something");
        }
    }
}
