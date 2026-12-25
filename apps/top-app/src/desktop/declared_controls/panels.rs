// SPDX-License-Identifier: MPL-2.0
//! Two windows over the declared controls (ADR-0065 §11): the adjustments of
//! one analog control, and the controls on the case of the running machine. The
//! status bar names the buttons there that start a game.
//!
//! The first edits the stored sources of the page that it was opened from. The
//! second stores nothing: it moves the control in the machine.

use top_host_api::controls::{Hint, Rest};
use top_runtime::{
    Command, PortStatus,
    input::{
        AxisSource, StickCalibration, Sticks, calibration_key,
        edit::{Adjustment, adjust, adjustment, has_analog, middle, reading, reverse, stick},
        stays,
    },
    movie::MovieMode,
};
use top_ui::{
    Ui,
    adjust::{Adjust, AdjustAction, AdjustModel},
    calibration::{Calibration, CalibrationAction, CalibrationModel},
    console_panel::{ConsoleAction, ConsoleLevel, ConsolePanel, ConsoleRow},
    game_list::GameId,
    shell::ShellCommand,
};

use super::{
    ControlKind, Desktop, DeviceControls, DevicePath, HostSource, InputProvider, PortDecl, Scope,
    Section, Side, at_desk, control_name, edit, names, option_key, order, plugged, sources, stored,
    t,
};

/// How far a stick is from its rest when it is being moved. The interface
/// takes it as an arrow key a little later.
const MOVING: u16 = i16::MAX as u16 / 5;

/// The control whose adjustments are open, and the dialogs' own state.
pub(in crate::desktop) struct Adjusting {
    system: super::System,
    /// The game of the page, or `None` for every game.
    game: Option<String>,
    path: DevicePath,
    controls: &'static DeviceControls,
    /// The control's place in the declaration.
    place: usize,
    dialog: Adjust,
    /// The stick whose travel is being recorded, in front of the dialog.
    calibration: Option<((u8, Side), Calibration)>,
}

/// What a pass of the dialogs reads.
pub(in crate::desktop) struct AdjustPass {
    name: String,
    kind: ControlKind,
    row: Vec<HostSource>,
    place: f64,
    /// The first stick of the row and its raw position.
    stick: Option<((u8, Side), [i16; 2])>,
    running: bool,
}

/// What the player did in a pass of the dialogs.
#[derive(Default)]
pub(in crate::desktop) struct AdjustActions {
    pub(in crate::desktop) adjust: Vec<AdjustAction>,
    pub(in crate::desktop) calibration: Option<((u8, Side), CalibrationAction)>,
}

fn raw(sticks: &Sticks, (slot, side): (u8, Side)) -> [i16; 2] {
    let [lx, ly, rx, ry] = sticks.get(usize::from(slot)).copied().unwrap_or_default();
    match side {
        Side::Left => [lx, ly],
        Side::Right => [rx, ry],
    }
}

impl Adjusting {
    /// Draw the dialog in front.
    pub(in crate::desktop) fn show(&mut self, ui: &Ui, pass: &AdjustPass) -> AdjustActions {
        let mut actions = AdjustActions::default();
        if let Some((stick, calibration)) = &mut self.calibration {
            let number = usize::from(stick.0) + 1;
            let title = match stick.1 {
                Side::Left => t!("calibration-title-left-stick", number = number),
                Side::Right => t!("calibration-title-right-stick", number = number),
            };
            let model = CalibrationModel {
                title: &title,
                position: pass.stick.map_or([0; 2], |(_, position)| position),
                least_travel: StickCalibration::MIN_TRAVEL,
            };
            actions.calibration = calibration.show(ui, model).map(|action| (*stick, action));
            return actions;
        }
        let now = adjustment(&pass.row);
        let analog = has_analog(&pass.row);
        let stays = stays(pass.kind);
        #[allow(clippy::cast_possible_truncation)] // From -1 to 1, to be drawn.
        let place = analog.then_some(pass.place as f32);
        actions.adjust = self.dialog.show(
            ui,
            &AdjustModel {
                name: &pass.name,
                place,
                one_way: edit::ways(pass.kind).len() == 1,
                moving: pass
                    .stick
                    .is_some_and(|(_, at)| at.iter().any(|axis| axis.unsigned_abs() > MOVING)),
                sensitivity: now.sensitivity,
                dead_zone: analog.then_some(now.dead_zone),
                turn: (stays && analog).then_some(now.turn),
                center: stays && pass.running,
                calibrate: pass.stick.is_some(),
            },
        );
        actions
    }
}

