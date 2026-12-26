// SPDX-License-Identifier: MPL-2.0
//! The controller screens of a running game: the on-screen keypad and the
//! player's picture over it (Atari 5200, Jaguar and the keyboard of the
//! Odyssey²), and the 5200's joystick calibration.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::mpsc,
};

use top_host_api::{DeviceKeys, DevicePath, KeySet, a5200::Profile};
use top_i18n::t;
use top_runtime::{
    Command,
    config::Config,
    family::FAMILIES,
    input::{InputProvider, StickCalibration},
};
use top_session::{
    A5200_KEYPAD, jag::KEYPAD as JAG_KEYPAD, odyssey2::KEYBOARD as ODYSSEY2_KEYBOARD,
};
use top_ui::{
    ColorImage, TextureHandle, TextureOptions, Ui,
    calibration::{Calibration, CalibrationAction, CalibrationModel},
    keypad::{CardArea, KeyCardNames, KeyPickerModel, Keypad, KeypadAction, KeypadModel},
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
    pub profiles: [Profile; launch::JACKS],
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

/// The games that have a panel of keys on screen. The Jaguar and
/// the Odyssey² still have a command of their own to the runtime (ADR-0067 step
/// 4a).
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
}

/// Legacy per-game picture option name before ADR-0067 C3/C4.
fn legacy_picture_key(device: &str) -> Option<&'static str> {
    match device {
        "a5200-keypad" => Some(launch::OVERLAY_KEY),
        "jag-keypad" => Some(JAG_OVERLAY_KEY),
        "odyssey2-keyboard" => Some(ODYSSEY2_OVERLAY_KEY),
        _ => None,
    }
}

/// The option name for a device's shared card picture (ADR-0067 C3).
fn card_device_key(device: &str) -> String {
    format!("card.{device}")
}

/// The per-port suffix for a `card.<device>.<port>` option, or `None` for the
/// console itself.
fn card_port_key(device: &str, path: DevicePath) -> Option<String> {
    if path.port == DevicePath::CONSOLE.port {
        return None;
    }
    let mut key = format!("card.{device}.{}", path.port);
    for socket in path.sockets.into_iter().take_while(|&socket| socket != 0) {
        let _ = write!(key, "-{socket}");
    }
    Some(key)
}

/// Read the player's card picture path for one device and port (ADR-0067 C3, C4).
///
/// Checks `card.<device>.<port>`, then `card.<device>`, and finally the legacy
/// option name when the new ones are absent.
fn card_picture_option<'a>(
    settings: &'a Config,
    game: &str,
    device: &str,
    path: DevicePath,
) -> Option<&'a str> {
    if let Some(port_key) = card_port_key(device, path)
        && let Some(value) = launch::option(settings, game, &port_key)
    {
        return Some(value);
    }
    if let Some(value) = launch::option(settings, game, &card_device_key(device)) {
        return Some(value);
    }
    legacy_picture_key(device).and_then(|old| launch::option(settings, game, old))
}

/// Read the **Keys on the picture** insets for one device and port (ADR-0067 C5).
fn card_area_option(
    settings: &Config,
    game: &str,
    device: &str,
    path: DevicePath,
) -> Option<CardArea> {
    if let Some(port_key) = card_port_key(device, path)
        && let Some(area) =
            launch::option(settings, game, &format!("{port_key}.area")).and_then(CardArea::read)
    {
        return Some(area);
    }
    launch::option(settings, game, &format!("{}.area", card_device_key(device)))
        .and_then(CardArea::read)
}

/// The option key that stores a new picture or area choice: a port key when
/// that port already has its own card, otherwise `card.<device>` (ADR-0067 C3, C4).
fn card_write_key(
    options: Option<&BTreeMap<String, String>>,
    device: &str,
    path: DevicePath,
) -> String {
    if let Some(port_key) = card_port_key(device, path)
        && options.is_some_and(|opts| opts.contains_key(&port_key))
    {
        return port_key;
    }
    card_device_key(device)
}

/// Store or remove a card picture in one game's options (ADR-0067 C3, C4).
///
/// A new choice writes the new option name and leaves any legacy option
/// untouched. Removing clears the active option, its `.area` insets, and any
/// legacy option for this device so the picture does not reappear.
fn update_card_picture(
    options: &mut BTreeMap<String, String>,
    device: &str,
    path: DevicePath,
    picture: Option<&str>,
) {
    if let Some(picture) = picture {
        let key = card_write_key(Some(options), device, path);
        options.insert(key, picture.into());
        return;
    }
    if let Some(port_key) = card_port_key(device, path)
        && options.contains_key(&port_key)
    {
        options.remove(&format!("{port_key}.area"));
        options.remove(&port_key);
        return;
    }
    let key = card_device_key(device);
    options.remove(&format!("{key}.area"));
    options.remove(&key);
    if let Some(old) = legacy_picture_key(device) {
        options.remove(old);
    }
}

