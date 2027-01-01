// SPDX-License-Identifier: MPL-2.0
//! The Controls page of a family that declares its ports (ADR-0065 §11).
//!
//! The page has one section per port, and the console's own controls last. A
//! section shows the device in the port: the plugged one of a running game,
//! else the first that the port takes. The peripheral picker shows the others.
//! No session is needed. A family without a declaration never gets here.
//!
//! A family that keeps its older controls for some devices has the page from
//! before, and only the ports with a declared device change their rows
//! ([`Desktop::add_declared`]). An edit goes where the rows of its port are.
//!
//! The keys of a device that have a default pad button, such as Start on a
//! keypad, have a row behind its controls. The others are on the panel.

use top_host_api::{
    DeviceControls, DeviceKeys, DevicePath, OptionDef,
    controls::{Axis, ControlKind, ControlSpec, Hint, Side},
    keys::KeySpec,
};
use top_i18n::t;
use top_platform_sdl::key_label;
use top_runtime::{
    PortStatus,
    config::Config,
    family::{DeviceDecl, FamilyRuntime, KeyNames, PortDecl, key_name},
    input::{
        Binding, Button, Control, DeclaredBindings, HostSource, InputProvider, KeyLayout, Layout,
        TypingStart,
        edit::{self, HostMove, MoveWatch, Way},
        has_light_probe, has_non_quick_keys, layout_key, legacy_key_option, option_key, picker_key,
        typing_key,
    },
};
use top_ui::{
    PadGlyphSet,
    game_list::System,
    settings::{
        BindingEdit, BindingRow, BindingTarget, ControlsPage, DeviceCatalog, KeyLayoutChoice,
        KeySection, PROFILE_BINDINGS, PeripheralChoice, PlayerCard, PortBindings,
        controls_model::{assign_slot, control_badge, player_title, swap_slots},
    },
};

use super::{Desktop, controls::pad_control};
use crate::library;

mod panels;
mod start_keys;
mod vibration;
#[cfg(test)]
pub(super) use panels::{AdjustActions, console_rows};
pub(super) use panels::{Adjusting, StartHint, console_command};

/// The picker names its ports by reference.
static SECTIONS: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// What an edit is for: a family, and one game or every game.
#[derive(Clone)]
pub(super) struct Scope {
    system: System,
    ports: &'static [PortDecl],
    /// `None` is every game.
    game: Option<String>,
    /// The game runs, so its ports hold what is plugged in now.
    running: bool,
    /// Some devices keep the controls from before, on the page from before.
    pub(super) mixed: bool,
    /// The rows from before of a mixed page, which some defaults follow: those
    /// for every game, and those in effect.
    older: [Vec<Binding>; 2],
}

/// One section of the page.
#[derive(Clone, Copy)]
struct Section {
    port: &'static PortDecl,
    /// The place of its device in the declaration.
    device: usize,
}

impl Section {
    fn device(&self) -> &'static DeviceDecl {
        &self.port.devices[self.device]
    }

    /// Its rows: those of the controls, then the keys with a pad button.
    fn lines(&self) -> Vec<Line> {
        let DeviceDecl { controls, keys, .. } = *self.device();
        let controls = controls.into_iter().flat_map(|device| {
            edit::rows(device).map(move |(place, control, way)| Line::Control {
                device,
                place,
                control,
                way,
            })
        });
        let keys = keys.into_iter().flat_map(|device| {
            device
                .keys
                .iter()
                .enumerate()
                .filter(|(_, key)| key.hint.pad().is_some())
                .map(move |(place, key)| Line::Key { device, place, key })
        });
        controls.chain(keys).collect()
    }

    /// Every key declared by this device, in declaration order (ADR-0067 §7).
    fn key_lines(&self) -> Vec<Line> {
        self.device()
            .keys
            .into_iter()
            .flat_map(|device| {
                device
                    .keys
                    .iter()
                    .enumerate()
                    .map(move |(place, key)| Line::Key { device, place, key })
            })
            .collect()
    }

    /// The in-play key picker binding row for this device, when it declares any
    /// quick keys (ADR-0067 §5.3, §7).
    fn picker_line(&self) -> Option<Line> {
        self.device()
            .keys
            .filter(|device| device.keys.iter().any(|key| key.quick))
            .map(|device| Line::Picker { device })
    }

    /// The key or picker row at `index` within this section's key rows.
    fn key_line_at(&self, index: usize) -> Option<Line> {
        let keys = self.key_lines();
        if let Some(&line) = keys.get(index) {
            return Some(line);
        }
        (index == keys.len()).then(|| self.picker_line()).flatten()
    }

    /// The control, key, or picker row targeted by `row` on the Controls page.
    fn line_at(&self, row: usize) -> Option<Line> {
        let controls = self.lines();
        if let Some(&line) = controls.get(row) {
            return Some(line);
        }
        self.key_line_at(row - controls.len())
    }

    fn declared(&self) -> bool {
        self.device().controls.is_some() || self.device().keys.is_some()
    }

    /// A dedicated light probe uses the pointer. Its rows can be rebound,
    /// but the accessory jack is not another player to assign or swap.
    fn seat(&self) -> bool {
        is_port(self.port.path)
            && !(self.port.devices.len() == 1
                && self.device().controls.is_some_and(has_light_probe))
    }

    fn localized_title(&self) -> Option<String> {
        match self.device().controls?.key {
            "odyssey-control" => Some(t!(
                "controls-player-title",
                number = self.port.path.port + 1
            )),
            "odyssey-console" | "wswan-console" => Some(t!("settings-console-heading")),
            "wswan-keys" => Some(
                if self.device().controls == Some(&top_session::wswan::devices::VERTICAL) {
                    t!("controls-wswan-vertical")
                } else {
                    t!("controls-wswan-horizontal")
                },
            ),
            "odyssey-rifle" => Some(t!("settings-odyssey-accessory")),
            _ => None,
        }
    }
}

/// What a row of the page is for.
#[derive(Clone, Copy)]
enum Line {
    Control {
        device: &'static DeviceControls,
        /// Its place in the declaration.
        place: usize,
        control: &'static ControlSpec,
        way: Way,
    },
    Key {
        device: &'static DeviceKeys,
        place: usize,
        key: &'static KeySpec,
    },
    Picker {
        device: &'static DeviceKeys,
    },
}

impl Line {
    fn option(self, path: DevicePath) -> String {
        match self {
            Self::Control {
                device, control, ..
            } => option_key(path, device.key, control.key),
            Self::Key { device, key, .. } => option_key(path, device.key, key.key),
            Self::Picker { device } => picker_key(path, device.key),
        }
    }

    fn legacy_option(self, path: DevicePath) -> Option<String> {
        match self {
            Self::Key { device, key, .. } => legacy_key_option(device.key, path, key.code),
            Self::Control { .. } | Self::Picker { .. } => None,
        }
    }

    fn name(self) -> String {
        match self {
            Self::Control {
                device,
                control,
                way,
                ..
            } => row_name(device, control, way),
            Self::Key { device, key, .. } => {
                let id = format!("key-{}-{}", device.key, key.key);
                if top_i18n::active().has_message(&id) {
                    top_i18n::tr(&id)
                } else {
                    key.label.into()
                }
            }
            Self::Picker { .. } => t!("controls-key-picker"),
        }
    }