/// What presses each control of the console, in declaration order.
type Presses = Vec<Vec<HostSource>>;

/// How far the player is with the buttons of the case that start a game. The
/// status bar names them until the player has pressed one and then moves a
/// controller: a console asks for several of them in a row.
#[derive(Default)]
pub(in crate::desktop) struct StartHint {
    game: Option<GameId>,
    pressed: bool,
    played: bool,
}

impl StartHint {
    /// Take the levels of a pass. `start` has the action bits of the buttons.
    fn observe(&mut self, game: GameId, start: u32, ports: &PortStatus) {
        if self.game != Some(game) {
            *self = Self {
                game: Some(game),
                ..Self::default()
            };
        }
        let console = ports.levels(DevicePath::CONSOLE);
        self.pressed |= console.is_some_and(|levels| levels.actions & start != 0);
        self.played |= self.pressed
            && (0..)
                .map_while(|port| ports.levels.get(port))
                .flatten()
                .any(|levels| levels.actions != 0);
    }
}

/// Whether the case has buttons that a player needs before a game runs
/// ([`Hint::Starts`]).
fn starts(controls: &DeviceControls) -> bool {
    let mut all = controls.controls.iter();
    all.any(|control| matches!(control.hint, Hint::Starts(_)))
}

/// The controls that a panel shows, by port and then the console. Every
/// momentary button of the case is there when one of them [`starts`] a game.
/// `presses` has what presses each.
pub(in crate::desktop) fn console_rows(
    ports: &'static [PortDecl],
    status: &PortStatus,
    presses: &[Vec<HostSource>],
) -> Vec<ConsoleRow> {
    let mut places: Vec<_> = ports.iter().collect();
    places.sort_by_key(|port| order(port.path));
    let mut rows = Vec::new();
    for port in places {
        let device = port.devices.get(plugged(port, status));
        let Some((controls, levels)) = device
            .and_then(|device| device.controls)
            .zip(status.levels(port.path))
        else {
            continue;
        };
        for (place, control) in controls.controls.iter().enumerate() {
            let console = port.path == DevicePath::CONSOLE;
            let mut sources = String::new();
            let (level, value) = match control.kind {
                ControlKind::Action {
                    bit,
                    latching: false,
                } if console && starts(controls) => {
                    let way = edit::ways(control.kind)[0];
                    let by = presses.get(place).and_then(|by| names(by, way, |_| true));
                    sources = by.unwrap_or_default();
                    (
                        ConsoleLevel::Button,
                        i32::from(levels.actions & (1 << bit) != 0),
                    )
                }
                ControlKind::Action {
                    bit,
                    latching: true,
                } => (
                    ConsoleLevel::Switch,
                    i32::from(levels.actions & (1 << bit) != 0),
                ),
                // A knob in the player's hand is the player's.
                ControlKind::Absolute {
                    slot,
                    low,
                    high,
                    rest: Rest::Stays,
                } if console => (
                    ConsoleLevel::Knob { low, high },
                    levels.axes[usize::from(slot)],
                ),
                _ => continue,
            };
            let name = control_name(controls, control);
            rows.push(ConsoleRow {
                path: port.path,
                control: control.key,
                name: if console {
                    name
                } else {
                    t!(
                        "controls-row-name",
                        action = name,
                        port = port.label.to_lowercase()
                    )
                },
                level,
                value,
                sources,
            });
        }
    }
    rows
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Open the adjustments of the control on a row.
    pub(super) fn open_adjust(&mut self, scope: &Scope, port: usize, row: usize) {
        self.declared_adjust = self.declared_section(scope, port).and_then(|section| {
            let controls = section.device().controls?;
            let (place, ..) = edit::rows(controls).nth(row)?;
            Some(Adjusting {
                system: scope.system,
                game: scope.game.clone(),
                path: section.port.path,
                controls,
                place,
                dialog: Adjust::default(),
                calibration: None,
            })
        });
    }

    /// The page and the device that the open dialog is for, while the page is
    /// there.
    fn adjusted(&self) -> Option<(&Adjusting, Scope, Section)> {
        let open = self.declared_adjust.as_ref()?;
        let scope = self
            .settings_window
            .is_open()
            .then(|| self.declared_scope())
            .flatten()
            .filter(|scope| scope.system == open.system && scope.game == open.game)?;
        let port = scope.ports.iter().find(|port| port.path == open.path)?;
        let device = port
            .devices
            .iter()
            .position(|device| device.controls == Some(open.controls))?;
        Some((open, scope, Section { port, device }))
    }

    /// The sources of every control of the adjusted device.
    fn adjusted_rows(&self, scope: &Scope, section: Section) -> Vec<Vec<HostSource>> {
        let Some(controls) = section.device().controls else {
            return Vec::new();
        };
        sources(
            &stored(&self.config.settings, scope.game.as_deref()),
            section.port.path,
            controls,
            &Self::declared_defaults(&self.declared_sections(scope), section),
        )
    }

    /// What the open dialog reads in this pass.
    pub(in crate::desktop) fn adjust_pass(&self) -> Option<AdjustPass> {
        let (open, scope, section) = self.adjusted()?;
        let row = self.adjusted_rows(&scope, section).swap_remove(open.place);
        let control = &open.controls.controls[open.place];
        let mut input = self.input.clone();
        let (sticks, triggers) = (input.raw_sticks(), input.raw_triggers());
        let rows = stored(&self.config.settings, scope.game.as_deref());
        let name = control_name(open.controls, control);
        let recorded = open.calibration.as_ref().map(|(stick, _)| *stick);
        Some(AdjustPass {
            name: top_i18n::with_locale(self.bridge.locale(), || {
                t!(
                    "controls-row-name",
                    action = name,
                    port = section.port.label.to_lowercase()
                )
            }),
            kind: control.kind,
            place: reading(&row, control.kind, sticks, triggers, &rows),
            stick: recorded
                .or_else(|| stick(&row))
                .map(|stick| (stick, raw(&sticks, stick))),
            row,
            running: scope.running
                && self.game.as_ref().is_some_and(|game| {
                    let ports = game.core.runtime.status().ports;
                    ports.levels(open.path).is_some()
                        && (open.path == DevicePath::CONSOLE
                            || ports.device(open.path) == Some(section.device().id))
                }),
        })
    }

    /// Act on what the player did in the dialogs.
    pub(in crate::desktop) fn handle_adjust(&mut self, actions: AdjustActions) {
        if let Some((stick, action)) = actions.calibration {
            if let Some(open) = &mut self.declared_adjust {
                open.calibration = None;
            }
            self.store_stick(stick, action);
        }
        for action in actions.adjust {
            match action {
                AdjustAction::Done => self.declared_adjust = None,
                AdjustAction::Calibrate => {
                    let stick = self.adjust_pass().and_then(|pass| pass.stick);
                    if let Some((open, (stick, _))) = self.declared_adjust.as_mut().zip(stick) {
                        open.calibration = Some((stick, Calibration::default()));
                    }
                }
                AdjustAction::Center => self.center_adjusted(),
                AdjustAction::Reverse => self.change_adjusted(None, reverse),
                AdjustAction::Sensitivity(sensitivity) => self.set_adjusted(None, |to| {
                    to.sensitivity = sensitivity;
                }),
                AdjustAction::Turn(turn) => self.set_adjusted(None, |to| to.turn = turn),
                // The dead zone of a stick is round: one for both its axes.
                AdjustAction::DeadZone(dead_zone) => {
                    let index = self.declared_adjust.as_ref().and_then(|open| {
                        match open.controls.controls[open.place].hint {
                            Hint::Stick { index, .. } => Some(index),
                            _ => None,
                        }
                    });
                    self.set_adjusted(index, |to| to.dead_zone = dead_zone);
                }
            }
        }
    }

    fn set_adjusted(&mut self, stick: Option<u8>, set: impl Fn(&mut Adjustment)) {
        self.change_adjusted(stick, |row| {
            let mut to = adjustment(row);
            set(&mut to);
            adjust(row, to);
        });
    }

    /// Change the sources of the control, and of the other axis of the
    /// declared stick `stick`.
    fn change_adjusted(&mut self, stick: Option<u8>, change: impl Fn(&mut [HostSource])) {
        let Some((open, scope, section)) = self.adjusted() else {
            return;
        };
        let changed = self
            .adjusted_rows(&scope, section)
            .into_iter()
            .zip(open.controls.controls)
            .enumerate()
            .filter(|(place, (_, control))| {
                *place == open.place
                    || stick.is_some()
                        && matches!(control.hint, Hint::Stick { index, .. } if Some(index) == stick)
            })
            .filter_map(|(_, (before, control))| {
                let mut row = before.clone();
                change(&mut row);
                (row != before).then(|| {
                    let key = option_key(open.path, open.controls.key, control.key);
                    (key, row)
                })
            })
            .collect();
        self.store_declared(&scope, changed);
    }

    /// Put the control of the running game in its middle.
    fn center_adjusted(&mut self) {
        let Some(open) = &self.declared_adjust else {
            return;
        };
        let control = &open.controls.controls[open.place];
        if let ControlKind::Absolute { low, high, .. } = control.kind {
            self.set_control(open.path, control.key, middle(low, high));
        }
    }

    /// The first stick that plays a port of the running game, or the left one of
    /// the controller with the port's number.
    pub(in crate::desktop) fn port_stick(&self, path: DevicePath) -> (u8, Side) {
        self.running_sources()
            .into_iter()
            .filter(|(at, _)| *at == path)
            .find_map(|(_, rows)| rows.iter().find_map(|row| stick(row)))
            .unwrap_or((u8::try_from(path.port).unwrap_or(0), Side::Left))
    }

    /// Where a stick is now, as the controller says it.
    pub(in crate::desktop) fn raw_stick(&self, stick: (u8, Side)) -> [i16; 2] {
        raw(&self.input.clone().raw_sticks(), stick)
    }

    /// Whether the mouse moves a control of the running game.
    pub(in crate::desktop) fn declared_mouse(&self) -> bool {
        self.running_sources()
            .iter()
            .flat_map(|(_, rows)| rows.iter().flatten())
            .any(|source| {
                matches!(source, HostSource::Axis(binding)
                    if matches!(binding.source, AxisSource::Mouse(_)))
            })
    }

    /// The sources of every control of the devices in the running game.
    fn running_sources(&self) -> Vec<(DevicePath, Vec<Vec<HostSource>>)> {
        let Some(scope) = self.declared_running() else {
            return Vec::new();
        };
        let game = self.game.as_ref().map(|game| game.key.as_str());
        let rows = stored(&self.config.settings, game);
        let sections = self.declared_sections(&scope);
        sections
            .iter()
            .filter_map(|&section| {
                let controls = section.device().controls?;
                let defaults = Self::declared_defaults(&sections, section);
                let path = section.port.path;
                Some((path, sources(&rows, path, controls, &defaults)))
            })
            .collect()
    }

    /// The travel belongs to the player's controller, so it is stored for
    /// every game. One that the running game has of its own, from an older
    /// settings file, would hide it and goes.
    pub(in crate::desktop) fn store_stick(
        &mut self,
        (slot, side): (u8, Side),
        action: CalibrationAction,
    ) {
        let travel = match action {
            CalibrationAction::Cancel => return,
            CalibrationAction::UseDefaults => None,
            CalibrationAction::Save(travel) => Some(StickCalibration {
                centre: travel.centre,
                min: travel.min,
                max: travel.max,
            }),
        };
        let key = calibration_key(slot, side);
        let settings = &mut self.config.settings;
        if let Some(game) = &self.game
            && let Some(own) = settings.game_options.get_mut(&game.key)
        {
            own.remove(&key);
            if own.is_empty() {
                settings.game_options.remove(&game.key);
            }
        }
        if let Some(travel) = travel {
            settings.options.insert(key, travel.to_setting());
        } else {
            settings.options.remove(&key);
        }
        self.bindings_changed();
    }

    fn set_control(&mut self, path: DevicePath, control: &'static str, value: i32) {
        let Some(game) = &mut self.game else {
            return;
        };
        if let Err(error) = game.core.send(Command::SetControl {
            path,
            control,
            value,
        }) {
            self.report(error);
        }
    }

    /// The switches and knobs of the running game.
    pub(in crate::desktop) fn console_rows(&self) -> Vec<ConsoleRow> {
        let Some(game) = self.game.as_ref().filter(|game| game.hosted.is_none()) else {
            return Vec::new();
        };
        let Some((_, family)) = self
            .families
            .iter()
            .find(|(family, _)| *family == game.family)
        else {
            return Vec::new();
        };
        let presses = self.start_case().map(|(_, presses)| presses);
        top_i18n::with_locale(self.bridge.locale(), || {
            let status = game.core.runtime.status().ports;
            console_rows(family.ports(), &status, &presses.unwrap_or_default())
        })
    }

    /// The controls on the case of the running console and what presses them,
    /// when some of them [`starts`] a game.
    fn start_case(&self) -> Option<(&'static DeviceControls, Presses)> {
        let game = self.game.as_ref().filter(|game| game.hosted.is_none())?;
        let mut families = self.families.iter();
        let (_, family) = families.find(|(family, _)| *family == game.family)?;
        let mut ports = family.ports().iter();
        let case = ports.find(|port| port.path == DevicePath::CONSOLE)?;
        let mut devices = case.devices.iter().filter_map(|device| device.controls);
        if !devices.any(starts) {
            return None;
        }
        let scope = self.declared_running()?;
        let sections = self.declared_sections(&scope);
        let section = *sections
            .iter()
            .find(|section| section.port.path == DevicePath::CONSOLE)?;
        let controls = section.device().controls?;
        let rows = sources(
            &stored(&self.config.settings, scope.game.as_deref()),
            section.port.path,
            controls,
            &Self::declared_defaults(&sections, section),
        );
        Some((controls, rows))
    }

    /// The buttons of the case that start a game, each with the key that
    /// presses it, or with the controller button when it has no key. `None`
    /// once the player has used them, and on a console without such buttons.
    pub(in crate::desktop) fn start_buttons(&mut self) -> Option<String> {
        if self.movie_plays() {
            return None;
        }
        let (controls, presses) = self.start_case()?;
        let game = self.game.as_ref()?;
        let mut buttons: Vec<_> = controls.controls.iter().zip(&presses).collect();
        buttons.retain(|(control, _)| matches!(control.hint, Hint::Starts(_)));
        let start = buttons.iter().fold(0, |bits, (control, _)| {
            let ControlKind::Action { bit, .. } = control.kind else {
                return bits;
            };
            bits | 1 << bit
        });
        let (id, ports) = (game.id, game.core.runtime.status().ports);
        self.start_hint.observe(id, start, &ports);
        if self.start_hint.played {
            return None;
        }
        Some(top_i18n::with_locale(self.bridge.locale(), || {
            let buttons: Vec<_> = buttons
                .into_iter()
                .map(|(control, by)| {
                    let name = control_name(controls, control);
                    let way = edit::ways(control.kind)[0];
                    match names(by, way, at_desk).or_else(|| names(by, way, |_| true)) {
                        Some(by) => t!("console-panel-button-key", button = name, key = by),
                        None => name,
                    }
                })
                .collect();
            buttons.join(" · ")
        }))
    }

    /// Whether a movie sets the controls.
    pub(in crate::desktop) fn movie_plays(&self) -> bool {
        self.game.as_ref().is_some_and(|game| {
            let movie = game.core.runtime.status().movie;
            movie.is_some_and(|movie| movie.mode == MovieMode::Playing)
        })
    }

    pub(in crate::desktop) fn handle_console_panel(&mut self, actions: Vec<ConsoleAction>) {
        for action in actions {
            if let ConsoleAction::Set {
                path,
                control,
                value,
            } = action
            {
                self.set_control(path, control, value);
            }
        }
    }
}

