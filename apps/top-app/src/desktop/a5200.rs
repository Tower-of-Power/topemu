// SPDX-License-Identifier: MPL-2.0
//! The controller screens of a running game: the on-screen keys of any family
//! that declares them, the player's picture for them (ADR-0067 section 6), and
//! the Atari 5200's joystick calibration.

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
use top_session::A5200_KEYPAD;
use top_ui::{
    Color32, ColorImage, TextureHandle, TextureOptions, Ui,
    calibration::{Calibration, CalibrationAction, CalibrationModel},
    keypad::{CardArea, KeyCardNames, KeyPickerModel, Keypad, KeypadAction, KeypadModel},
    shell::ShellCommand,
};

use super::{Desktop, declared_controls::plugged_keys};
use crate::launch::a5200 as launch;

/// The largest picture file read, and the largest side drawn from it.
const PICTURE_BYTES: u64 = 16 * 1024 * 1024;
const PICTURE_SIDE: u32 = 4096;
/// The largest side of a texture that the interface toolkit takes.
const TEXTURE_SIDE: usize = 2048;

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

/// The games that have a panel of keys on screen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum KeypadKind {
    Atari5200,
    /// A family that declares its ports, with the keys of its first device.
    Declared(&'static DeviceKeys),
}

impl KeypadKind {
    const fn keys(self) -> &'static DeviceKeys {
        match self {
            Self::Atari5200 => &A5200_KEYPAD,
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

/// The jack index of a top-level controller port.
fn jack(path: DevicePath) -> u8 {
    u8::try_from(path.port).unwrap_or(0)
}

/// The runtime command for the keys held on screen.
pub(super) const fn keys_command(path: DevicePath, down: KeySet) -> Command {
    Command::PanelKeys { path, down }
}

impl super::Running {
    /// The keypad this game's controllers have, and the places that have it.
    pub(super) fn keypad(&self) -> Option<RunningKeypad> {
        let of = |kind: KeypadKind, ports: Vec<DevicePath>, labels| {
            let devices = ports.into_iter().map(|path| (path, kind.keys())).collect();
            Some((kind, devices, labels))
        };
        if let Some(running) = self.a5200 {
            return of(KeypadKind::Atari5200, running.ports(), running.labels);
        }
        let (_, family) = FAMILIES
            .iter()
            .find(|(family, _)| *family == self.family && self.hosted.is_none())?;
        let devices = plugged_keys(family.ports(), &self.core.runtime.status().ports);
        let &(_, keys) = devices.first()?;
        Some((KeypadKind::Declared(keys), devices, None))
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
    /// A detachable keyboard can be connected from the open panel.
    attached: Option<bool>,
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
                    attached: model.attached,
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
                ui.ctx().load_texture(
                    "keypad picture",
                    fit_texture(image),
                    TextureOptions::default(),
                )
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

/// A picture within [`TEXTURE_SIDE`], such as a card scanned at a high
/// resolution. Each pixel is the mean of a square of the file's.
fn fit_texture(image: ColorImage) -> ColorImage {
    let [width, height] = image.size;
    let step = width.max(height).div_ceil(TEXTURE_SIDE);
    if step <= 1 {
        return image;
    }
    let size = [width.div_ceil(step), height.div_ceil(step)];
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for top in (0..height).step_by(step) {
        for left in (0..width).step_by(step) {
            let mut sums = [0_usize; 4];
            let mut count = 0;
            for row in top..(top + step).min(height) {
                let start = row * width;
                for pixel in &image.pixels[start + left..start + (left + step).min(width)] {
                    for (sum, channel) in sums.iter_mut().zip(pixel.to_array()) {
                        *sum += usize::from(channel);
                    }
                    count += 1;
                }
            }
            let [red, green, blue, alpha] =
                sums.map(|sum| u8::try_from(sum / count).unwrap_or(u8::MAX));
            pixels.push(Color32::from_rgba_premultiplied(red, green, blue, alpha));
        }
    }
    ColorImage::new(size, pixels)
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
                let typing =
                    top_runtime::input::has_non_quick_keys(keys).then(|| game.typing == Some(path));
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
            attached: game.core.runtime.status().a8_keyboard,
        })
    }
}

/// Draw any open in-play key pickers without a window at each picking
/// player's side of the game rectangle (ADR-0067 §5.3, C2).
pub(super) fn show_key_pickers(
    ui: &Ui,
    screen: u8,
    game_rect: Option<top_gfx::Rect>,
    status: Option<&top_runtime::Status>,
    game: Option<&super::Running>,
) {
    let Some(status) = status.filter(|status| !status.key_pickers.is_empty()) else {
        return;
    };
    let Some(game) = game else {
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
            held: picker.held,
            key_names: &key_names,
            labels,
        })
        .collect();
    top_ui::keypad::show_key_pickers_for(ui.ctx(), screen, game_rect, &models);
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Act on what the screens asked for.
    pub(super) fn handle_a5200(&mut self, actions: A5200Actions) {
        for action in actions.keypad {
            match action {
                KeypadAction::Keys { path, keys } => self.send_keys(path, keys),
                KeypadAction::SetTyping { path, active } => {
                    self.set_typing(active.then_some(path));
                }
                KeypadAction::Attach => self.set_xegs_keyboard(true),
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
        if self
            .game
            .as_ref()
            .and_then(super::Running::keypad)
            .is_some()
        {
            self.send_controller(keys_command(path, keys));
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
    use top_runtime::config::ConfigFile;
    use top_ui::{
        UiBridge, UiEvent, UiInput,
        accesskit::{Action, ActionRequest, Role, TreeId, TreeUpdate},
    };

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
        let tap_socket = DevicePath {
            port: 0,
            sockets: [2, 0, 0],
        };
        for (kind, path) in [
            (KeypadKind::Atari5200, DevicePath::port(1)),
            (
                KeypadKind::Declared(&top_session::jag::KEYPAD),
                DevicePath::port(1),
            ),
            (KeypadKind::Declared(&top_session::jag::KEYPAD), tap_socket),
            (
                KeypadKind::Declared(&top_session::odyssey2::KEYBOARD),
                DevicePath::CONSOLE,
            ),
            (
                KeypadKind::Declared(&top_session::SC_KEYBOARD),
                DevicePath::CONSOLE,
            ),
            (
                KeypadKind::Declared(&top_session::coleco::HAND_KEYS),
                DevicePath::port(1),
            ),
            (
                KeypadKind::Declared(&top_session::intv::KEYS),
                DevicePath::port(1),
            ),
        ] {
            for key in kind.keys().keys {
                let expected = Command::PanelKeys {
                    path,
                    down: KeySet::EMPTY.with(key.code),
                };
                let sent = keys_command(path, KeySet::EMPTY.with(key.code));
                assert_eq!(format!("{sent:?}"), format!("{expected:?}"));
            }
        }
    }

    #[test]
    fn a_file_that_is_not_a_png_is_not_shown() {
        assert!(decode_picture(b"not a picture").is_none());
    }

    #[test]
    fn a_large_scan_is_reduced_to_a_texture_the_interface_takes() {
        let small = ColorImage::filled([TEXTURE_SIDE, 2], Color32::RED);
        assert_eq!(fit_texture(small.clone()), small);

        // Squares of two by two, and what is left of them at the edges.
        let mut image = ColorImage::filled([TEXTURE_SIDE + 1, 3], Color32::BLACK);
        image.pixels[0] = Color32::WHITE;
        let last = image.pixels.len() - 1;
        image.pixels[last] = Color32::WHITE;
        let fitted = fit_texture(image);
        assert_eq!(fitted.size, [TEXTURE_SIDE / 2 + 1, 2]);
        assert_eq!(fitted.pixels.len(), fitted.size[0] * fitted.size[1]);
        assert_eq!(fitted.pixels[0], Color32::from_rgb(63, 63, 63));
        assert_eq!(fitted.pixels[1], Color32::BLACK);
        assert_eq!(fitted.pixels.last(), Some(&Color32::WHITE));
    }

    /// The panel of a running Intellivision game, drawn from the settings.
    struct Screen {
        bridge: UiBridge,
        desk: A5200Desk,
        settings: Config,
        tick: u32,
    }

    impl Screen {
        /// In the form of a SHA-256, as the settings of a game are filed.
        const GAME: &'static str =
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        const KEYS: &'static DeviceKeys = &top_session::intv::KEYS;

        fn new(settings: Config) -> Self {
            let mut desk = A5200Desk::default();
            desk.command(&ShellCommand::ToggleKeypad);
            Self {
                bridge: UiBridge::default(),
                desk,
                settings,
                tick: 0,
            }
        }

        /// The hand controller whose keys are shown.
        const fn port(&self) -> DevicePath {
            self.desk.keypad.path()
        }

        /// The size of the card that is shown.
        fn card(&self) -> [usize; 2] {
            let picture = self.desk.picture.as_ref().unwrap();
            picture.loaded.as_ref().unwrap().size()
        }

        fn options(&mut self) -> &mut BTreeMap<String, String> {
            self.settings
                .game_options
                .entry(Self::GAME.into())
                .or_default()
        }

        fn choose(&mut self, picture: Option<&Path>) {
            let picture = picture.map(|path| path.to_str().unwrap());
            let port = self.port();
            update_card_picture(self.options(), Self::KEYS.key, port, picture);
        }

        fn pass(&mut self, event: Option<UiEvent>) -> (TreeUpdate, Vec<KeypadAction>) {
            let (settings, device, port) = (&self.settings, Self::KEYS.key, self.port());
            let model = A5200Model {
                devices: [0, 1]
                    .map(|port| (DevicePath::port(port), Self::KEYS))
                    .into(),
                calibrate: false,
                labels: None,
                key_names: Vec::new(),
                picture: card_picture_option(settings, Self::GAME, device, port).map(PathBuf::from),
                card_area: card_area_option(settings, Self::GAME, device, port),
                position: [0; 2],
                typing: None,
                attached: None,
            };
            self.tick += 1;
            let input = UiInput {
                size: [1152, 720],
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            };
            let desk = &mut self.desk;
            let mut actions = Vec::new();
            let mut frame = self.bridge.run(input, event, |ui| {
                actions.extend(desk.show(ui, &model).keypad);
            });
            frame.textures.clear();
            (frame.accessibility.take().unwrap(), actions)
        }

        /// What is on screen once the window has its size. A new window only
        /// measures itself in its first pass, and has no widgets in the tree.
        fn settled(&mut self) -> TreeUpdate {
            self.pass(None);
            let (tree, actions) = self.pass(None);
            assert_eq!(actions, []);
            tree
        }

        /// The names on screen.
        fn names(&mut self) -> Vec<String> {
            self.settled()
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
                .collect()
        }

        /// What a click on a button asks for.
        fn click(&mut self, name: &str) -> Vec<KeypadAction> {
            let tree = self.settled();
            let (target_node, _) = tree
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::Button && node.label() == Some(name))
                .unwrap_or_else(|| panic!("no button {name}"));
            let click = UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node: *target_node,
                target_tree: TreeId::ROOT,
                data: None,
            });
            self.pass(Some(click)).1
        }

        /// What a click on each of the twelve keys sends to the game.
        fn press_every_key(&mut self) {
            let path = self.port();
            for key in Self::KEYS.keys {
                let actions = self.click(key.label);
                let held = |keys| KeypadAction::Keys { path, keys };
                assert_eq!(
                    actions,
                    [held(KeySet::EMPTY.with(key.code)), held(KeySet::EMPTY)],
                    "{}",
                    key.label
                );
            }
        }
    }