    /// A key or picker button is pressed like a button.
    const fn kind(self) -> ControlKind {
        match self {
            Self::Control { control, .. } => control.kind,
            Self::Key { .. } | Self::Picker { .. } => ControlKind::Action {
                bit: 0,
                latching: false,
            },
        }
    }

    const fn way(self) -> Way {
        match self {
            Self::Control { way, .. } => way,
            Self::Key { .. } | Self::Picker { .. } => Way::High,
        }
    }
}

/// The default sources of a device: of its controls, of its keys, and of its
/// key picker.
struct Defaults {
    controls: Vec<Vec<HostSource>>,
    keys: Vec<Vec<HostSource>>,
    picker: Option<Control>,
}

impl Defaults {
    /// The sources of a line: the stored ones, else the default ones.
    fn sources(&self, rows: &DeclaredBindings, path: DevicePath, line: Line) -> Vec<HostSource> {
        match line {
            Line::Control {
                device,
                place,
                control,
                ..
            } => rows
                .row(path, device.key, control.key)
                .map_or_else(|| self.controls[place].clone(), <[HostSource]>::to_vec),
            Line::Key { device, place, key } => rows
                .row(path, device.key, key.key)
                .map_or_else(|| self.keys[place].clone(), <[HostSource]>::to_vec),
            Line::Picker { device } => rows
                .picker(path, device.key)
                .unwrap_or(self.picker)
                .into_iter()
                .map(HostSource::Control)
                .collect(),
        }
    }
}

/// The peripheral that the page shows in place of a port's own device.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Choice {
    system: System,
    section: usize,
    device: usize,
}

const fn is_port(path: DevicePath) -> bool {
    path.port != DevicePath::CONSOLE.port && path.sockets[0] == 0
}

/// The place of the device in a port: the plugged one, else the first.
fn plugged(port: &PortDecl, status: &PortStatus) -> usize {
    status
        .device(port.path)
        .and_then(|id| port.devices.iter().position(|device| device.id == id))
        .unwrap_or(0)
}

/// Whether a plugged device measures the light at the pointer.
pub(super) fn measures_light(ports: &[PortDecl], status: &PortStatus) -> bool {
    ports.iter().any(|port| {
        let id = status.device(port.path);
        port.devices
            .iter()
            .filter(|device| Some(device.id) == id)
            .filter_map(|device| device.controls)
            .any(has_light_probe)
    })
}

/// By port, then the console and the units in a socket.
fn order(path: DevicePath) -> (bool, u32, [u8; 3]) {
    (!is_port(path), path.port, path.sockets)
}

/// The settings that put a device in each port, and their rows. Empty for a
/// system whose ports hold what a start gives them.
fn port_options(system: System) -> (&'static [&'static str], Vec<OptionDef>) {
    use crate::launch::{a8, a5200};
    let (keys, (_, mut options)) = match system {
        System::Atari8Bit => (&a8::PORT_KEYS[..], a8::option_schema()),
        System::Atari5200 => (&a5200::PORT_KEYS[..], a5200::option_schema()),
        _ => return (&[], Vec::new()),
    };
    options.retain(|option| keys.contains(&option.key.as_str()));
    (keys, options)
}

/// The devices with keys while a game runs, for the panel (ADR-0067 K9).
pub(super) fn plugged_keys(
    ports: &'static [PortDecl],
    status: &PortStatus,
) -> Vec<(DevicePath, &'static DeviceKeys)> {
    let mut found: Vec<_> = ports
        .iter()
        .filter_map(|port| Some((port.path, port.devices.get(plugged(port, status))?.keys?)))
        .collect();
    found.sort_by_key(|&(path, _)| order(path));
    found
}

/// Pair each declared section of a mixed Controls page with its index in
/// `ControlsPage::ports`. Top-level player ports occupy their numbered slot
/// (`0..layout.ports()`); console devices and sub-ports append after the older
/// layout's sections (which may include an older Console section at index 2,
/// as on Master System / SC-3000 and Atari 2600).
fn mixed_page_sections(layout: Layout, sections: &[Section]) -> Vec<(usize, Section)> {
    let mut next_extra = (0..3)
        .filter(|&index| library::binding_section(layout, index).is_some())
        .count();
    let mut mapped = Vec::new();
    for &section in sections {
        if !section.declared() {
            continue;
        }
        let path = section.port.path;
        let port = if path.sockets == [0; 3]
            && path != DevicePath::CONSOLE
            && let Ok(port) = usize::try_from(path.port)
            && port < layout.ports()
        {
            port
        } else {
            let port = next_extra;
            next_extra += 1;
            port
        };
        mapped.push((port, section));
    }
    mapped
}

/// What is plugged in when `section` holds its device.
fn with(sections: &[Section], section: Section) -> Vec<(DevicePath, &'static DeviceDecl)> {
    sections
        .iter()
        .filter(|other| other.port.path != section.port.path)
        .chain([&section])
        .map(|section| (section.port.path, section.device()))
        .collect()
}

/// The stored rows, of a game over those of every game.
fn stored(config: &Config, game: Option<&str>) -> DeclaredBindings {
    let mut rows = DeclaredBindings::default();
    for (key, value) in &config.options {
        rows.read(key, value);
    }
    if let Some(own) = game.and_then(|game| config.game_options.get(game)) {
        let mut game_rows = DeclaredBindings::default();
        for (key, value) in own {
            game_rows.read(key, value);
        }
        rows.overlay(game_rows);
    }
    rows
}

/// Every control's sources: the stored ones, else the default ones.
fn sources(
    rows: &DeclaredBindings,
    path: DevicePath,
    controls: &DeviceControls,
    defaults: &[Vec<HostSource>],
) -> Vec<Vec<HostSource>> {
    controls
        .controls
        .iter()
        .zip(defaults)
        .map(|(control, default)| {
            rows.row(path, controls.key, control.key)
                .map_or_else(|| default.clone(), <[HostSource]>::to_vec)
        })
        .collect()
}

/// A control's name in the player's language, else as the family declares it.
fn control_name(device: &DeviceControls, control: &ControlSpec) -> String {
    let id = format!("control-{}-{}", device.key, control.key);
    if top_i18n::active().has_message(&id) {
        top_i18n::tr(&id)
    } else {
        control.label.into()
    }
}

fn way_name(hint: Hint, kind: ControlKind, way: Way) -> String {
    let high = way == Way::High;
    match hint {
        Hint::Stick { axis, .. } => direction(axis, high),
        Hint::Knob | Hint::Spin => turn(high),
        _ if matches!(kind, ControlKind::Relative { .. }) => turn(high),
        _ if high => t!("controls-way-higher"),
        _ => t!("controls-way-lower"),
    }
}

fn turn(high: bool) -> String {
    if high {
        t!("controls-way-clockwise")
    } else {
        t!("controls-way-counterclockwise")
    }
}

fn direction(axis: Axis, positive: bool) -> String {
    match (axis, positive) {
        (Axis::X, false) => t!("controls-way-left"),
        (Axis::X, true) => t!("controls-way-right"),
        (Axis::Y, false) => t!("controls-way-up"),
        (Axis::Y, true) => t!("controls-way-down"),
    }
}

