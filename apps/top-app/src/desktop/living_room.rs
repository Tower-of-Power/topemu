// SPDX-License-Identifier: MPL-2.0
//! The living room in the desktop host (UX-D2, ADR-0024 §2).
//!
//! The same desktop, library, commands and services, drawn by
//! `top_ui::living_room` instead of the desktop shell while no game is in
//! front.
//!
//! Entry and exit (UX-D5, ADR-0024 §10):
//!
//! 1. Entry: View → Living room and the command palette
//!    (`ShellCommand::EnterLivingRoom`), Guide held for one second in the
//!    desktop library (`PadAction::QuickMenuHold`), the `--living-room`
//!    flag and the "Start in living room" setting ([`starts_in_living_room`]).
//! 2. Exit: the Home menu's Switch to desktop (`ShellCommand::SwitchToDesktop`)
//!    and Quit TopEmu (`ShellCommand::Quit`), and a game page's Controllers,
//!    which needs the desktop's Controls page.
//! 3. Entering remembers whether the window was fullscreen and goes
//!    fullscreen; leaving restores what it remembered ([`TvWindow`]). The
//!    host applies the change on its next pass with the window.
//! 4. Switching keeps the selection both ways (the desktop list's game is
//!    focused on Home; the living room's game is selected in the list) and
//!    never starts, stops or pauses the running session.
//! 5. The living room's navigation cues play only with "Navigation sounds"
//!    on (`nav_sounds`).
//!
//! A game started from the living room plays full screen through
//! `Shell::show_living_room_game` (UX-D3, `layout.rs`): the session flow
//! of UX-A4 is the same, and its quick menu is the living room's. Back home
//! leaves the game paused behind Home; Guide or the game page's Resume
//! brings it back. The quick menu's hooks change the running game's
//! controllers and shader preset at once, never restarting it.
//!
//! Host duties: the pad folder browser's file system ([`FsFolders`], never
//! the operating system's picker), the hooks a `ShellCommand` cannot carry,
//! and turning a launch-failure dialog into a recovery screen. The media
//! choice hooks have no host prompt behind them yet; the disc and board
//! prompts stay on the desktop.
use std::path::{Path, PathBuf};

use top_platform_sdl::Window;
use top_runtime::{config::Config, input};
use top_ui::{
    PadAction, UiEvent, UiFrame, UiInput,
    layout_scale::SafeArea,
    living_room::{
        FirstRunStep, FolderEntry, FolderPurpose, FolderSource, LivingRoomHook, LivingRoomModel,
        LivingRoomOutput, Presentation, Recovery,
    },
    settings::{ApplySetting, SettingsChange},
    shell::{ShellCommand, ShellOutput},
};

use super::{CartridgeChoice, Desktop, visual};
use crate::shading;

/// Whether the desktop starts in the living room: the `--living-room`
/// flag or the "Start in living room" setting.
pub(super) fn starts_in_living_room(flag: bool, config: &Config) -> bool {
    flag || config.start_in_living_room
}

/// The window's fullscreen state across the living room (ADR-0024 §10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TvWindow {
    /// Whether the window was fullscreen on the last pass.
    fullscreen: bool,
    /// The desktop's fullscreen state when the living room was entered.
    pre_living_room_fullscreen: Option<bool>,
    /// The state the next pass with the window brings it to.
    request: Option<bool>,
}

impl TvWindow {
    /// Records the window's fullscreen state on this pass.
    pub(super) fn seen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    /// The living room comes in front: remember the desktop's state, once,
    /// and ask for fullscreen.
    pub(super) fn enter(&mut self) {
        if self.pre_living_room_fullscreen.is_none() {
            self.pre_living_room_fullscreen = Some(self.fullscreen);
        }
        self.request = Some(true);
    }

    /// The desktop comes back: ask for the state remembered on entry.
    pub(super) fn leave(&mut self) {
        if let Some(fullscreen) = self.pre_living_room_fullscreen.take() {
            self.request = Some(fullscreen);
        }
    }

    /// Whether the window, `fullscreen` now, must toggle to reach the
    /// requested state. Takes the request.
    pub(super) fn take_toggle(&mut self, fullscreen: bool) -> bool {
        self.request
            .take()
            .is_some_and(|wanted| wanted != fullscreen)
    }
}

/// The file system as the pad folder browser sees it.
pub(super) struct FsFolders {
    places: Vec<PathBuf>,
}

impl FsFolders {
    /// The home folder, the library's folders and the usual mount points.
    pub(super) fn new(config: &Config) -> Self {
        let mut places: Vec<PathBuf> = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .into_iter()
            .collect();
        places.extend(config.content_paths.iter().cloned());
        if cfg!(windows) {
            places.extend(
                (b'C'..=b'Z').map(|drive| PathBuf::from(format!("{}:\\", char::from(drive)))),
            );
        } else {
            places.extend(["/", "/media", "/mnt", "/run/media", "/Volumes"].map(PathBuf::from));
        }
        let mut seen = std::collections::HashSet::new();
        places.retain(|place| seen.insert(place.clone()));
        Self { places }
    }
}

