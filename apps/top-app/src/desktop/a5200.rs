// SPDX-License-Identifier: MPL-2.0
//! The controller screens of a running game: the on-screen keypad and the
//! player's picture over it (Atari 5200, Jaguar and the keyboard of the
//! Odyssey²), and the 5200's joystick calibration.

use std::{
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::mpsc,
};

use top_host_api::{DeviceKeys, DevicePath, KeySet, a5200::Profile};
use top_i18n::t;
use top_runtime::{
    Command,
    family::FAMILIES,
    input::{self, A5200_JACKS, A5200Method, Layout, StickCalibration},
};
use top_session::{
    A5200_KEYPAD, jag::KEYPAD as JAG_KEYPAD, odyssey2::KEYBOARD as ODYSSEY2_KEYBOARD,
};
use top_ui::{
    ColorImage, TextureHandle, TextureOptions, Ui,
    calibration::{Calibration, CalibrationAction, CalibrationModel},
    keypad::{Keypad, KeypadAction, KeypadModel},
    shell::ShellCommand,
};

use super::{Desktop, declared_controls::plugged_keys};
use crate::launch::a5200 as launch;

/// The largest picture file read, and the largest side drawn from it.
const PICTURE_BYTES: u64 = 16 * 1024 * 1024;
const PICTURE_SIDE: u32 = 4096;

/// What a running Atari 5200 game fixed when it started.
#[derive(Clone, Copy, Debug)]
pub(super) struct A5200Running {
    /// The controllers in the jacks.
    pub profiles: [Profile; A5200_JACKS],
    /// The catalogue's key names for the game.
    pub labels: Option<&'static str>,
}

impl A5200Running {
    fn ports(&self) -> Vec<DevicePath> {
        (0..)
            .zip(self.profiles)
            .filter_map(|(port, profile)| {
                (profile != Profile::Disconnected).then_some(DevicePath::port(port))
            })
            .collect()
    }
}

/// The player's picture as last loaded.
struct Picture {
    path: PathBuf,
    loaded: Result<TextureHandle, String>,
}

/// The per-game option naming the player's picture above a Jaguar keypad.
const JAG_OVERLAY_KEY: &str = "jag_keypad_overlay";
/// The same for the Odyssey² keyboard, whose games came with overlays.
const ODYSSEY2_OVERLAY_KEY: &str = "odyssey2_keyboard_overlay";

/// The games that have a panel of keys on screen. The first three still have a
/// command of their own to the runtime (ADR-0067 step 4a).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum KeypadKind {
    Atari5200,
    Jaguar,
    /// The keyboard is part of the console.
    Odyssey2,
    /// A family that declares its ports, with the keys of its first device.
    Declared(&'static DeviceKeys),
}

impl KeypadKind {
    const fn keys(self) -> &'static DeviceKeys {
        match self {
            Self::Atari5200 => &A5200_KEYPAD,
            Self::Jaguar => &JAG_KEYPAD,
            Self::Odyssey2 => &ODYSSEY2_KEYBOARD,
            Self::Declared(keys) => keys,
        }
    }

    /// The option with the player's picture (ADR-0067 C3).
    fn overlay_key(self) -> String {
        match self {
            Self::Atari5200 => launch::OVERLAY_KEY.into(),
            Self::Jaguar => JAG_OVERLAY_KEY.into(),
            Self::Odyssey2 => ODYSSEY2_OVERLAY_KEY.into(),
            Self::Declared(keys) => format!("card.{}", keys.key),
        }
    }
}