/// A row's name: the control, and which way when it has two.
fn row_name(device: &DeviceControls, control: &ControlSpec, way: Way) -> String {
    let name = control_name(device, control);
    if edit::ways(control.kind).len() < 2 {
        name
    } else {
        t!(
            "controls-way-row",
            control = name,
            way = way_name(control.hint, control.kind, way)
        )
    }
}

fn move_name(by: HostMove) -> String {
    match by {
        HostMove::Control(control) => library::control_label(control, &key_label),
        HostMove::Stick {
            slot,
            stick,
            axis,
            positive,
        } => {
            let (number, way) = (usize::from(slot) + 1, direction(axis, positive));
            match stick {
                Side::Left => t!("controls-source-left-stick", number = number, way = way),
                Side::Right => t!("controls-source-right-stick", number = number, way = way),
            }
        }
        HostMove::Trigger { slot, side } => {
            let number = usize::from(slot) + 1;
            match side {
                Side::Left => t!("controls-source-left-trigger", number = number),
                Side::Right => t!("controls-source-right-trigger", number = number),
            }
        }
        HostMove::Mouse { axis, positive } => {
            t!("controls-source-mouse", way = direction(axis, positive))
        }
        HostMove::PointerLight => t!("controls-source-pointer-light"),
        HostMove::PointerPress => t!("controls-source-pointer-press"),
    }
}

/// Whether the desk has it: a key or the mouse, not a controller.
const fn at_desk(by: HostMove) -> bool {
    matches!(
        by,
        HostMove::Control(Control::Key(_))
            | HostMove::Mouse { .. }
            | HostMove::PointerLight
            | HostMove::PointerPress
    )
}

