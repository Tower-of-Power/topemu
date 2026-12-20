// SPDX-License-Identifier: MPL-2.0
//! The living room in the desktop host (UX-D2, ADR-0024 §2).
//!
//! The same desktop, library, commands and services, drawn by
//! `top_ui::living_room` instead of the desktop shell while no game is in
//! front. Holding Guide in the desktop library enters it
//! (`PadAction::QuickMenuHold`); its Start menu returns to the desktop
//! until the living room's own Home menu exists.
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
use std::path::{Path, PathBuf};

use top_runtime::{config::Config, input};
use top_ui::{
    PadAction, UiEvent, UiFrame, UiInput,
    game_list::System,
    layout_scale::{SafeArea, UiScale},
    living_room::{
        FirstRunStep, FolderEntry, FolderPurpose, FolderSource, LivingRoomHook, LivingRoomModel,
        LivingRoomOutput, Presentation, Recovery, TvSettings,
    },
    settings::{MasterVolumePage, SettingsChange, SettingsModel},
    shell::{Audience, ShellCommand, ShellOutput},
};

use super::{CartridgeChoice, Desktop, visual};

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

    /// Switches to the living room's Home; offers the first-run screens
    /// when the library has no folder yet.
    pub(super) fn enter_living_room(&mut self) {
        self.presentation = Presentation::LivingRoom;
        let living_room = &mut self.shell.living_room;
        living_room.go_home();
        living_room.set_folder_source(Box::new(FsFolders::new(&self.config.settings)));
        if self.config.settings.content_paths.is_empty() {
            living_room.open_recovery(Recovery::FirstRun(FirstRunStep::Language));
        }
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
        self.dialog_to_recovery();
        let safe = visual::safe_area(&self.config.settings);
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
                    systems: &System::CATALOG,
                    game_system: None,
                    video: Some(video_page),
                    guest_diagnostics: Some(self.options.guest_diagnostics()),
                    show_enhanced_psg: false,
                    shared_console_note: meta.shared_console,
                    shared_controls_note: meta.shared_controls,
                    system_note: None,
                    global: &**global,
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
                    master_volume: Some(MasterVolumePage {
                        percent: config.master_volume.percent(),
                        muted: config.master_volume.muted,
                        readout: config.master_volume.readout(),
                    }),
                    audio_output: audio_output_page.as_ref(),
                    save_diagnostic_logs: None,
                    enhanced_psg_running: None,
                    achievements: None,
                    audience: Audience::Player,
                },
                system: settings_system,
                motion: visual::motion_preference(config),
                scale: visual::ui_scale(config),
                safe,
            }),
            _ => None,
        };
        let model = LivingRoomModel {
            motion: self.motion,
            scale: visual::ui_scale(&self.config.settings),
            safe: if safe.fraction() > 0. {
                safe
            } else {
                SafeArea::TELEVISION
            },
            launching: self.launch_pending().and_then(|pending| pending.game),
            running: self.game.as_ref().map(|game| game.id),
            cheats: &cheats,
            settings: tv_settings.as_ref(),
        };
        let mut result = LivingRoomOutput::default();
        let shell = &mut self.shell;
        let frame = self.bridge.run(input, events, |ui| {
            result = shell.show_living_room(ui, &model);
        });
        let mut changes = result.changes;
        crate::shading::scope_shader_changes(&mut changes, shader_key);
        if !result.edits.is_empty() {
            // The living room never asks for the system folder picker.
            self.settings_edits(result.edits);
        }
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
    fn living_room_hook(&mut self, hook: LivingRoomHook) -> Option<ShellCommand> {
        match hook {
            LivingRoomHook::FirstRunDone => None,
            // The living room's Home menu comes with UX-D3; until then
            // Start returns to the desktop, which has one.
            LivingRoomHook::Menu => {
                self.presentation = Presentation::Desktop;
                None
            }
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
            LivingRoomHook::RecoveryClosed
            | LivingRoomHook::MediaChosen(_)
            | LivingRoomHook::MediaCancelled => {
                self.dialog = None;
                None
            }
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
            },
        };
        self.shell.living_room.open_recovery(recovery);
    }
}
