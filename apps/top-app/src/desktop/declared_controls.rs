// SPDX-License-Identifier: MPL-2.0
//! The Controls page of a family that declares its ports (ADR-0065 §11).
//!
//! The page has one section per port, and the console's own controls last. A
//! section shows the device in the port: the plugged one of a running game,
//! else the first that the port takes. The peripheral picker shows the others.
//! No session is needed. A family without a declaration never gets here.

use top_host_api::{
    DeviceControls, DeviceKeys, DevicePath,
    controls::{Axis, ControlKind, ControlSpec, Hint, Side},
};
use top_i18n::t;
use top_platform_sdl::key_label;
use top_runtime::{
    PortStatus,
    config::Config,
    family::{DeviceDecl, PortDecl},
    input::{
        Button, Control, DeclaredBindings, HostSource, InputProvider,
        edit::{self, HostMove, MoveWatch, Way},
        has_light_probe, option_key,
    },
};
use top_ui::{
    PadGlyphSet,
    game_list::System,
    settings::{
        BindingEdit, BindingRow, BindingTarget, ControlsPage, DeviceCatalog, PROFILE_BINDINGS,
        PeripheralChoice, PlayerCard, PortBindings,
        controls_model::{assign_slot, control_badge, player_title, swap_slots},
    },
};

use super::{Desktop, controls::pad_control};
use crate::library;