/// What moves a control this way, joined, or `None`.
fn names(sources: &[HostSource], way: Way, which: impl Fn(HostMove) -> bool) -> Option<String> {
    let names: Vec<_> = edit::moves(sources, way)
        .into_iter()
        .filter(|&by| which(by))
        .map(move_name)
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// Put a player's card in the place of the one that the port has.
pub(super) fn replace_card(cards: &mut Vec<PlayerCard>, card: PlayerCard) {
    cards.retain(|other| other.port != card.port);
    cards.push(card);
    cards.sort_by_key(|card| card.port);
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    fn declared_family(&self, system: System) -> Option<&'static dyn FamilyRuntime> {
        self.families
            .iter()
            .find(|(family, _)| {
                family.system() == system
                    || (*family == top_content::Family::Jaguar && system == System::JaguarCd)
            })
            .map(|(_, family)| *family)
            .filter(|family| !family.ports().is_empty())
    }

    /// The running game is of a family that declares all its devices. A hosted
    /// core has the controls of its own layout.
    pub(super) fn declared_game(&self) -> bool {
        self.game.as_ref().is_some_and(|game| {
            game.hosted.is_none()
                && self.families.iter().any(|(family, runtime)| {
                    *family == game.hardware_family
                        && !runtime.ports().is_empty()
                        && !runtime.keeps_older_controls()
                })
        })
    }

    /// Whether a device in the running game measures the light at the pointer.
    pub(super) fn light_probe(&self) -> bool {
        let Some(game) = self.game.as_ref().filter(|game| game.hosted.is_none()) else {
            return false;
        };
        let family = self
            .families
            .iter()
            .find(|(family, _)| *family == game.hardware_family);
        family.is_some_and(|(_, family)| {
            measures_light(family.ports(), &game.core.runtime.status().ports)
        })
    }

    /// The scope after a change of the rows from before.
    pub(super) fn follow_older(&self, scope: &Scope, game: Option<&str>) -> Scope {
        let mut scope = scope.clone();
        if let Some(family) = self.declared_family(scope.system) {
            scope.older = self.older_rows(scope.system, family, game);
        }
        scope
    }

    fn older_rows(
        &self,
        system: System,
        family: &dyn FamilyRuntime,
        game: Option<&str>,
    ) -> [Vec<Binding>; 2] {
        if !family.keeps_older_controls() {
            return [Vec::new(), Vec::new()];
        }
        let layout = self.options.resolve(system).1.layout;
        [None, game].map(|game| self.binding_layer(layout, game))
    }

    /// What the page edits, when its system declares its ports.
    pub(super) fn declared_scope(&self) -> Option<Scope> {
        let system = self.selected_settings_system()?;
        let family = self.declared_family(system)?;
        let game = self.controls_game();
        let running = self
            .game
            .as_ref()
            .filter(|running| Some(running.key.as_str()) == game);
        if running.is_some_and(|running| running.hosted.is_some()) {
            return None;
        }
        Some(Scope {
            system,
            ports: family.ports(),
            running: running.is_some(),
            game: game.map(str::to_owned),
            mixed: family.keeps_older_controls(),
            older: self.older_rows(system, family, game),
        })
    }

    /// [`Self::declared_scope`], while the rows of this section are declared
    /// ones.
    fn declared_at(&self, section: usize) -> Option<Scope> {
        let scope = self.declared_scope()?;
        (!scope.mixed || self.declared_section(&scope, section).is_some()).then_some(scope)
    }

    /// Whether a press may be for a declared row: the waiting one, else any on
    /// the page.
    pub(super) fn declared_press(&self) -> bool {
        match self.controls_capturing() {
            Some(target) => self.declared_at(target.port).is_some_and(|scope| {
                self.declared_section(&scope, target.port)
                    .is_some_and(|section| {
                        self.hybrid_older_rows(&scope, section, target.port)
                            .is_none_or(|older| target.row >= older)
                    })
            }),
            None => self.declared_scope().is_some_and(|scope| {
                let sections = self.declared_sections(&scope);
                !scope.mixed || sections.iter().any(Section::declared)
            }),
        }
    }

    /// What the quick menu edits: the rows of the running game when it has
    /// some, else those of every game.
    pub(super) fn declared_running(&self) -> Option<Scope> {
        let running = self.game.as_ref().filter(|game| game.hosted.is_none())?;
        let system = self.game_system(&running.key)?;
        let own = self
            .config
            .settings
            .game_options
            .get(&running.key)
            .is_some_and(|options| options.keys().any(|key| key.starts_with("input.")));
        let family = self.declared_family(system)?;
        Some(Scope {
            system,
            ports: family.ports(),
            game: own.then(|| running.key.clone()),
            running: true,
            mixed: family.keeps_older_controls(),
            older: self.older_rows(system, family, Some(&running.key)),
        })
    }

    /// Only the running game's controls follow the panel, and the paddle of
    /// player one on the Atari 2600. Global settings and other games preview
    /// their own orientation preference.
    fn binding_ports(&self, scope: &Scope) -> &'static [PortDecl] {
        if scope.system == System::Atari2600
            && let Some(game) = self.game.as_ref().filter(|_| scope.running)
        {
            return top_runtime::family::atari2600::binding_ports(
                &game.core.runtime.status().ports,
            );
        }
        if scope.system == System::Wswan {
            let panel = self
                .game
                .as_ref()
                .filter(|_| scope.running)
                .and_then(|game| game.core.runtime.status().wswan_panel);
            let vertical = panel.map_or_else(
                || {
                    self.port_setting(scope.game.as_deref(), top_session::wswan::ORIENTATION_KEY)
                        == Some("vertical")
                },
                |panel| panel.orientation == top_host_api::wswan::Orientation::Vertical,
            );
            if vertical {
                return top_runtime::family::wswan::VERTICAL_PORTS;
            }
        }
        scope.ports
    }

    /// The page's sections: the places that take a device with controls. A card
    /// slot has none. Those of a mixed page are the sections of the page from
    /// before, which has every port in this order.
    fn declared_sections(&self, scope: &Scope) -> Vec<Section> {
        let status = self.game.as_ref().filter(|_| scope.running).map_or_else(
            || {
                // The devices that the settings put in the ports.
                let (config, game) = (&self.config.settings, scope.game.as_deref());
                let ports = match scope.system {
                    System::Atari8Bit => crate::launch::a8::ports(config, game).to_vec(),
                    System::Atari2600 => top_session::A2600_PORT_KEYS
                        .iter()
                        .map(|key| {
                            self.port_setting(game, key)
                                .and_then(top_session::a2600_controller_choice)
                                .map_or(top_session::A2600_JOYSTICK, |kind| kind.code().into())
                        })
                        .collect(),
                    System::Atari5200 => crate::launch::a5200::profiles(config, game.unwrap_or(""))
                        .map(|unit| unit as u32)
                        .to_vec(),
                    System::Coleco => top_runtime::launch::coleco::Hardware::from_options(|name| {
                        self.port_setting(game, name)
                    })
                    .ports()
                    .to_vec(),
                    System::Jaguar | System::JaguarCd => {
                        crate::launch::jag::ports(config, game.unwrap_or("")).to_vec()
                    }
                    _ => Vec::new(),
                };
                let mut status = PortStatus::default();
                for (index, (place, id)) in status.devices.iter_mut().zip(ports).enumerate() {
                    *place = Some(id);
                    if matches!(scope.system, System::Jaguar | System::JaguarCd)
                        && id == 2
                        && let Some(units) = status.units.get_mut(index)
                    {
                        for unit in units.iter_mut().take(4) {
                            *unit = Some(1);
                        }
                    }
                }
                status
            },
            |game| game.core.runtime.status().ports,
        );
        // Jacks 3 and 4 are on the four-port console only.
        let two_jacks = scope.system == System::Atari5200 && {
            let game = scope.game.as_deref().unwrap_or("");
            crate::launch::a5200::two_jacks(&self.config.settings, game)
        };
        let last = if two_jacks { 1 } else { u32::MAX };
        let mut sections: Vec<_> = self
            .binding_ports(scope)
            .iter()
            .filter(|port| {
                // A unit with only a motor has nothing to map.
                let has_any = port.devices.iter().any(|device| {
                    device.controls.is_some_and(|c| !c.controls.is_empty()) || device.keys.is_some()
                });
                port.path.port <= last && (scope.mixed || has_any)
            })
            .map(|port| Section {
                port,
                device: plugged(port, &status),
            })
            .collect();
        // A dedicated pointer has no editable rows and uses the first
        // player's mouse. Keep the older console and keyboard indices.
        if scope.mixed {
            sections.retain(|section| {
                section.device().keys.is_some()
                    || section
                        .device()
                        .controls
                        .is_none_or(|c| edit::rows(c).next().is_some())
            });
        }
        sections.sort_by_key(|section| order(section.port.path));
        sections
    }

    /// The peripheral chosen in the picker, while this page has it.
    fn declared_peripheral(&self, scope: &Scope, sections: &[Section]) -> Option<(usize, Section)> {
        let choice = self
            .declared_choice
            .filter(|choice| choice.system == scope.system)?;
        let own = sections.get(choice.section)?;
        (choice.device != own.device && choice.device < own.port.devices.len()).then_some((
            choice.section,
            Section {
                device: choice.device,
                ..*own
            },
        ))
    }

    /// The section that a row or an edit names.
    fn declared_section(&self, scope: &Scope, index: usize) -> Option<Section> {
        let sections = self.declared_sections(scope);
        if index == PROFILE_BINDINGS {
            self.declared_peripheral(scope, &sections)
                .map(|(_, section)| section)
        } else if scope.mixed {
            mixed_page_sections(self.selected_layout(), &sections)
                .into_iter()
                .find_map(|(port, section)| (port == index).then_some(section))
        } else {
            sections.get(index).copied()
        }
    }

    /// The default sources of a device's controls while the other ports hold
    /// theirs.
    fn declared_defaults(
        older: &[Binding],
        sections: &[Section],
        section: Section,
    ) -> Vec<Vec<HostSource>> {
        edit::default_sources(&with(sections, section), section.port.path, older)
    }

    fn line_defaults(
        older: &[Binding],
        sections: &[Section],
        section: Section,
        rows: &DeclaredBindings,
    ) -> Defaults {
        let plugged = with(sections, section);
        Defaults {
            controls: Self::declared_defaults(older, sections, section),
            keys: edit::default_key_sources(&plugged, section.port.path, older),
            picker: edit::default_picker(&plugged, section.port.path, older, rows),
        }
    }

    /// Declared printed-card key names for the Controls page of a single game
    /// (ADR-0067 C1, C2). Empty on the global Controls page. Running titles use
    /// their staged `ContentId`; non-running library lookup hashes `"cartridge"`
    /// media (matching all current keypad families).
    fn game_key_names(&self, scope: &Scope) -> Vec<KeyNames> {
        let Some(game_key) = scope.game.as_deref() else {
            return Vec::new();
        };
        if let Some(running) = self.game.as_ref().filter(|game| game.key == game_key) {
            return running.key_names.clone();
        }
        if let Some((cached_key, cached_names)) = self.key_names_cache.borrow().as_ref()
            && cached_key == game_key
        {
            return cached_names.clone();
        }
        let names = self
            .declared_family(scope.system)
            .and_then(|family| {
                let source = self.known.get(game_key)?;
                let profile = top_content::Profile::from_key(scope.system.info().key)?;
                let read = top_runtime::attachment::read_image("cartridge", source).ok()?;
                let content_id = top_content::ContentId {
                    profile,
                    media: vec![read.medium],
                };
                Some(family.key_names(&content_id))
            })
            .unwrap_or_default();
        *self.key_names_cache.borrow_mut() = Some((game_key.to_owned(), names.clone()));
        names
    }

    /// On a mixed page, a port whose controls still come from the older layout
    /// while its keys are declared (like Jaguar) keeps its older pad rows at
    /// `0..older_rows` and places its `KeySection` at `row_offset = older_rows`.
    fn hybrid_older_rows(&self, scope: &Scope, section: Section, port: usize) -> Option<usize> {
        let layout = self.selected_layout();
        (scope.mixed
            && section.device().controls.is_none()
            && section.device().keys.is_some()
            && port < layout.ports())
        .then(|| library::control_section(layout, port, None).map_or(0, |(_, _, rows)| rows.len()))
    }

    fn section_line_at(&self, scope: &Scope, port: usize, row: usize) -> Option<(Section, Line)> {
        let section = self.declared_section(scope, port)?;
        let line = if let Some(older) = self.hybrid_older_rows(scope, section, port) {
            section.key_line_at(row.checked_sub(older)?)?
        } else {
            section.line_at(row)?
        };
        Some((section, line))
    }

    fn declared_section_rows(
        &self,
        scope: &Scope,
        sections: &[Section],
        section: Section,
        port: usize,
        older_rows: Option<usize>,
    ) -> (Vec<BindingRow>, Option<KeySection>) {
        let mut raw_lines = if older_rows.is_some() {
            Vec::new()
        } else {
            section.lines()
        };
        let control_count = raw_lines.len();
        raw_lines.extend(section.key_lines());
        let picker_line = section.picker_line();
        if let Some(line) = picker_line {
            raw_lines.push(line);
        }
        let card_names = if section.device().keys.is_some() {
            self.game_key_names(scope)
        } else {
            Vec::new()
        };
        let mut all = self.rows_for_lines(scope, sections, section, raw_lines, &card_names);
        let mut key_rows = all.split_off(control_count);
        let picker = picker_line.and_then(|_| key_rows.pop());
        let row_offset = older_rows.unwrap_or(control_count);
        let key_section = section.device().keys.map(|device| {
            let rows = stored(&self.config.settings, scope.game.as_deref());
            let typing_start = has_non_quick_keys(device)
                .then(|| rows.typing_start(section.port.path, device.key) == TypingStart::Start);
            let layout = (!device.characters.is_empty()).then(|| {
                match rows.key_layout(section.port.path, device.key) {
                    KeyLayout::Position => KeyLayoutChoice::Position,
                    KeyLayout::Character => KeyLayoutChoice::Character,
                }
            });
            KeySection {
                port,
                device,
                rows: key_rows,
                row_offset,
                typing_start,
                layout,
                picker,
            }
        });
        (all, key_section)
    }

    #[allow(clippy::too_many_lines)] // Builds rows with warnings, badges, overrides, and test state.
    fn rows_for_lines(
        &self,
        scope: &Scope,
        sections: &[Section],
        section: Section,
        raw_lines: Vec<Line>,
        card_names: &[KeyNames],
    ) -> Vec<BindingRow> {
        let path = section.port.path;
        let config = &self.config.settings;
        let [every, older] = &scope.older;
        let global = stored(config, None);
        let own = scope
            .game
            .as_deref()
            .map(|game| (game, stored(config, Some(game))));
        let active_rows = own.as_ref().map_or(&global, |(_, rows)| rows);
        let defaults = Self::line_defaults(older, sections, section, active_rows);
        let defaults_for_every = Self::line_defaults(every, sections, section, &global);
        let lines: Vec<_> = raw_lines
            .into_iter()
            .map(|of| {
                let now = defaults.sources(active_rows, path, of);
                let moves = edit::moves(&now, of.way());
                let label = match of {
                    Line::Key { device, key, .. } => {
                        let base = of.name();
                        match key_name(card_names, device.key, path, key.key) {
                            Some(card) => format!("{base} · {card}"),
                            None => base,
                        }
                    }
                    _ => of.name(),
                };
                (of, now, label, moves)
            })
            .collect();
        lines
            .iter()
            .enumerate()
            .map(|(line, (of, now, action, moves))| {
                let mut warnings = Vec::new();
                let (mut pressed, mut badge) = (false, None);
                for by in moves {
                    pressed |= self.controls_moved.contains(by);
                    let HostMove::Control(host) = *by else {
                        continue;
                    };
                    pressed |= self.controls_lit.contains(&host);
                    match host {
                        Control::Key(usage) => {
                            if let Some(hotkey) = self.hotkey(usage) {
                                warnings.push(t!(
                                    "controls-also-hotkey",
                                    control = move_name(*by),
                                    hotkey = hotkey
                                ));
                            }
                        }
                        Control::Gamepad(slot, button) => {
                            let glyphs = self
                                .known_pads
                                .get(&slot)
                                .map_or(PadGlyphSet::Generic, |pad| pad.glyphs);
                            badge = badge.or_else(|| control_badge(glyphs, pad_control(button)));
                        }
                    }
                    for (_, other) in lines
                        .iter()
                        .enumerate()
                        .filter(|(other, (.., moves))| *other != line && moves.contains(by))
                    {
                        warnings.push(t!(
                            "controls-also-row",
                            control = move_name(*by),
                            row = other.2.as_str()
                        ));
                    }
                }
                let (key, way) = (of.option(path), of.way());
                let legacy = of.legacy_option(path);
                let overridden = own.as_ref().is_some_and(|(game, _)| {
                    config.game_options.get(*game).is_some_and(|options| {
                        options.contains_key(&key)
                            || legacy.as_deref().is_some_and(|k| options.contains_key(k))
                    })
                });
                BindingRow {
                    action: action.clone(),
                    keyboard: names(now, way, at_desk),
                    controller: names(now, way, |by| !at_desk(by)),
                    warning: (!warnings.is_empty()).then(|| warnings.join(" ")),
                    overrides: overridden.then(|| {
                        names(&defaults_for_every.sources(&global, path, *of), way, |_| {
                            true
                        })
                        .unwrap_or_else(|| t!("controls-binding-none"))
                    }),
                    pressed,
                    badge,
                    analog: matches!(of, Line::Control { .. }),
                    adjust: !matches!(
                        of.kind(),
                        ControlKind::Action { .. } | ControlKind::Pointer { .. }
                    ) && edit::ways(of.kind()).first() == Some(&way),
                    ..BindingRow::default()
                }
            })
            .collect()
    }

    /// The controller of each section: the first one its rows name.
    fn declared_pads(&self, scope: &Scope, sections: &[Section]) -> Vec<Option<u8>> {
        let rows = stored(&self.config.settings, scope.game.as_deref());
        sections
            .iter()
            .map(|&section| {
                if !section.seat() {
                    return None;
                }
                if let Some(controls) = section.device().controls {
                    let defaults = Self::declared_defaults(&scope.older[1], sections, section);
                    if let Some(pad) = sources(&rows, section.port.path, controls, &defaults)
                        .iter()
                        .flatten()
                        .find_map(HostSource::pad)
                    {
                        return Some(pad);
                    }
                }
                let defaults = Self::line_defaults(&scope.older[1], sections, section, &rows);
                section.key_lines().into_iter().find_map(|line| {
                    defaults
                        .sources(&rows, section.port.path, line)
                        .iter()
                        .find_map(HostSource::pad)
                })
            })
            .collect()
    }

    fn declared_cards(&self, scope: &Scope, sections: &[Section]) -> Vec<PlayerCard> {
        self.declared_pads(scope, sections)
            .into_iter()
            .enumerate()
            .filter(|&(index, _)| {
                let section = sections[index];
                section.seat() && (!scope.mixed || section.device().controls.is_some())
            })
            .map(|(port, slot)| PlayerCard {
                port,
                slot,
                pad: slot.and_then(|slot| self.known_pads.get(&slot).cloned()),
                active: false,
            })
            .collect()
    }

    /// The devices of the picker, as a section and a place in its port.
    fn declared_choices(sections: &[Section]) -> Vec<(usize, usize)> {
        sections
            .iter()
            .enumerate()
            .take(SECTIONS.len())
            .filter(|(_, section)| section.seat())
            .flat_map(|(index, section)| {
                section
                    .port
                    .devices
                    .iter()
                    .enumerate()
                    .filter(|&(device, decl)| {
                        device != section.device && (decl.controls.is_some() || decl.keys.is_some())
                    })
                    .map(move |(device, _)| (index, device))
            })
            .collect()
    }

    /// The Controls page of a system that declares its ports.
    pub(super) fn declared_page(&self) -> Option<ControlsPage> {
        let scope = self.declared_scope().filter(|scope| !scope.mixed)?;
        Some(top_i18n::with_locale(self.bridge.locale(), || {
            self.declared_sections_page(&scope)
        }))
    }

    /// Give the ports with a declared device their rows, and append any
    /// declared console device (such as a keyboard) or sub-port, on the page
    /// from before of a mixed family.
    pub(super) fn add_declared(&self, page: &mut ControlsPage) {
        let Some(scope) = self.declared_scope().filter(|scope| scope.mixed) else {
            return;
        };
        let layout = self.selected_layout();
        let () = top_i18n::with_locale(self.bridge.locale(), || {
            let sections = self.declared_sections(&scope);
            for (port, section) in mixed_page_sections(layout, &sections) {
                let older_rows = self.hybrid_older_rows(&scope, section, port);
                let (rows, keys) =
                    self.declared_section_rows(&scope, &sections, section, port, older_rows);
                if let Some(shown) = page.ports.get_mut(port) {
                    debug_assert_eq!(
                        section.port.path.port,
                        u32::try_from(port).unwrap_or(u32::MAX),
                        "a section is at its port"
                    );
                    if let Some(older) = older_rows {
                        debug_assert_eq!(shown.rows.len(), older, "hybrid port keeps older rows");
                    } else {
                        shown.title = section.port.label.into();
                        shown.rows = rows;
                    }
                } else {
                    debug_assert_eq!(page.ports.len(), port, "appended sections stay contiguous");
                    page.ports.push(PortBindings {
                        title: section.port.label.into(),
                        device: None,
                        rows,
                    });
                }
                if let Some(keys) = keys {
                    page.keys.push(keys);
                }
            }
            for card in &mut page.players {
                let keys_pressed = page
                    .keys
                    .iter()
                    .find(|keys| keys.port == card.port)
                    .is_some_and(|keys| {
                        keys.rows.iter().any(|row| row.pressed)
                            || keys.picker.as_ref().is_some_and(|row| row.pressed)
                    });
                card.active |= keys_pressed;
            }
            for mut card in self.declared_cards(&scope, &sections) {
                let rows = page.ports.get(card.port).map(|port| &port.rows);
                let keys_pressed = page
                    .keys
                    .iter()
                    .find(|keys| keys.port == card.port)
                    .is_some_and(|keys| {
                        keys.rows.iter().any(|row| row.pressed)
                            || keys.picker.as_ref().is_some_and(|row| row.pressed)
                    });
                card.active =
                    rows.is_some_and(|rows| rows.iter().any(|row| row.pressed)) || keys_pressed;
                replace_card(&mut page.players, card);
            }
            page.vibration = self.vibration_rows(&scope);
        });
    }

    fn declared_sections_page(&self, scope: &Scope) -> ControlsPage {
        let sections = self.declared_sections(scope);
        let (port_keys, options) = port_options(scope.system);
        let mut keys = Vec::new();
        let ports: Vec<_> = sections
            .iter()
            .enumerate()
            .map(|(index, &section)| {
                let (rows, key_section) =
                    self.declared_section_rows(scope, &sections, section, index, None);
                if let Some(key_section) = key_section {
                    keys.push(key_section);
                }
                PortBindings {
                    title: section
                        .localized_title()
                        .unwrap_or_else(|| section.port.label.into()),
                    device: port_keys.get(index).map(ToString::to_string),
                    rows,
                }
            })
            .collect();
        let selected = self.declared_peripheral(scope, &sections);
        let catalog = DeviceCatalog {
            port: selected.map_or(0, |(port, _)| port),
            choices: Self::declared_choices(&sections)
                .into_iter()
                .map(|(index, device)| PeripheralChoice {
                    section: "",
                    name: sections[index].port.devices[device].label,
                    ports: std::slice::from_ref(&SECTIONS[index]),
                })
                .collect(),
            selected: selected.map(|(_, section)| {
                let (rows, key_section) =
                    self.declared_section_rows(scope, &sections, section, PROFILE_BINDINGS, None);
                if let Some(key_section) = key_section {
                    keys.push(key_section);
                }
                PortBindings {
                    title: section.device().label.into(),
                    device: None,
                    rows,
                }
            }),
        };
        let mut players = self.declared_cards(scope, &sections);
        for card in &mut players {
            let (shown, keys_port) = catalog
                .selected
                .as_ref()
                .filter(|_| catalog.port == card.port)
                .map_or((&ports[card.port], card.port), |selected| {
                    (selected, PROFILE_BINDINGS)
                });
            let keys_pressed = keys
                .iter()
                .find(|section| section.port == keys_port)
                .is_some_and(|section| {
                    section.rows.iter().any(|row| row.pressed)
                        || section.picker.as_ref().is_some_and(|row| row.pressed)
                });
            card.active = shown.rows.iter().any(|row| row.pressed) || keys_pressed;
        }
        ControlsPage {
            vibration: self.vibration_rows(scope),
            catalog,
            ports,
            players,
            options,
            keys,
            ..ControlsPage::default()
        }
    }

    /// The stick or trigger that the player moved for the waiting row.
    pub(super) fn declared_move(&mut self) -> Option<HostMove> {
        let waiting = self.controls_capturing();
        if waiting.is_none_or(|target| self.declared_at(target.port).is_none()) {
            self.move_watch = None;
            return None;
        }
        let mut input = self.input.clone();
        let (sticks, triggers) = (input.raw_sticks(), input.raw_triggers());
        self.move_watch
            .get_or_insert(MoveWatch::new(sticks, triggers))
            .moved(sticks, triggers)
    }

    /// Test mode on a declared page: light the sticks and triggers that are
    /// held. The last ones stay lit. Returns whether something changed.
    pub(super) fn test_moves(&mut self, pressed: &[Control]) -> bool {
        let moved = if self.declared_press() {
            let mut input = self.input.clone();
            edit::held(input.raw_sticks(), input.raw_triggers())
        } else {
            Vec::new()
        };
        if moved == self.controls_moved || moved.is_empty() && pressed.is_empty() {
            return false;
        }
        if pressed.is_empty() {
            // A trigger is a button too, which was pressed a little earlier.
            self.controls_lit.retain(|control| {
                moved.iter().any(|by| match (*by, *control) {
                    (HostMove::Trigger { slot, side }, Control::Gamepad(pad, button)) => {
                        let same = match side {
                            Side::Left => Button::L2,
                            Side::Right => Button::R2,
                        };
                        slot == pad && button == same
                    }
                    _ => false,
                })
            });
        }
        self.controls_moved = moved;
        true
    }

    /// The answer to a waiting row. Returns whether the page is a declared
    /// one.
    pub(super) fn capture_declared(&mut self, target: BindingTarget, by: HostMove) -> bool {
        let Some(scope) = self.declared_at(target.port) else {
            return false;
        };
        if let Some(section) = self.declared_section(&scope, target.port)
            && self
                .hybrid_older_rows(&scope, section, target.port)
                .is_some_and(|older| target.row < older)
        {
            return false;
        }
        let locale = self.bridge.locale().clone();
        let outcome = top_i18n::with_locale(&locale, || self.declared_answer(&scope, target, by));
        self.finish_controls_capture(outcome);
        true
    }

    fn declared_answer(&mut self, scope: &Scope, target: BindingTarget, by: HostMove) -> String {
        let Some((section, line)) = self.section_line_at(scope, target.port, target.row) else {
            return t!("controls-row-gone");
        };
        let (row, way) = (line.name(), line.way());
        match by {
            HostMove::Control(Control::Key(0x29)) => {
                return t!("controls-row-cancelled", row = row);
            }
            HostMove::Control(Control::Key(0x2b)) => return t!("controls-row-tab", row = row),
            // System keys (Command / Windows) always stay with the host
            // (ADR-0067 §4.2 H7, Q4), so refuse them on key and picker rows.
            HostMove::Control(Control::Key(usage))
                if matches!(line, Line::Key { .. } | Line::Picker { .. })
                    && top_runtime::input::is_system_key(usage) =>
            {
                return t!("controls-row-cancelled", row = row);
            }
            // A key is pressed by a key or a button.
            HostMove::Stick { .. } if matches!(line, Line::Key { .. }) => {
                return t!("controls-row-cancelled", row = row);
            }
            _ => {}
        }
        let path = section.port.path;
        let rows = stored(&self.config.settings, scope.game.as_deref());
        if let Line::Picker { device } = line {
            let key = picker_key(path, device.key);
            if by == HostMove::Control(Control::Key(0x4c)) {
                self.store_options(scope, [(key, "null".into())]);
                return t!("controls-row-unbound", row = row);
            }
            let control = match by {
                // South confirms the selected key inside the picker, so it
                // cannot be bound as the hold button itself.
                HostMove::Control(Control::Gamepad(_, Button::B)) => {
                    return t!("controls-row-cancelled", row = row);
                }
                HostMove::Control(control) => control,
                HostMove::Trigger { slot, side } => Control::Gamepad(
                    slot,
                    match side {
                        Side::Left => Button::L2,
                        Side::Right => Button::R2,
                    },
                ),
                _ => return t!("controls-row-cancelled", row = row),
            };
            let value = serde_json::to_string(&Some(control)).expect("serializable control");
            self.store_options(scope, [(key, value)]);
            return t!("controls-row-bound", control = move_name(by), row = row);
        }
        let defaults = Self::line_defaults(
            &scope.older[1],
            &self.declared_sections(scope),
            section,
            &rows,
        );
        let mut now = defaults.sources(&rows, path, line);
        let before = now.clone();
        let outcome = if by == HostMove::Control(Control::Key(0x4c)) {
            edit::clear(&mut now, way);
            t!("controls-row-unbound", row = row)
        } else {
            edit::assign(&mut now, line.kind(), way, by);
            t!("controls-row-bound", control = move_name(by), row = row)
        };
        if now != before {
            self.store_declared(scope, [(line.option(path), now)].into());
        }
        outcome
    }

    fn store_declared(&mut self, scope: &Scope, rows: Vec<(String, Vec<HostSource>)>) {
        if rows.is_empty() {
            return;
        }
        let rows = rows.into_iter().map(|(key, row)| {
            let value = if row.is_empty() {
                "null".into()
            } else {
                serde_json::to_string(&row).expect("serializable sources")
            };
            (key, value)
        });
        self.store_options(scope, rows);
    }

    fn store_options(&mut self, scope: &Scope, rows: impl IntoIterator<Item = (String, String)>) {
        let config = &mut self.config.settings;
        let options = match &scope.game {
            Some(game) => config.game_options.entry(game.clone()).or_default(),
            None => &mut config.options,
        };
        options.extend(rows);
        self.bindings_changed();
    }

    /// An edit of a declared page. Returns whether it was one. The reset of a
    /// whole game is the same on every page.
    pub(super) fn declared_edit(&mut self, edit: &BindingEdit) -> bool {
        let Some(scope) = self.declared_scope() else {
            return false;
        };
        if scope.mixed {
            let port = match *edit {
                BindingEdit::Adjust(target) | BindingEdit::UseGlobal(target) => Some(target.port),
                BindingEdit::Reset(port)
                | BindingEdit::SetTypingStart { port, .. }
                | BindingEdit::SetKeyLayout { port, .. } => Some(port),
                BindingEdit::Vibration(..) => None,
                // The picker, the players and a conflict are of the page from
                // before.
                _ => return false,
            };
            if port.is_some_and(|port| self.declared_at(port).is_none()) {
                return false;
            }
            if let BindingEdit::UseGlobal(target) = *edit
                && let Some(section) = self.declared_section(&scope, target.port)
                && self
                    .hybrid_older_rows(&scope, section, target.port)
                    .is_some_and(|older| target.row < older)
            {
                return false;
            }
            if let BindingEdit::Reset(port) = *edit
                && let Some(section) = self.declared_section(&scope, port)
                && self.hybrid_older_rows(&scope, section, port).is_some()
            {
                self.forget_declared(&scope, port, None);
                return false;
            }
        }
        match *edit {
            BindingEdit::SelectPeripheral { port, choice } => {
                let choices = Self::declared_choices(&self.declared_sections(&scope));
                self.declared_choice = choice
                    .and_then(|index| choices.get(index))
                    .filter(|(section, _)| *section == port)
                    .map(|&(section, device)| Choice {
                        system: scope.system,
                        section,
                        device,
                    });
            }
            BindingEdit::Adjust(target) => self.open_adjust(&scope, target.port, target.row),
            BindingEdit::Reset(port) => self.forget_declared(&scope, port, None),
            BindingEdit::UseGlobal(target) => {
                self.forget_declared(&scope, target.port, Some(target.row));
            }
            BindingEdit::SwapPlayers(a, b) => {
                let note = self.swap_declared(&scope, a, b);
                self.say_controls_note(note);
            }
            BindingEdit::ResolveConflict(_) => {}
            BindingEdit::Vibration(index, edit) => self.edit_vibration(&scope, index, edit),
            BindingEdit::SetTypingStart { port, start } => {
                self.set_declared_typing_start(&scope, port, start);
            }
            BindingEdit::SetKeyLayout { port, layout } => {
                self.set_declared_key_layout(&scope, port, layout);
            }
            BindingEdit::ResetGame => return false,
        }
        true
    }

    /// Store **Keyboard layout** (`position` or `character`, ADR-0067 §4.4
    /// H12–H16) and apply at once without restarting the game.
    fn set_declared_key_layout(&mut self, scope: &Scope, port: usize, layout: KeyLayoutChoice) {
        let Some(section) = self.declared_section(scope, port) else {
            return;
        };
        let Some(device) = section.device().keys else {
            return;
        };
        if device.characters.is_empty() {
            return;
        }
        let key = layout_key(section.port.path, device.key);
        let chosen = match layout {
            KeyLayoutChoice::Position => KeyLayout::Position,
            KeyLayoutChoice::Character => KeyLayout::Character,
        };
        let value = match chosen {
            KeyLayout::Position => "position",
            KeyLayout::Character => "character",
        };
        if let Some(game) = &scope.game {
            let global_default =
                stored(&self.config.settings, None).key_layout(section.port.path, device.key);
            if chosen == global_default {
                if let Some(options) = self.config.settings.game_options.get_mut(game) {
                    options.remove(&key);
                    if options.is_empty() {
                        self.config.settings.game_options.remove(game);
                    }
                }
            } else {
                self.config
                    .settings
                    .game_options
                    .entry(game.clone())
                    .or_default()
                    .insert(key, value.into());
            }
        } else if chosen == KeyLayout::Character {
            self.config.settings.options.insert(key, value.into());
        } else {
            self.config.settings.options.remove(&key);
        }
        self.bindings_changed();
    }

    /// Store **Type when the game starts** (ADR-0067 §4.2 H11) and apply at
    /// once without restarting the game (H16).
    fn set_declared_typing_start(&mut self, scope: &Scope, port: usize, start: bool) {
        let Some(section) = self.declared_section(scope, port) else {
            return;
        };
        let Some(device) = section.device().keys else {
            return;
        };
        let key = typing_key(section.port.path, device.key);
        let value = if start { "start" } else { "menu" };
        if let Some(game) = &scope.game {
            let global_default = stored(&self.config.settings, None)
                .typing_start(section.port.path, device.key)
                == TypingStart::Start;
            if start == global_default {
                if let Some(options) = self.config.settings.game_options.get_mut(game) {
                    options.remove(&key);
                    if options.is_empty() {
                        self.config.settings.game_options.remove(game);
                    }
                }
            } else {
                self.config
                    .settings
                    .game_options
                    .entry(game.clone())
                    .or_default()
                    .insert(key, value.into());
            }
        } else if start {
            self.config.settings.options.insert(key, value.into());
        } else {
            self.config.settings.options.remove(&key);
        }
        self.bindings_changed();
    }

    /// Drop the stored rows of a section, or the one of a row.
    fn forget_declared(&mut self, scope: &Scope, port: usize, row: Option<usize>) {
        let Some(section) = self.declared_section(scope, port) else {
            return;
        };
        let path = section.port.path;
        let keys: Vec<_> = if let Some(row) = row {
            self.section_line_at(scope, port, row)
                .map(|(_, line)| line)
                .into_iter()
                .flat_map(|line| std::iter::once(line.option(path)).chain(line.legacy_option(path)))
                .collect()
        } else {
            let key_meta = section.device().keys.into_iter().flat_map(|device| {
                [
                    layout_key(path, device.key),
                    typing_key(path, device.key),
                    picker_key(path, device.key),
                ]
            });
            section
                .lines()
                .into_iter()
                .chain(section.key_lines())
                .flat_map(|line| std::iter::once(line.option(path)).chain(line.legacy_option(path)))
                .chain(key_meta)
                .chain(vibration::keys(scope, section))
                .collect()
        };
        self.forget_options(scope, &keys);
    }

    /// Drop stored settings of the page: those of its game, or for every game.
    fn forget_options(&mut self, scope: &Scope, keys: &[String]) {
        let config = &mut self.config.settings;
        let mut changed = false;
        match &scope.game {
            None => {
                for key in keys {
                    changed |= config.options.remove(key).is_some();
                }
            }
            Some(game) => {
                if let Some(options) = config.game_options.get_mut(game) {
                    for key in keys {
                        changed |= options.remove(key).is_some();
                    }
                    if options.is_empty() {
                        config.game_options.remove(game);
                    }
                }
            }
        }
        if changed {
            self.bindings_changed();
        }
    }

    /// "Assign by press" on a declared page.
    pub(super) fn assign_declared(&mut self, port: usize, slot: u8) -> Option<String> {
        let scope = self.declared_scope().filter(|scope| !scope.mixed)?;
        Some(self.assign_declared_in(&scope, port, slot))
    }

    pub(super) fn assign_declared_in(&mut self, scope: &Scope, port: usize, slot: u8) -> String {
        let player = player_title(port);
        let before = self.declared_pads(scope, &self.declared_sections(scope));
        if before.get(port).copied().flatten().is_none() {
            return t!("controls-assign-no-rows", player = player);
        }
        self.move_declared(scope, &before, &assign_slot(&before, port, slot));
        t!(
            "controls-assign-done",
            controller = self.pad_title(slot),
            player = player
        )
    }

    pub(super) fn swap_declared(&mut self, scope: &Scope, a: usize, b: usize) -> String {
        let before = self.declared_pads(scope, &self.declared_sections(scope));
        if [a, b]
            .iter()
            .any(|&port| before.get(port).copied().flatten().is_none())
        {
            return t!("controls-swap-nothing");
        }
        self.move_declared(scope, &before, &swap_slots(&before, a, b));
        t!(
            "controls-swap-done",
            first = player_title(a),
            second = player_title(b)
        )
    }

    /// The controller of each port of a mixed page: the one of its declared
    /// rows, else the one of its `older` rows.
    pub(super) fn mixed_slots(&self, scope: &Scope, older: &[Option<u8>]) -> Vec<Option<u8>> {
        let sections = self.declared_sections(scope);
        let mut slots = older.to_vec();
        for (port, pad) in self
            .declared_pads(scope, &sections)
            .into_iter()
            .enumerate()
            .filter(|&(port, _)| sections[port].device().controls.is_some())
        {
            if let Some(slot) = slots.get_mut(port) {
                *slot = pad;
            }
        }
        slots
    }

    /// Give each port another controller, for every device that it takes.
    pub(super) fn move_declared(
        &mut self,
        scope: &Scope,
        before: &[Option<u8>],
        after: &[Option<u8>],
    ) {
        let sections = self.declared_sections(scope);
        let rows = stored(&self.config.settings, scope.game.as_deref());
        let mut moved = Vec::new();
        let mut moved_pickers = Vec::new();
        for (section, pads) in sections.iter().zip(before.iter().zip(after)) {
            let (Some(from), Some(to)) = pads else {
                continue;
            };
            if from == to {
                continue;
            }
            let path = section.port.path;
            for device in 0..section.port.devices.len() {
                let section = Section { device, ..*section };
                let defaults = Self::line_defaults(&scope.older[1], &sections, section, &rows);
                let mut seen = std::collections::BTreeSet::new();
                for line in section.lines().into_iter().chain(section.key_lines()) {
                    let option = line.option(path);
                    if !seen.insert(option.clone()) {
                        continue;
                    }
                    let old = defaults.sources(&rows, path, line);
                    let mut new = old.clone();
                    for source in &mut new {
                        source.move_pad(*from, *to);
                    }
                    if new != old {
                        moved.push((option, new));
                    }
                }
                if let Some(Line::Picker { device: keys }) = section.picker_line() {
                    let current = rows.picker(path, keys.key).unwrap_or(defaults.picker);
                    if let Some(Control::Gamepad(slot, button)) = current
                        && slot == *from
                    {
                        let next = Some(Control::Gamepad(*to, button));
                        moved_pickers.push((
                            picker_key(path, keys.key),
                            serde_json::to_string(&next).expect("serializable control"),
                        ));
                    }
                }
            }
        }
        self.store_declared(scope, moved);
        if !moved_pickers.is_empty() {
            self.store_options(scope, moved_pickers);
        }
    }

    /// The running game's players for the quick menu.
    pub(super) fn declared_players(&self, scope: &Scope) -> Vec<PlayerCard> {
        self.declared_cards(scope, &self.declared_sections(scope))
    }
}