    fn write_picture(path: &Path, [width, height]: [u32; 2]) {
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![90; (width * height) as usize])
            .unwrap();
    }

    /// The whole life of a card: none, chosen, keys on it, a file that is gone
    /// or is no picture, a large scan, and removed. The keys press in each.
    #[test]
    fn an_intellivision_card_is_shown_replaced_and_removed_while_the_keys_work() {
        const ON_PICTURE: &str = "Keys on the picture";
        const REMOVE: &str = "Remove picture";
        const PROBLEM: &str = "This picture cannot be shown. Choose a PNG file.";
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str| folder.path().join(name);
        let mut screen = Screen::new(Config::default());
        let offered = |screen: &mut Screen| {
            let names = screen.names();
            [ON_PICTURE, REMOVE, PROBLEM].map(|name| names.iter().any(|found| found == name))
        };

        assert_eq!(offered(&mut screen), [false, false, false]);
        screen.press_every_key();

        write_picture(&file("card.png"), [200, 320]);
        screen.choose(Some(&file("card.png")));
        assert_eq!(offered(&mut screen), [true, true, false]);
        screen.press_every_key();
        let area = CardArea {
            left: 100,
            top: 250,
            right: 100,
            bottom: 50,
        };
        let port = screen.port();
        update_card_area(screen.options(), Screen::KEYS.key, port, Some(area));
        assert_eq!(offered(&mut screen), [true, true, false]);
        screen.press_every_key();

        // The insets stay in the settings, and the plain keys come back.
        std::fs::write(file("text.png"), b"not a picture").unwrap();
        for unusable in ["gone.png", "text.png"] {
            screen.choose(Some(&file(unusable)));
            assert_eq!(offered(&mut screen), [false, true, true], "{unusable}");
            screen.press_every_key();
        }

        write_picture(&file("scan.png"), [1200, 3000]);
        screen.choose(Some(&file("scan.png")));
        assert_eq!(offered(&mut screen), [true, true, false]);
        assert_eq!(screen.card(), [600, 1500]);
        screen.press_every_key();

        // A line has no room for keys: it stays above them.
        for (size, shown) in [([4096, 1], [2048, 1]), ([1, 4096], [1, 2048])] {
            let line = file(&format!("{}x{}.png", size[0], size[1]));
            write_picture(&line, size);
            screen.choose(Some(&line));
            assert_eq!(offered(&mut screen), [false, true, false], "{size:?}");
            assert_eq!(screen.card(), shown);
            screen.press_every_key();
        }

        screen.choose(None);
        assert!(screen.options().is_empty());
        assert_eq!(offered(&mut screen), [false, false, false]);
        assert!(screen.desk.picture.is_none());
        screen.press_every_key();
    }

    /// Both hand controllers show the card of the game after the settings are
    /// saved and read again, and the second one can have a card of its own.
    #[test]
    fn saved_intellivision_cards_come_back_for_each_hand_controller() {
        let folder = tempfile::tempdir().unwrap();
        let config = folder.path().join("config.toml");
        let [shared, own] = ["shared.png", "own.png"].map(|name| folder.path().join(name));
        write_picture(&shared, [200, 320]);
        write_picture(&own, [100, 160]);
        let area = CardArea {
            left: 100,
            top: 250,
            right: 100,
            bottom: 50,
        };
        // Save the settings, and open the keypad on what a new start reads.
        let restart = |settings: &Config| {
            let mut file = ConfigFile::open_desktop(config.clone()).unwrap();
            file.settings = settings.clone();
            file.save().unwrap();
            drop(file);
            let read = ConfigFile::open_desktop(config.clone()).unwrap();
            Screen::new(read.settings.clone())
        };

        let mut screen = Screen::new(Config::default());
        screen.choose(Some(&shared));
        let port = screen.port();
        update_card_area(screen.options(), Screen::KEYS.key, port, Some(area));
        let options = screen.options().clone();
        let mut screen = restart(&screen.settings);
        assert_eq!(*screen.options(), options);
        screen.names();
        assert_eq!(screen.card(), [200, 320]);
        screen.press_every_key();

        assert_eq!(screen.click("Port 2"), []);
        assert_eq!(screen.port(), DevicePath::port(1));
        screen.names();
        assert_eq!(screen.card(), [200, 320]);
        screen.press_every_key();

        let key = card_port_key(Screen::KEYS.key, screen.port()).unwrap();
        screen
            .options()
            .insert(key, own.to_str().unwrap().to_owned());
        let mut screen = restart(&screen.settings);
        screen.names();
        assert_eq!(screen.card(), [200, 320]);
        assert_eq!(screen.click("Port 2"), []);
        screen.names();
        assert_eq!(screen.card(), [100, 160]);
        screen.press_every_key();

        // Without its own card, the second one shows the card of the game.
        screen.choose(None);
        let mut screen = restart(&screen.settings);
        assert_eq!(*screen.options(), options);
        assert_eq!(screen.click("Port 2"), []);
        screen.names();
        assert_eq!(screen.card(), [200, 320]);
        screen.press_every_key();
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