/// The panel of a running game: the devices with keys, and the catalogue's
/// names for them.
type RunningKeypad = (
    KeypadKind,
    Vec<(DevicePath, &'static DeviceKeys)>,
    Option<&'static str>,
);

/// The jack a path names. These controllers sit directly in the console.
fn jack(path: DevicePath) -> u8 {
    u8::try_from(path.port).unwrap_or(0)
}

/// The runtime command for the keys held on screen. No code of the three older
/// panels is above 63, and none of a 5200 or Jaguar keypad above 15.
pub(super) fn keys_command(kind: KeypadKind, path: DevicePath, down: KeySet) -> Command {
    let port = jack(path);
    let [keys, ..] = down.0;
    let pad = u16::try_from(keys).unwrap_or(0);
    match kind {
        KeypadKind::Atari5200 => Command::A5200Keypad { port, keys: pad },
        KeypadKind::Jaguar => Command::JagKeypad { port, keys: pad },
        KeypadKind::Odyssey2 => Command::Odyssey2Keyboard(keys),
        KeypadKind::Declared(_) => Command::PanelKeys { path, down },
    }
}

impl super::Running {
    /// The Jaguar ports whose controller has a keypad: the pad, Team Tap and
    /// the two rotaries.
    fn jag_keypad_ports(&self) -> Vec<DevicePath> {
        if self.family != top_content::Family::Jaguar {
            return Vec::new();
        }
        let status = self.core.runtime.status();
        (0..)
            .zip([status.port_one_device, status.port_two_device])
            .filter_map(|(port, device)| {
                (1..=4)
                    .contains(&device.unwrap_or_default())
                    .then_some(DevicePath::port(port))
            })
            .collect()
    }

    /// The keypad this game's controllers have, and the places that have it.
    pub(super) fn keypad(&self) -> Option<RunningKeypad> {
        let of = |kind: KeypadKind, ports: Vec<DevicePath>, labels| {
            let devices = ports.into_iter().map(|path| (path, kind.keys())).collect();
            Some((kind, devices, labels))
        };
        if let Some(running) = self.a5200 {
            return of(KeypadKind::Atari5200, running.ports(), running.labels);
        }
        if self.family == top_content::Family::Odyssey2 {
            return of(KeypadKind::Odyssey2, vec![DevicePath::port(0)], None);
        }
        if self.family == top_content::Family::Jaguar {
            return of(KeypadKind::Jaguar, self.jag_keypad_ports(), None);
        }
        let (_, family) = FAMILIES
            .iter()
            .find(|(family, _)| *family == self.family && self.hosted.is_none())?;
        let status = self.core.runtime.status();
        let devices = plugged_keys(
            family.ports(),
            [status.port_one_device, status.port_two_device],
        );
        let &(_, keys) = devices.first()?;
        Some((KeypadKind::Declared(keys), devices, None))
    }
}

/// The screens' state. A closed or replaced game starts it over.
#[derive(Default)]
pub(super) struct A5200Desk {
    pub keypad: Keypad,
    calibration: Option<(u8, Calibration)>,
    picture: Option<Picture>,
    choose_picture: bool,
    picker: Option<mpsc::Receiver<io::Result<Option<PathBuf>>>>,
}

/// What a pass of the screens reads.
pub(super) struct A5200Model {
    devices: Vec<(DevicePath, &'static DeviceKeys)>,
    /// The game's controllers have a stick to calibrate.
    calibrate: bool,
    labels: Option<&'static str>,
    picture: Option<PathBuf>,
    /// The raw position of the stick being calibrated.
    position: [i16; 2],
}

/// What the screens asked for in a pass.
#[derive(Default)]
pub(super) struct A5200Actions {
    keypad: Vec<KeypadAction>,
    calibration: Option<(u8, CalibrationAction)>,
}

impl A5200Desk {
    /// A window of these screens is open: Escape and the quick menu button
    /// are its own.
    pub(super) const fn is_open(&self) -> bool {
        self.keypad.is_open() || self.calibration.is_some()
    }

    /// Calibration is a dialog: the game gets no keys while it is up.
    pub(super) const fn modal(&self) -> bool {
        self.calibration.is_some()
    }

    /// Whether the controllers move in the interface.
    pub(super) const fn takes_pad(&self) -> bool {
        self.keypad.takes_pad() || self.calibration.is_some()
    }

    /// Run a menu command. Returns keys the game must be told about.
    pub(super) fn command(&mut self, command: &ShellCommand) -> Option<KeypadAction> {
        match command {
            ShellCommand::ToggleKeypad if self.keypad.is_open() => return self.keypad.close(),
            ShellCommand::ToggleKeypad => self.keypad.open(false),
            ShellCommand::OpenKeypadForPad => self.keypad.open(true),
            ShellCommand::CalibrateStick => {
                // The port the open keypad shows, else the first one.
                let port = if self.keypad.is_open() {
                    jack(self.keypad.path())
                } else {
                    0
                };
                return self.calibrate(port);
            }
            _ => {}
        }
        None
    }

    fn calibrate(&mut self, port: u8) -> Option<KeypadAction> {
        self.calibration = Some((port, Calibration::default()));
        self.keypad.close()
    }

    /// Draw the open screens.
    pub(super) fn show(&mut self, ui: &Ui, model: &A5200Model) -> A5200Actions {
        let mut actions = A5200Actions::default();
        if let Some((port, calibration)) = &mut self.calibration {
            let port = *port;
            actions.calibration = calibration
                .show(
                    ui,
                    CalibrationModel {
                        port,
                        position: model.position,
                        least_travel: StickCalibration::MIN_TRAVEL,
                    },
                )
                .map(|action| (port, action));
        }
        if self.keypad.is_open() {
            self.load_picture(ui, model.picture.as_deref());
            let (picture, problem) = match &self.picture {
                Some(picture) => match &picture.loaded {
                    Ok(texture) => (Some(texture), None),
                    Err(problem) => (None, Some(problem.as_str())),
                },
                None => (None, None),
            };
            actions.keypad = self.keypad.show(
                ui.ctx(),
                &KeypadModel {
                    devices: &model.devices,
                    labels: model.labels,
                    picture,
                    picture_problem: problem,
                    calibrate: model.calibrate,
                },
            );
        }
        actions
    }

    /// Read the chosen picture once per choice.
    fn load_picture(&mut self, ui: &Ui, path: Option<&Path>) {
        let Some(path) = path else {
            self.picture = None;
            return;
        };
        if self
            .picture
            .as_ref()
            .is_some_and(|picture| picture.path == path)
        {
            return;
        }
        let loaded = read_picture(path)
            .map(|image| {
                ui.ctx()
                    .load_texture("a5200 keypad picture", image, TextureOptions::default())
            })
            .ok_or_else(|| t!("keypad-picture-unreadable"));
        self.picture = Some(Picture {
            path: path.to_owned(),
            loaded,
        });
    }
}

/// A PNG file as a picture, or `None` when it cannot be shown.
pub(super) fn read_picture(path: &Path) -> Option<ColorImage> {
    let file = std::fs::metadata(path).ok()?;
    if !file.is_file() || file.len() > PICTURE_BYTES {
        return None;
    }
    decode_picture(&std::fs::read(path).ok()?)
}

fn decode_picture(bytes: &[u8]) -> Option<ColorImage> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if !(1..=PICTURE_SIDE).contains(&info.width) || !(1..=PICTURE_SIDE).contains(&info.height) {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let size = [frame.width as usize, frame.height as usize];
    let data = &buffer[..frame.buffer_size()];
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let rgba: Vec<u8> = data
        .chunks_exact(channels)
        .flat_map(|pixel| match *pixel {
            [grey] => [grey, grey, grey, u8::MAX],
            [grey, alpha] => [grey, grey, grey, alpha],
            [red, green, blue] => [red, green, blue, u8::MAX],
            [red, green, blue, alpha] => [red, green, blue, alpha],
            _ => [0; 4],
        })
        .collect();
    Some(ColorImage::from_rgba_unmultiplied(size, &rgba))
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// What the screens read this pass, while one is open.
    pub(super) fn a5200_model(&self) -> Option<A5200Model> {
        let game = self.game.as_ref()?;
        let (kind, devices, labels) = game.keypad()?;
        if !self.a5200.is_open() {
            return None;
        }
        let position = self.a5200.calibration.as_ref().map_or([0; 2], |(port, _)| {
            let jack = usize::from(*port);
            let method = launch::sticks(&self.config.settings, &game.key)
                .get(jack)
                .map_or(A5200Method::Analog, |stick| stick.method);
            let bindings = self.binding_layer(Layout::Atari5200, Some(&game.key));
            let (controller, axis) = input::a5200_stick_source(&bindings, jack, method);
            let sticks = self.input.clone().raw_sticks();
            [sticks[controller][axis], sticks[controller][axis + 1]]
        });
        Some(A5200Model {
            devices,
            calibrate: kind == KeypadKind::Atari5200,
            labels,
            picture: launch::option(&self.config.settings, &game.key, &kind.overlay_key())
                .map(PathBuf::from),
            position,
        })
    }

    /// Act on what the screens asked for.
    pub(super) fn handle_a5200(&mut self, actions: A5200Actions) {
        for action in actions.keypad {
            match action {
                KeypadAction::Keys { path, keys } => self.send_keys(path, keys),
                KeypadAction::ChoosePicture => self.a5200.choose_picture = true,
                KeypadAction::RemovePicture => self.set_a5200_picture(None),
                KeypadAction::Calibrate { path } => {
                    if let Some(KeypadAction::Keys { path, keys }) =
                        self.a5200.calibrate(jack(path))
                    {
                        self.send_keys(path, keys);
                    }
                }
                KeypadAction::Close => {}
            }
        }
        if let Some((port, action)) = actions.calibration {
            self.a5200.calibration = None;
            self.store_calibration(usize::from(port), action);
        }
    }

    /// Tell the running game which on-screen keys are held on a controller.
    fn send_keys(&mut self, path: DevicePath, keys: KeySet) {
        if let Some((kind, ..)) = self.game.as_ref().and_then(super::Running::keypad) {
            self.send_controller(keys_command(kind, path, keys));
        }
    }

    fn send_controller(&mut self, command: Command) {
        let Some(game) = self.game.as_mut().filter(|game| game.keypad().is_some()) else {
            return;
        };
        if let Err(error) = game.core.send(command) {
            self.report(error);
        }
    }

    /// Calibration belongs to the player's controller, so it is saved for
    /// every game.
    fn store_calibration(&mut self, jack: usize, action: CalibrationAction) {
        let Some(&name) = launch::CALIBRATION_KEYS.get(jack) else {
            return;
        };
        let value = match action {
            CalibrationAction::Cancel => return,
            CalibrationAction::UseDefaults => None,
            CalibrationAction::Save(travel) => Some(
                StickCalibration {
                    centre: travel.centre,
                    min: travel.min,
                    max: travel.max,
                }
                .to_setting(),
            ),
        };
        match value {
            Some(value) => {
                self.config.settings.options.insert(name.into(), value);
            }
            None => {
                self.config.settings.options.remove(name);
            }
        }
        // A value saved for one game would hide the new one.
        let key = self.game.as_ref().map(|game| game.key.clone());
        if let Some(game) = key
            .as_ref()
            .and_then(|key| self.config.settings.game_options.get_mut(key))
        {
            game.remove(name);
        }
        self.save_config();
        if let Some(key) = key {
            let sticks = launch::sticks(&self.config.settings, &key);
            self.send_controller(Command::A5200Sticks(sticks));
        }
    }

    fn set_a5200_picture(&mut self, path: Option<&Path>) {
        let Some((key, kind)) = self
            .game
            .as_ref()
            .and_then(|game| Some((game.key.clone(), game.keypad()?.0)))
        else {
            return;
        };
        // Settings are text: keep the old picture when the name is not.
        let path = match path.map(Path::to_str) {
            Some(None) => return self.report(t!("keypad-picture-name")),
            path => path.flatten(),
        };
        let options = self
            .config
            .settings
            .game_options
            .entry(key.clone())
            .or_default();
        if let Some(path) = path {
            options.insert(kind.overlay_key(), path.into());
        } else {
            options.remove(&kind.overlay_key());
            if options.is_empty() {
                self.config.settings.game_options.remove(&key);
            }
        }
        self.a5200.picture = None;
        self.save_config();
    }

    /// Open the file chooser for a picture and take its answer. Returns
    /// whether the screen needs redrawing.
    pub(super) fn pump_a5200(&mut self, window: &top_platform_sdl::Window) -> bool {
        if std::mem::take(&mut self.a5200.choose_picture) {
            let (send, receive) = mpsc::channel();
            match top_platform_sdl::choose_picture(window, move |choice| {
                let _ = send.send(choice);
            }) {
                Ok(()) => self.a5200.picker = Some(receive),
                Err(error) => self.report(error),
            }
            return true;
        }
        let Some(choice) = self
            .a5200
            .picker
            .as_ref()
            .and_then(|receive| receive.try_recv().ok())
        else {
            return false;
        };
        self.a5200.picker = None;
        match choice {
            Ok(Some(path)) => self.set_a5200_picture(Some(&path)),
            Ok(None) => {}
            Err(error) => self.report(error),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plugged_ports_have_a_keypad() {
        let running = A5200Running {
            profiles: [
                Profile::Cx52,
                Profile::Disconnected,
                Profile::Trackball,
                Profile::Disconnected,
            ],
            labels: None,
        };
        assert_eq!(running.ports(), [DevicePath::port(0), DevicePath::port(2)]);
    }

    #[test]
    fn every_key_of_a_panel_reaches_the_command_of_its_game() {
        for kind in [
            KeypadKind::Atari5200,
            KeypadKind::Jaguar,
            KeypadKind::Odyssey2,
            KeypadKind::Declared(&ODYSSEY2_KEYBOARD),
        ] {
            for key in kind.keys().keys {
                let bit = 1_u64 << key.code;
                let pad = u16::try_from(bit);
                let expected = match kind {
                    KeypadKind::Atari5200 => Command::A5200Keypad {
                        port: 1,
                        keys: pad.unwrap(),
                    },
                    KeypadKind::Jaguar => Command::JagKeypad {
                        port: 1,
                        keys: pad.unwrap(),
                    },
                    KeypadKind::Odyssey2 => Command::Odyssey2Keyboard(bit),
                    KeypadKind::Declared(_) => Command::PanelKeys {
                        path: DevicePath::port(1),
                        down: KeySet::EMPTY.with(key.code),
                    },
                };
                let sent = keys_command(kind, DevicePath::port(1), KeySet::EMPTY.with(key.code));
                assert_eq!(format!("{sent:?}"), format!("{expected:?}"));
            }
        }
    }

    #[test]
    fn a_file_that_is_not_a_png_is_not_shown() {
        assert!(decode_picture(b"not a picture").is_none());
    }

    #[test]
    fn a_toggle_opens_and_closes_the_keypad() {
        let mut desk = A5200Desk::default();
        assert_eq!(desk.command(&ShellCommand::ToggleKeypad), None);
        assert!(desk.is_open() && !desk.takes_pad());
        assert_eq!(desk.command(&ShellCommand::ToggleKeypad), None);
        assert!(!desk.is_open());
        desk.command(&ShellCommand::OpenKeypadForPad);
        assert!(desk.takes_pad());
        desk.command(&ShellCommand::CalibrateStick);
        assert!(desk.modal() && !desk.keypad.is_open());
    }
}