impl FolderSource for FsFolders {
    fn roots(&self) -> Vec<FolderEntry> {
        self.places
            .iter()
            .filter(|place| place.is_dir())
            .map(|place| FolderEntry {
                name: place.display().to_string(),
                path: place.clone(),
                folder: true,
            })
            .collect()
    }

    fn list(&self, dir: &Path) -> Vec<FolderEntry> {
        let Ok(read) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut entries: Vec<FolderEntry> = read
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    return None;
                }
                let path = entry.path();
                Some(FolderEntry {
                    folder: path.is_dir(),
                    name,
                    path,
                })
            })
            .collect();
        entries.sort_by_cached_key(|entry| (!entry.folder, entry.name.to_lowercase()));
        entries
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Whether the living room draws this pass. Holding Guide in the
    /// desktop library enters it.
    pub(super) fn living_room_front(&mut self, events: &[UiEvent]) -> bool {
        let library_in_front = self.game.is_none() || self.session.in_library();
        let hold = events.iter().any(|event| {
            matches!(event, UiEvent::PadAction(action)
                if action.pressed && action.action == PadAction::QuickMenuHold)
        });
        if hold && library_in_front && self.presentation == Presentation::Desktop {
            self.enter_living_room();
        }
        self.presentation == Presentation::LivingRoom && library_in_front
    }

    /// Switches to the living room's Home, on the desktop's selected game;
    /// offers the first-run screens when the library has no folder yet.
    /// Remembers the window's fullscreen state and asks for fullscreen.
    pub(super) fn enter_living_room(&mut self) {
        if self.presentation == Presentation::LivingRoom {
            return;
        }
        let selected = self.shell.library.selection();
        self.presentation = Presentation::LivingRoom;
        self.tv_window.enter();
        let living_room = &mut self.shell.living_room;
        living_room.go_home();
        if let Some(game) = selected {
            living_room.focus_game(game);
        }
        living_room.set_folder_source(Box::new(FsFolders::new(&self.config.settings)));
        if self.config.settings.content_paths.is_empty() {
            living_room.open_recovery(Recovery::FirstRun(FirstRunStep::Language));
        }
    }

    /// Switches back to the desktop with the living room's game selected
    /// in the list, and asks for the window state remembered on entry.
    /// The running session, if any, is left as it is.
    pub(super) fn leave_living_room(&mut self) {
        if self.presentation != Presentation::LivingRoom {
            return;
        }
        if let Some(game) = self.shell.living_room.selected_game() {
            self.shell.library.select(game);
        }
        self.presentation = Presentation::Desktop;
        self.tv_window.leave();
    }

    /// Brings the window to the fullscreen state the living room asked
    /// for, if it is not there yet.
    pub(super) fn apply_window_request(&mut self, window: &Window) {
        if self
            .tv_window
            .take_toggle(top_platform_sdl::is_fullscreen(window))
            && let Err(error) = top_platform_sdl::toggle_fullscreen(window)
        {
            self.report(error);
        }
    }

    /// What every living-room pass is told: motion, scale, the safe area
    /// (the television's when none is set), the game starting and the
    /// game running.
    pub(super) fn living_room_model(&self) -> LivingRoomModel<'static> {
        let safe = visual::safe_area(&self.config.settings);
        LivingRoomModel {
            motion: self.motion,
            scale: visual::ui_scale(&self.config.settings),
            safe: if safe.fraction() > 0. {
                safe
            } else {
                SafeArea::TELEVISION
            },
            launching: self.launch_pending().and_then(|pending| pending.game),
            running: self.game.as_ref().map(|game| game.id),
            ..LivingRoomModel::default()
        }
    }

    /// Whether a game started in the living room is in front: it plays
    /// through `Shell::show_living_room_game` with the living room's quick
    /// menu (UX-D3).
    pub(super) fn living_room_game(&self) -> bool {
        self.presentation == Presentation::LivingRoom
            && self.game.is_some()
            && !self.session.in_library()
    }

    /// One living-room pass.
    pub(super) fn layout_living_room(
        &mut self,
        input: UiInput,
        events: Vec<UiEvent>,
    ) -> (UiFrame, ShellOutput) {
        self.sync_cheats();
        self.dialog_to_recovery();
        let cheats = self.cheats.index_enabled().to_vec();
        let model = LivingRoomModel {
            cheats: &cheats,
            ..self.living_room_model()
        };
        let mut result = LivingRoomOutput::default();
        let shell = &mut self.shell;
        let frame = self.bridge.run(input, events, |ui| {
            result = shell.show_living_room(ui, &model);
        });
        self.play_nav_sounds(&result.sounds);
        let mut commands = result.commands;
        for command in &commands {
            if let ShellCommand::Launch(game) | ShellCommand::ResumeFromState { game, .. } = command
            {
                self.living_room_launch = Some(*game);
            }
        }
        for hook in result.hooks {
            commands.extend(self.living_room_hook(hook));
        }
        let output = ShellOutput {
            commands,
            ..ShellOutput::default()
        };
        (frame, output)
    }

    /// Acts on a hook. Returns commands for the usual command path.
    pub(super) fn living_room_hook(&mut self, hook: LivingRoomHook) -> Option<ShellCommand> {
        match hook {
            // The living room draws its own Home menu (UX-D5); its search
            // comes with UX-D3.
            LivingRoomHook::Search | LivingRoomHook::FirstRunDone | LivingRoomHook::Menu => None,
            LivingRoomHook::ControllerSetup(_) => {
                self.leave_living_room();
                Some(ShellCommand::OpenControls)
            }
            LivingRoomHook::ToggleCheat {
                game,
                index,
                enabled,
            } => {
                if self.game.as_ref().is_some_and(|running| running.id == game) {
                    self.cheat_actions(vec![top_ui::shell::cheats::Action::Toggle(index, enabled)]);
                }
                None
            }
            LivingRoomHook::UseFolder { purpose, path } => match purpose {
                FolderPurpose::LibraryFolder => {
                    self.add_folders(vec![path]);
                    None
                }
                FolderPurpose::BiosFolder => {
                    crate::bios::set_path(
                        &mut self.config.settings,
                        crate::bios::FOLDER,
                        path.to_str(),
                    );
                    self.save_config();
                    self.dialog = None;
                    self.living_room_launch.map(ShellCommand::Launch)
                }
                FolderPurpose::GameFile => None,
            },
            LivingRoomHook::OpenFile(path) => {
                self.dialog = None;
                self.request_open(&path);
                None
            }
            LivingRoomHook::RecoveryClosed
            | LivingRoomHook::MediaChosen(_)
            | LivingRoomHook::MediaCancelled => {
                self.dialog = None;
                None
            }
            LivingRoomHook::AssignPad { port, device } => {
                self.living_room_assign(port, device);
                None
            }
            LivingRoomHook::SwapPlayers(a, b) => {
                self.living_room_swap(a, b);
                None
            }
            LivingRoomHook::CycleShader { forward } => {
                self.cycle_shader(forward);
                None
            }
        }
    }

    /// The quick menu's Display panel: step the running game's shader
    /// preset in the layer that decides it now, the game's own or its
    /// system's, and save. The picture changes at once (`refresh_shader`).
    fn cycle_shader(&mut self, forward: bool) {
        let Some(game) = &self.game else {
            return;
        };
        let key = game.key.clone();
        let system = super::settings_ui::running_system(game);
        let setting =
            shading::resolve_shader(&self.config.settings, Some(key.as_str()), Some(system));
        let next = shading::step_preset(setting.preset(), forward);
        let change = SettingsChange {
            game: (setting.layer == shading::ShaderLayer::Game).then_some(key),
            key: if setting.layer == shading::ShaderLayer::Game {
                shading::SHADER_KEY.to_owned()
            } else {
                shading::shader_key(system).to_owned()
            },
            value: Some(next.to_owned()),
            apply: ApplySetting::Stored,
        };
        if let Err(error) = self.apply(change) {
            self.report(error);
        }
        self.save_config();
    }

    /// What the living room's quick menu shows of the running game's
    /// display: integer scaling and the shader preset in effect, by name.
    pub(super) fn living_room_display(&self) -> (bool, String) {
        let preset = self.game.as_ref().and_then(|game| {
            let system = super::settings_ui::running_system(game);
            shading::chosen(&self.config.settings, Some(game.key.as_str()), Some(system))
        });
        let shader = shading::preset_label(preset).map_or_else(
            || top_i18n::t!("living-room-quick-value-off"),
            str::to_owned,
        );
        (self.integer_scaling, shader)
    }

    /// Shows a launch-failure dialog as a recovery screen, worded in the
    /// interface language of this pass (`Dialog::text`). Other dialogs are
    /// not launch failures and stay for the desktop.
    fn dialog_to_recovery(&mut self) {
        let Some(dialog) = &self.dialog else {
            return;
        };
        if self.shell.living_room.recovery().is_some()
            || (dialog.failure.is_none() && dialog.missing_file.is_none())
        {
            return;
        }
        let (_, lines) = dialog.text();
        let message = lines.join(" ");
        let firmware = dialog
            .failure
            .as_ref()
            .filter(|failure| failure.problem.firmware)
            .map(|failure| failure.problem.firmware_system)
            .or(match &dialog.cartridge_action {
                Some((_, _, CartridgeChoice::Bios(system))) => Some(Some(*system)),
                _ => None,
            });
        let recovery = match firmware {
            Some(system) => Recovery::MissingBios {
                system: system
                    .unwrap_or(top_ui::game_list::System::MegaDrive)
                    .info()
                    .label
                    .to_owned(),
                detail: message,
            },
            None => Recovery::LaunchError {
                game: self.living_room_launch,
                message,
            },
        };
        self.shell.living_room.open_recovery(recovery);
    }
}