/// Run a menu command on the panel.
pub(in crate::desktop) fn console_command(panel: &mut ConsolePanel, command: &ShellCommand) {
    match command {
        ShellCommand::ToggleConsolePanel if panel.is_open() => panel.close(),
        ShellCommand::ToggleConsolePanel => panel.open(false),
        ShellCommand::OpenConsolePanelForPad => panel.open(true),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::controls::DeviceInput;

    use super::*;

    #[test]
    fn the_start_buttons_are_named_until_a_controller_plays() {
        let on = |actions| {
            Some(DeviceInput {
                actions,
                ..DeviceInput::default()
            })
        };
        let mut hint = StartHint::default();
        let mut pass = |game, console, hand| {
            let mut ports = PortStatus {
                console: on(console),
                ..PortStatus::default()
            };
            ports.levels[1] = on(hand);
            hint.observe(GameId(game), 0b110, &ports);
            hint.played
        };
        assert!(!pass(1, 0, 1), "a controller starts nothing");
        assert!(!pass(1, 1, 0), "another button of the case");
        assert!(!pass(1, 0, 1));
        assert!(!pass(1, 2, 0), "it may ask for another one");
        assert!(!pass(1, 0, 0));
        assert!(pass(1, 0, 1));
        assert!(pass(1, 0, 0), "it stays away");
        assert!(!pass(2, 0, 0), "another game asks again");
    }
}