mod panels;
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

    /// A port of the console, which a player has.
    fn seat(&self) -> bool {
        is_port(self.port.path)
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

/// The stored rows, of a game over those of every game.
fn stored(config: &Config, game: Option<&str>) -> DeclaredBindings {
    let mut rows = DeclaredBindings::default();
    let own = game.and_then(|game| config.game_options.get(game));
    for (key, value) in config.options.iter().chain(own.into_iter().flatten()) {
        rows.read(key, value);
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

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    fn declared_ports(&self, system: System) -> Option<&'static [PortDecl]> {
        self.families
            .iter()
            .find(|(family, _)| family.system() == system)
            .map(|(_, family)| family.ports())
    }

    /// The running game is of a family that declares its ports. A hosted core
    /// has the controls of its own layout.
    pub(super) fn declared_game(&self) -> bool {
        self.game.as_ref().is_some_and(|game| {
            game.hosted.is_none()
                && self
                    .families
                    .iter()
                    .any(|(family, _)| *family == game.hardware_family)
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

    /// What the page edits, when its system declares its ports.
    pub(super) fn declared_scope(&self) -> Option<Scope> {
        let system = self.selected_settings_system()?;
        let ports = self.declared_ports(system)?;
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
            ports,
            running: running.is_some(),
            game: game.map(str::to_owned),
        })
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
        Some(Scope {
            system,
            ports: self.declared_ports(system)?,
            game: own.then(|| running.key.clone()),
            running: true,
        })
    }

    /// The page's sections: the places that take a device with controls. A card
    /// slot has none.
    fn declared_sections(&self, scope: &Scope) -> Vec<Section> {
        let status = self.game.as_ref().filter(|_| scope.running).map_or_else(
            || {
                let mut status = PortStatus::default();
                if scope.system == System::Atari8Bit {
                    // The devices that the settings put in the ports.
                    let ports =
                        crate::launch::a8::ports(&self.config.settings, scope.game.as_deref());
                    for (place, id) in status.devices.iter_mut().zip(ports) {
                        *place = Some(id);
                    }
                }
                status
            },
            |game| game.core.runtime.status().ports,
        );
        let mut sections: Vec<_> = scope
            .ports
            .iter()
            .filter(|port| {
                // A unit with only a motor has nothing to map.
                let mut controls = port.devices.iter().filter_map(|device| device.controls);
                controls.any(|device| !device.controls.is_empty())
            })
            .map(|port| Section {
                port,
                device: plugged(port, &status),
            })
            .collect();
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
        } else {
            sections.get(index).copied()
        }
    }

    /// The default sources of a device while the other ports hold theirs.
    fn declared_defaults(sections: &[Section], section: Section) -> Vec<Vec<HostSource>> {
        let path = section.port.path;
        let plugged: Vec<_> = sections
            .iter()
            .filter(|other| other.port.path != path)
            .chain([&section])
            .map(|section| (section.port.path, section.device()))
            .collect();
        edit::default_sources(&plugged, path)
    }

    fn declared_rows(
        &self,
        scope: &Scope,
        sections: &[Section],
        section: Section,
    ) -> Vec<BindingRow> {
        let Some(controls) = section.device().controls else {
            return Vec::new();
        };
        let path = section.port.path;
        let config = &self.config.settings;
        let defaults = Self::declared_defaults(sections, section);
        let global = sources(&stored(config, None), path, controls, &defaults);
        let own = scope
            .game
            .as_deref()
            .map(|game| (game, stored(config, Some(game))));
        let now = own.as_ref().map_or_else(
            || global.clone(),
            |(_, rows)| sources(rows, path, controls, &defaults),
        );
        let lines: Vec<_> = edit::rows(controls)
            .map(|(place, control, way)| {
                (
                    place,
                    control,
                    way,
                    row_name(controls, control, way),
                    edit::moves(&now[place], way),
                )
            })
            .collect();
        lines
            .iter()
            .enumerate()
            .map(|(line, (place, control, way, action, moves))| {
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
                            row = other.3.as_str()
                        ));
                    }
                }
                let key = option_key(path, controls.key, control.key);
                let overridden = own.as_ref().is_some_and(|(game, _)| {
                    config
                        .game_options
                        .get(*game)
                        .is_some_and(|options| options.contains_key(&key))
                });
                BindingRow {
                    action: action.clone(),
                    keyboard: names(&now[*place], *way, at_desk),
                    controller: names(&now[*place], *way, |by| !at_desk(by)),
                    warning: (!warnings.is_empty()).then(|| warnings.join(" ")),
                    overrides: overridden.then(|| {
                        names(&global[*place], *way, |_| true)
                            .unwrap_or_else(|| t!("controls-binding-none"))
                    }),
                    pressed,
                    badge,
                    analog: true,
                    adjust: !matches!(
                        control.kind,
                        ControlKind::Action { .. } | ControlKind::Pointer { .. }
                    ) && edit::ways(control.kind).first() == Some(way),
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
                let controls = section.device().controls.filter(|_| section.seat())?;
                let defaults = Self::declared_defaults(sections, section);
                sources(&rows, section.port.path, controls, &defaults)
                    .iter()
                    .flatten()
                    .find_map(HostSource::pad)
            })
            .collect()
    }

    fn declared_cards(&self, scope: &Scope, sections: &[Section]) -> Vec<PlayerCard> {
        self.declared_pads(scope, sections)
            .into_iter()
            .enumerate()
            .filter(|&(index, _)| sections[index].seat())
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
                    .filter(|&(device, decl)| device != section.device && decl.controls.is_some())
                    .map(move |(device, _)| (index, device))
            })
            .collect()
    }

    /// The Controls page of a system that declares its ports.
    pub(super) fn declared_page(&self) -> Option<ControlsPage> {
        let scope = self.declared_scope()?;
        Some(top_i18n::with_locale(self.bridge.locale(), || {
            self.declared_sections_page(&scope)
        }))
    }

    fn declared_sections_page(&self, scope: &Scope) -> ControlsPage {
        let sections = self.declared_sections(scope);
        let port_keys = (scope.system == System::Atari8Bit).then_some(crate::launch::a8::PORT_KEYS);
        let ports: Vec<_> = sections
            .iter()
            .enumerate()
            .map(|(index, &section)| PortBindings {
                title: section.port.label.into(),
                device: port_keys
                    .as_ref()
                    .and_then(|keys| keys.get(index))
                    .map(ToString::to_string),
                rows: self.declared_rows(scope, &sections, section),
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
            selected: selected.map(|(_, section)| PortBindings {
                title: section.device().label.into(),
                device: None,
                rows: self.declared_rows(scope, &sections, section),
            }),
        };
        let mut players = self.declared_cards(scope, &sections);
        for card in &mut players {
            let shown = catalog
                .selected
                .as_ref()
                .filter(|_| catalog.port == card.port)
                .unwrap_or(&ports[card.port]);
            card.active = shown.rows.iter().any(|row| row.pressed);
        }
        ControlsPage {
            vibration: self.vibration_rows(scope),
            catalog,
            ports,
            players,
            options: if scope.system == System::Atari8Bit {
                crate::launch::a8::option_schema()
                    .1
                    .into_iter()
                    .filter(|option| crate::launch::a8::PORT_KEYS.contains(&option.key.as_str()))
                    .collect()
            } else {
                Vec::new()
            },
            ..ControlsPage::default()
        }
    }

    /// The stick or trigger that the player moved for the waiting row.
    pub(super) fn declared_move(&mut self) -> Option<HostMove> {
        if self.controls_capturing().is_none() || self.declared_scope().is_none() {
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
        let moved = if self.declared_scope().is_some() {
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
        let Some(scope) = self.declared_scope() else {
            return false;
        };
        let locale = self.bridge.locale().clone();
        let outcome = top_i18n::with_locale(&locale, || self.declared_answer(&scope, target, by));
        self.finish_controls_capture(outcome);
        true
    }

    fn declared_answer(&mut self, scope: &Scope, target: BindingTarget, by: HostMove) -> String {
        let found = self
            .declared_section(scope, target.port)
            .and_then(|section| {
                let controls = section.device().controls?;
                let row = edit::rows(controls).nth(target.row)?;
                Some((section, controls, row))
            });
        let Some((section, controls, (place, control, way))) = found else {
            return t!("controls-row-gone");
        };
        let row = row_name(controls, control, way);
        match by {
            HostMove::Control(Control::Key(0x29)) => {
                return t!("controls-row-cancelled", row = row);
            }
            HostMove::Control(Control::Key(0x2b)) => return t!("controls-row-tab", row = row),
            _ => {}
        }
        let path = section.port.path;
        let defaults = Self::declared_defaults(&self.declared_sections(scope), section);
        let rows = stored(&self.config.settings, scope.game.as_deref());
        let mut now = sources(&rows, path, controls, &defaults).swap_remove(place);
        let before = now.clone();
        let outcome = if by == HostMove::Control(Control::Key(0x4c)) {
            edit::clear(&mut now, way);
            t!("controls-row-unbound", row = row)
        } else {
            edit::assign(&mut now, control.kind, way, by);
            t!("controls-row-bound", control = move_name(by), row = row)
        };
        if now != before {
            self.store_declared(
                scope,
                [(option_key(path, controls.key, control.key), now)].into(),
            );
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
            BindingEdit::ResetGame => return false,
        }
        true
    }

    /// Drop the stored rows of a section, or the one of a row.
    fn forget_declared(&mut self, scope: &Scope, port: usize, row: Option<usize>) {
        let Some(section) = self.declared_section(scope, port) else {
            return;
        };
        let Some(controls) = section.device().controls else {
            return;
        };
        let keys: Vec<_> = edit::rows(controls)
            .enumerate()
            .filter(|(line, _)| row.is_none_or(|row| row == *line))
            .map(|(_, (_, control, _))| option_key(section.port.path, controls.key, control.key))
            .chain(
                row.is_none()
                    .then(|| vibration::keys(scope, section))
                    .into_iter()
                    .flatten(),
            )
            .collect();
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
        let scope = self.declared_scope()?;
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

    /// Give each port another controller, for every device that it takes.
    fn move_declared(&mut self, scope: &Scope, before: &[Option<u8>], after: &[Option<u8>]) {
        let sections = self.declared_sections(scope);
        let rows = stored(&self.config.settings, scope.game.as_deref());
        let mut moved = Vec::new();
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
                let Some(controls) = section.device().controls else {
                    continue;
                };
                let defaults = Self::declared_defaults(&sections, section);
                for (control, old) in controls
                    .controls
                    .iter()
                    .zip(sources(&rows, path, controls, &defaults))
                {
                    let mut new = old.clone();
                    for source in &mut new {
                        source.move_pad(*from, *to);
                    }
                    if new != old {
                        moved.push((option_key(path, controls.key, control.key), new));
                    }
                }
            }
        }
        self.store_declared(scope, moved);
    }

    /// The running game's players for the quick menu.
    pub(super) fn declared_players(&self, scope: &Scope) -> Vec<PlayerCard> {
        self.declared_cards(scope, &self.declared_sections(scope))
    }
}