/// Store or remove the **Keys on the picture** insets in one game's options
/// (ADR-0067 C5).
fn update_card_area(
    options: &mut BTreeMap<String, String>,
    device: &str,
    path: DevicePath,
    area: Option<CardArea>,
) {
    let base = card_write_key(Some(options), device, path);
    let key = format!("{base}.area");
    if let Some(area) = area {
        options.insert(key, area.write());
    } else {
        options.remove(&key);
    }
}

/// The device the open keypad shows, matching `Keypad::show`.
fn active_device(
    devices: &[(DevicePath, &'static DeviceKeys)],
    selected: DevicePath,
) -> Option<(DevicePath, &'static DeviceKeys)> {
    devices
        .iter()
        .find(|(path, _)| *path == selected)
        .or_else(|| devices.first())
        .copied()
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

/// The runtime command for the keys held on screen. No code of the two older
/// panels is above 63, and none of a Jaguar keypad above 15.
pub(super) fn keys_command(kind: KeypadKind, path: DevicePath, down: KeySet) -> Command {
    let port = jack(path);
    let [keys, ..] = down.0;
    let pad = u16::try_from(keys).unwrap_or(0);
    match kind {
        KeypadKind::Jaguar => Command::JagKeypad { port, keys: pad },
        KeypadKind::Odyssey2 => Command::Odyssey2Keyboard(keys),
        KeypadKind::Atari5200 | KeypadKind::Declared(_) => Command::PanelKeys { path, down },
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
        let devices = plugged_keys(family.ports(), &self.core.runtime.status().ports);
        let &(_, keys) = devices.first()?;
        Some((KeypadKind::Declared(keys), devices, None))
    }
}

/// Normalize a keypad panel path to its canonical typing-mode target path.
/// Odyssey²'s panel uses `DevicePath::port(0)` for its card, while typing mode
/// registers its console keyboard at `DevicePath::CONSOLE`.
const fn typing_path(family: top_content::Family, path: DevicePath) -> DevicePath {
    if matches!(family, top_content::Family::Odyssey2) {
        DevicePath::CONSOLE
    } else {
        path
    }
}

/// The device and game waiting for the picture file chooser.
struct PictureChoice {
    game_key: String,
    device_key: &'static str,
    device_path: DevicePath,
    answer: mpsc::Receiver<io::Result<Option<PathBuf>>>,
}

/// The screens' state. A closed or replaced game starts it over.
#[derive(Default)]
pub(super) struct A5200Desk {
    pub keypad: Keypad,
    calibration: Option<(u8, Calibration)>,
    picture: Option<Picture>,
    choose_picture: bool,
    picker: Option<PictureChoice>,
}

/// What a pass of the screens reads.
pub(super) struct A5200Model {
    devices: Vec<(DevicePath, &'static DeviceKeys)>,
    /// The game's controllers have a stick to calibrate.
    calibrate: bool,
    labels: Option<&'static str>,
    key_names: Vec<KeyCardNames>,
    picture: Option<PathBuf>,
    card_area: Option<CardArea>,
    /// The raw position of the stick being calibrated.
    position: [i16; 2],
    /// Whether typing mode is available and active on the shown device (H4).
    typing: Option<bool>,
}

pub(super) fn ui_key_names(cards: &[top_runtime::family::KeyNames]) -> Vec<KeyCardNames> {
    cards
        .iter()
        .map(|card| KeyCardNames {
            device: card.device,
            port: card.port,
            names: card.names,
        })
        .collect()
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
            let title = t!("calibration-title", port = i64::from(port) + 1);
            actions.calibration = calibration
                .show(
                    ui,
                    CalibrationModel {
                        title: &title,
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
                    key_names: &model.key_names,
                    picture,
                    picture_problem: problem,
                    card_area: model.card_area,
                    calibrate: model.calibrate,
                    typing: model.typing,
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

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// What the screens read this pass, while one is open.
    pub(super) fn a5200_model(&self) -> Option<A5200Model> {
        let game = self.game.as_ref()?;
        let (kind, devices, labels) = game.keypad()?;
        if !self.a5200.is_open() {
            return None;
        }
        let position = self.a5200.calibration.as_ref().map_or([0; 2], |(port, _)| {
            self.raw_stick(self.port_stick(DevicePath::port((*port).into())))
        });
        let (picture, card_area, typing) = active_device(&devices, self.a5200.keypad.path())
            .map_or((None, None, None), |(path, keys)| {
                let target = typing_path(game.family, path);
                let typing = top_runtime::input::has_non_quick_keys(keys)
                    .then(|| game.typing == Some(target));
                (
                    card_picture_option(&self.config.settings, &game.key, keys.key, path)
                        .map(PathBuf::from),
                    card_area_option(&self.config.settings, &game.key, keys.key, path),
                    typing,
                )
            });
        Some(A5200Model {
            devices,
            calibrate: kind == KeypadKind::Atari5200,
            labels,
            key_names: ui_key_names(&game.key_names),
            picture,
            card_area,
            position,
            typing,
        })
    }

    /// Draw any open in-play key pickers without a window at each picking
    /// player's side of the game rectangle (ADR-0067 §5.3, C2).
    pub(super) fn show_key_pickers(
        &self,
        ui: &Ui,
        game_rect: Option<top_gfx::Rect>,
        status: Option<&top_runtime::Status>,
    ) {
        let Some(status) = status.filter(|status| !status.key_pickers.is_empty()) else {
            return;
        };
        let Some(game) = self.game.as_ref() else {
            return;
        };
        let key_names = ui_key_names(&game.key_names);
        let labels = game.a5200.and_then(|running| running.labels);
        let models: Vec<_> = status
            .key_pickers
            .iter()
            .map(|picker| KeyPickerModel {
                player: picker.player,
                path: picker.path,
                keys: picker.keys,
                selected: picker.selected,
                pressed: picker.pressed,
                key_names: &key_names,
                labels,
            })
            .collect();
        top_ui::keypad::show_key_pickers(ui.ctx(), game_rect, &models);
    }

    /// Act on what the screens asked for.
    pub(super) fn handle_a5200(&mut self, actions: A5200Actions) {
        for action in actions.keypad {
            match action {
                KeypadAction::Keys { path, keys } => self.send_keys(path, keys),
                KeypadAction::SetTyping { path, active } => {
                    let target = self
                        .game
                        .as_ref()
                        .map_or(path, |game| typing_path(game.family, path));
                    self.set_typing(active.then_some(target));
                }
                KeypadAction::ChoosePicture => self.a5200.choose_picture = true,
                KeypadAction::RemovePicture => {
                    if let Some((game_key, path, keys)) = self.active_keypad_device() {
                        self.set_card_picture(&game_key, keys.key, path, None);
                    }
                }
                KeypadAction::SetCardArea {
                    path,
                    area,
                    settled,
                } => self.set_card_area(path, area, settled),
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
            self.store_stick(self.port_stick(DevicePath::port(port.into())), action);
        }
    }

    fn active_keypad_device(&self) -> Option<(String, DevicePath, &'static DeviceKeys)> {
        let game = self.game.as_ref()?;
        let (_, devices, _) = game.keypad()?;
        let (path, keys) = active_device(&devices, self.a5200.keypad.path())?;
        Some((game.key.clone(), path, keys))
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

    fn set_card_picture(
        &mut self,
        game_key: &str,
        device_key: &str,
        device_path: DevicePath,
        path: Option<&Path>,
    ) {
        // Settings are text: keep the old picture when the name is not.
        let path = match path.map(Path::to_str) {
            Some(None) => return self.report(t!("keypad-picture-name")),
            path => path.flatten(),
        };
        let options = self
            .config
            .settings
            .game_options
            .entry(game_key.to_owned())
            .or_default();
        update_card_picture(options, device_key, device_path, path);
        if options.is_empty() {
            self.config.settings.game_options.remove(game_key);
        }
        self.a5200.picture = None;
        self.save_config();
    }

    fn set_card_area(&mut self, path: DevicePath, area: Option<CardArea>, settled: bool) {
        let Some((game_key, device_key)) = self.game.as_ref().and_then(|game| {
            let (_, devices, _) = game.keypad()?;
            let (_, keys) = active_device(&devices, path)?;
            Some((game.key.clone(), keys.key))
        }) else {
            return;
        };
        let options = self
            .config
            .settings
            .game_options
            .entry(game_key.clone())
            .or_default();
        update_card_area(options, device_key, path, area);
        if options.is_empty() {
            self.config.settings.game_options.remove(&game_key);
        }
        if settled {
            self.save_config();
        }
    }

    /// Open the file chooser for a picture and take its answer. Returns
    /// whether the screen needs redrawing.
    pub(super) fn pump_a5200(&mut self, window: &top_platform_sdl::Window) -> bool {
        if std::mem::take(&mut self.a5200.choose_picture) {
            let Some((game_key, device_path, keys)) = self.active_keypad_device() else {
                return false;
            };
            let (send, answer) = mpsc::channel();
            match top_platform_sdl::choose_picture(window, move |choice| {
                let _ = send.send(choice);
            }) {
                Ok(()) => {
                    self.a5200.picker = Some(PictureChoice {
                        game_key,
                        device_key: keys.key,
                        device_path,
                        answer,
                    });
                }
                Err(error) => self.report(error),
            }
            return true;
        }
        let Some(choice) = self
            .a5200
            .picker
            .as_ref()
            .and_then(|picker| picker.answer.try_recv().ok())
        else {
            return false;
        };
        if let Some(PictureChoice {
            game_key,
            device_key,
            device_path,
            ..
        }) = self.a5200.picker.take()
        {
            match choice {
                Ok(Some(path)) => {
                    self.set_card_picture(&game_key, device_key, device_path, Some(&path));
                }
                Ok(None) => {}
                Err(error) => self.report(error),
            }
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
                    KeypadKind::Jaguar => Command::JagKeypad {
                        port: 1,
                        keys: pad.unwrap(),
                    },
                    KeypadKind::Odyssey2 => Command::Odyssey2Keyboard(bit),
                    KeypadKind::Atari5200 | KeypadKind::Declared(_) => Command::PanelKeys {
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

    #[test]
    fn legacy_picture_options_read_without_rewriting_and_new_choices_write_card_keys() {
        let mut settings = Config::default();
        let game = "game-hash";
        for (device, legacy) in [
            ("a5200-keypad", launch::OVERLAY_KEY),
            ("jag-keypad", JAG_OVERLAY_KEY),
            ("odyssey2-keyboard", ODYSSEY2_OVERLAY_KEY),
        ] {
            settings.game_options.clear();
            settings
                .game_options
                .entry(game.into())
                .or_default()
                .insert(legacy.into(), "old.png".into());
            assert_eq!(
                card_picture_option(&settings, game, device, DevicePath::port(0)),
                Some("old.png")
            );
            // A new choice writes `card.<device>` and keeps the legacy option untouched.
            let opts = settings.game_options.entry(game.into()).or_default();
            update_card_picture(opts, device, DevicePath::port(0), Some("new.png"));
            assert_eq!(opts.get(legacy).map(String::as_str), Some("old.png"));
            assert_eq!(
                opts.get(&format!("card.{device}")).map(String::as_str),
                Some("new.png")
            );
            assert_eq!(
                card_picture_option(&settings, game, device, DevicePath::port(0)),
                Some("new.png")
            );
            // Removing clears both so the legacy picture does not come back.
            let opts = settings.game_options.entry(game.into()).or_default();
            update_card_picture(opts, device, DevicePath::port(0), None);
            assert_eq!(
                card_picture_option(&settings, game, device, DevicePath::port(0)),
                None
            );
        }
    }

    #[test]
    fn per_port_picture_and_area_options_read_back() {
        let mut settings = Config::default();
        let game = "intv-game";
        let opts = settings.game_options.entry(game.into()).or_default();
        opts.insert("card.intv-hand".into(), "shared.png".into());
        opts.insert("card.intv-hand.1".into(), "p2.png".into());
        assert_eq!(
            card_picture_option(&settings, game, "intv-hand", DevicePath::port(0)),
            Some("shared.png")
        );
        assert_eq!(
            card_picture_option(&settings, game, "intv-hand", DevicePath::port(1)),
            Some("p2.png")
        );
        let shared_area = CardArea {
            left: 50,
            top: 200,
            right: 50,
            bottom: 25,
        };
        let p2_area = CardArea {
            left: 100,
            top: 300,
            right: 100,
            bottom: 50,
        };
        let opts = settings.game_options.entry(game.into()).or_default();
        update_card_area(opts, "intv-hand", DevicePath::port(0), Some(shared_area));
        update_card_area(opts, "intv-hand", DevicePath::port(1), Some(p2_area));
        assert_eq!(
            card_area_option(&settings, game, "intv-hand", DevicePath::port(0)),
            Some(shared_area)
        );
        assert_eq!(
            card_area_option(&settings, game, "intv-hand", DevicePath::port(1)),
            Some(p2_area)
        );
        // Clearing port 1's area falls back to the shared device area; clearing
        // port 0 removes the shared area.
        let opts = settings.game_options.entry(game.into()).or_default();
        update_card_area(opts, "intv-hand", DevicePath::port(1), None);
        assert_eq!(
            card_area_option(&settings, game, "intv-hand", DevicePath::port(1)),
            Some(shared_area)
        );
        let opts = settings.game_options.entry(game.into()).or_default();
        update_card_area(opts, "intv-hand", DevicePath::port(0), None);
        assert_eq!(
            card_area_option(&settings, game, "intv-hand", DevicePath::port(0)),
            None
        );
        // Console paths have no per-port suffix; socket paths append each socket.
        assert_eq!(
            card_port_key("odyssey2-keyboard", DevicePath::CONSOLE),
            None
        );
        assert_eq!(
            card_port_key(
                "jag-keypad",
                DevicePath {
                    port: 0,
                    sockets: [2, 0, 0],
                }
            ),
            Some("card.jag-keypad.0-2".into())
        );
    }
}
