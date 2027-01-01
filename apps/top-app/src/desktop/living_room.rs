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
//!    and Quit `TopEmu` (`ShellCommand::Quit`). A game page's Controllers
//!    and the Home menu's Settings stay in the living room (UX-D4).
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
//!
//! Settings and Controllers (UX-D4): while either is in front the host
//! fills [`TvSettings`] with the settings window's own model for the
//! global layer and the Player audience, resolved for the console the
//! living room asks about. Their edits and changes take the settings
//! window's path, applied live; captures, test presses and their notes go
//! to the living room instead of the window (`controls`).
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use top_platform_sdl::Window;
use top_runtime::{config::Config, input};
use top_ui::{
    PadAction, UiEvent, UiFrame, UiInput,
    game_list::System,
    layout_scale::{SafeArea, UiScale},
    living_room::{
        FirstRunStep, FolderEntry, FolderPurpose, FolderSource, LivingRoomHook, LivingRoomModel,
        LivingRoomOutput, Presentation, Recovery, TvSettings,
    },
    settings::{ApplySetting, MasterVolumePage, SettingsChange, SettingsModel},
    shell::{Audience, ShellCommand, ShellOutput},
};

use super::{CartridgeChoice, Desktop, visual};
use crate::shading;

/// How often the progress of a disc search is drawn.
const SEARCH_REPAINT: Duration = Duration::from_millis(200);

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
        self.settings_window.close();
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

    /// Whether the living room's Controllers screen is in front: captures,
    /// test presses and their notes go to it instead of the settings
    /// window.
    pub(super) fn living_room_controls(&self) -> bool {
        self.presentation == Presentation::LivingRoom
            && (self.game.is_none() || self.session.in_library())
            && self.shell.living_room.controllers_open()
    }

    /// The console the living room's Settings or Controllers screen shows,
    /// while it is in front.
    pub(super) fn living_room_settings_system(&self) -> Option<System> {
        (self.presentation == Presentation::LivingRoom
            && (self.game.is_none() || self.session.in_library()))
        .then(|| self.shell.living_room.settings_system())
        .flatten()
    }

    /// One living-room pass. Returns the settings changes of its Settings
    /// screen, applied as the settings window's are.
    #[allow(clippy::too_many_lines)] // One pass: the model, the draw, then its requests.
    pub(super) fn layout_living_room(
        &mut self,
        input: UiInput,
        events: Vec<UiEvent>,
    ) -> (UiFrame, ShellOutput, Vec<SettingsChange>) {
        self.sync_cheats();
        self.disc_search_to_recovery();
        self.dialog_to_recovery();
        let cheats = self.cheats.index_enabled().to_vec();
        // Settings and Controllers: the settings window's model for the
        // global layer, resolved for the console shown.
        let shown = self.shell.living_room.settings_shown();
        let settings_system = self.shell.living_room.settings_system();
        let system = settings_system.unwrap_or(System::MegaDrive);
        let controls = shown.then(|| self.controls_page());
        let folders = shown.then(|| self.library_folders_page());
        let video_page = shown.then(|| self.video_page());
        let audio_output_page = shown.then(|| self.audio_output_page());
        let config = &self.config.settings;
        let global = shown.then(|| crate::shading::settings_global_view(&config.options, system));
        let (options, meta) = self.options.resolve(system);
        let shader_key = meta.shader_key;
        let tv_settings = match (&controls, &folders, &video_page, &global) {
            (Some(controls), Some(folders), Some(video_page), Some(global)) => Some(TvSettings {
                model: SettingsModel {
                    options,
                    running_options: None,
                    systems: System::CATALOG,
                    game_system: None,
                    video: Some(video_page),
                    guest_diagnostics: Some(self.options.guest_diagnostics()),
                    show_enhanced_psg: false,
                    shared_console_note: meta.shared_console,
                    shared_controls_note: meta.shared_controls,
                    system_note: None,
                    global,
                    per_game: &config.game_options,
                    running_game: None,
                    integrity_mode: false,
                    folders: None,
                    library: Some(folders),
                    bios: None,
                    controls: Some(controls),
                    hotkeys: None,
                    cartridge: None,
                    playback: None,
                    solar_light: None,
                    master_volume: Some(MasterVolumePage {
                        percent: config.master_volume.percent(),
                        muted: config.master_volume.muted,
                        readout: config.master_volume.readout(),
                    }),
                    audio_output: audio_output_page.as_ref(),
                    audio_latency: None,
                    save_diagnostic_logs: None,
                    console_window: None,
                    enhanced_psg_running: None,
                    ngcd_card_prep: None,
                    achievements: None,
                    libretro: None,
                    audience: Audience::Player,
                },
                system: settings_system,
                motion: visual::motion_preference(config),
                scale: visual::ui_scale(config),
                safe: visual::safe_area(config),
            }),
            _ => None,
        };
        let cloud_file = self.cloud_file();
        let model = LivingRoomModel {
            cloud_file: cloud_file.as_deref(),
            cheats: &cheats,
            settings: tv_settings.as_ref(),
            ..self.living_room_model()
        };
        let mut result = LivingRoomOutput::default();
        let searching = self.disc_search.is_some();
        let shell = &mut self.shell;
        let frame = self.bridge.run(input, events, |ui| {
            result = shell.show_living_room(ui, &model);
            if searching {
                // The search advances without input.
                ui.ctx().request_repaint_after(SEARCH_REPAINT);
            }
        });
        let mut changes = result.changes;
        crate::shading::scope_shader_changes(&mut changes, shader_key);
        if !result.edits.is_empty() {
            // The living room never asks for the system folder picker.
            self.settings_edits(result.edits);
        }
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
        (frame, output, changes)
    }

    /// Acts on a hook. Returns commands for the usual command path.
    pub(super) fn living_room_hook(&mut self, hook: LivingRoomHook) -> Option<ShellCommand> {
        match hook {
            // The living room draws its own Home menu (UX-D5).
            LivingRoomHook::FirstRunDone | LivingRoomHook::Menu => None,
            LivingRoomHook::SetUiScale(percent) => {
                let scale = UiScale::new(f32::from(percent) / 100.);
                visual::store_ui_scale(&mut self.config.settings, scale);
                self.save_config();
                None
            }
            LivingRoomHook::SetSafeArea(percent) => {
                let safe = SafeArea::new(f32::from(percent) / 100.);
                visual::store_safe_area(&mut self.config.settings, safe);
                self.save_config();
                None
            }
            LivingRoomHook::SetMotion(preference) => {
                visual::store_motion_preference(&mut self.config.settings, preference);
                self.motion = visual::resolve_motion(&self.config.settings);
                self.save_config();
                None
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
            LivingRoomHook::FindDisc => {
                if let Some(source) = self.dialog.take().and_then(|dialog| dialog.find_disc) {
                    self.find_moved_disc(source);
                }
                None
            }
            LivingRoomHook::StartWithout => {
                if let Some(dialog) = self.dialog.take() {
                    if let Some(start) = dialog.without_save {
                        self.start_without_save(start);
                    } else if let Some(action) = dialog.attached {
                        self.start_without_attached(&action);
                    }
                }
                None
            }
            LivingRoomHook::RecoveryClosed
            | LivingRoomHook::MediaChosen(_)
            | LivingRoomHook::MediaCancelled => {
                self.dialog = None;
                // Leaving the progress screen cancels the search.
                self.disc_search = None;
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
        let next = shading::step_preset(
            setting.preset(),
            forward,
            self.config.settings.shader_file.is_some(),
        );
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
        let shader = if preset == Some(shading::CUSTOM) {
            top_i18n::t!("option-shader-custom")
        } else {
            shading::preset_label(preset)
                .unwrap_or_else(|| top_i18n::t!("living-room-quick-value-off"))
        };
        (self.integer_scaling, shader)
    }

    /// Shows a running search for a moved disc as a progress screen, and
    /// closes that screen when the search ends.
    fn disc_search_to_recovery(&mut self) {
        if let Some(search) = &self.disc_search {
            self.shell
                .living_room
                .set_working(top_i18n::t!("md-find-disc-title"), search.label());
        } else if matches!(
            self.shell.living_room.recovery(),
            Some(Recovery::Working { .. })
        ) {
            self.shell.living_room.close_recovery();
        }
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
                find_disc: dialog.find_disc.is_some(),
                start_without: dialog.attached.is_some() || dialog.without_save.is_some(),
            },
        };
        self.shell.living_room.open_recovery(recovery);
    }
}
