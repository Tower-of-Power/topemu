// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;
use top_platform_sdl::key_label;
use top_runtime::{AudioConfig, AudioTargetFallback, Clock as _, input};
use top_ui::{
    game_list::System,
    living_room::{DisplayModel, LivingRoomModel, LivingRoomOutput},
    notice::{self, Answer, Message},
    settings::{
        AudioBufferFallback, AudioLatencyPage, ControlsPage, DataFolder, HotkeyRow,
        NgcdCardPrepPage, SettingsChange, SettingsModel, SettingsWindow,
    },
    shell::{
        Audience, AudioBand, BoardReading, ConsoleReading, Notice, RunningGame, SLOT_COUNT, Screen,
        ShellCommand, ShellModel, ShellStatus, SideStatus,
    },
};

use super::{
    CartridgeChoice, Desktop, Dialog, DialogOutcome, Running, playback,
    settings_ui::{open_settings, running_system},
    slots,
};
use crate::{
    library,
    presenter::{shell_audio, shell_status},
};

/// The pages of the settings sidebar that take work to build. The rest of its
/// model borrows the desktop's state.
pub(super) struct SettingsPages {
    controls: ControlsPage,
    hotkeys: Vec<HotkeyRow>,
    locations: [(DataFolder, std::path::PathBuf); DataFolder::ALL.len()],
    library: top_ui::settings::LibraryFolders,
    rewind_controller: Option<String>,
    libretro: top_ui::settings::LibretroSettingsPage,
    /// The global Video and Audio pages (UX-A9).
    pub(super) video: top_ui::settings::VideoPage,
    audio_output: top_ui::settings::AudioOutputPage,
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// The Library page of the settings: the folders, the online database
    /// and the pictures cache. The living room's Settings shows it too.
    pub(super) fn library_folders_page(&self) -> top_ui::settings::LibraryFolders {
        let mut folders = library::folders_page(
            &self.config.settings.content_paths,
            &self.library.folders,
            self.library.scanning(),
            self.folder_note.clone(),
        );
        folders.offline = !self
            .database_online
            .load(std::sync::atomic::Ordering::Acquire);
        folders.own_titles = !super::names::enabled(&self.config.settings);
        folders.pictures = top_ui::settings::LibraryPictures {
            download: super::library_media::download_enabled(&self.config.settings),
            limit: super::library_media::budget(&self.config.settings),
            bytes: self.library_data.media.bytes,
            full: self.library_data.media.full,
        };
        folders
    }

    /// The settings sidebar's pages, from the state as it is now. Nothing is
    /// kept between passes, so an open sidebar never shows an old row.
    pub(super) fn settings_pages(&self) -> SettingsPages {
        #[cfg(test)]
        self.settings_page_builds
            .set(self.settings_page_builds.get() + 1);
        SettingsPages {
            controls: self.controls_page(),
            hotkeys: self.hotkey_rows(),
            locations: DataFolder::ALL
                .map(|which| (which, self.folders.path(which, &self.config.settings))),
            library: self.library_folders_page(),
            rewind_controller: self
                .rewind_controller
                .map(|control| library::control_label(control, &key_label)),
            libretro: self.libretro_settings_page(),
            video: self.video_page(),
            audio_output: self.audio_output_page(),
        }
    }

    #[allow(clippy::too_many_lines)] // Assemble panels, viewers and game input in one UI pass.
    pub(super) fn layout(
        &mut self,
        input: top_ui::UiInput,
        fullscreen: bool,
        events: Vec<top_ui::UiEvent>,
    ) -> (
        top_ui::UiFrame,
        top_ui::shell::ShellOutput,
        Vec<SettingsChange>,
    ) {
        self.tv_window.seen(fullscreen);
        if self.gb_pair.open {
            return (
                self.layout_gb_pair(input, events),
                top_ui::shell::ShellOutput::default(),
                Vec::new(),
            );
        }
        if self.lynx_link.open {
            return (
                self.layout_lynx_link(input, events),
                top_ui::shell::ShellOutput::default(),
                Vec::new(),
            );
        }
        if self.gba_link.open {
            return (
                self.layout_gba_link(input, events),
                top_ui::shell::ShellOutput::default(),
                Vec::new(),
            );
        }
        self.nav_sounds.tick(&self.audio);
        if self.living_room_front(&events) {
            return self.layout_living_room(input, events);
        }
        let living_game = self.living_room_game();
        if !living_game {
            self.settings_window
                .follow_game(self.game.as_ref().map(|game| {
                    (
                        game.key.as_str(),
                        (!game.no_disc).then_some(game.title.as_str()),
                        game.hosted.is_none().then(|| running_system(game)),
                    )
                }));
        }
        self.settings_window
            .set_preload_game_in_ram(self.config.settings.preload_game_in_ram);
        self.settings_window
            .set_living_room(Some(top_ui::settings::LivingRoomSettings {
                start: self.config.settings.start_in_living_room,
                sounds: self.config.settings.living_room_sounds,
            }));
        let (mut output, mut changes) = Default::default();
        self.shell.set_typing(self.typing_state());
        self.refresh_cartridge_page();
        let game_system = self
            .settings_window
            .target()
            .and_then(|key| self.game_system(key));
        let active_system = self
            .settings_window
            .selected_system()
            .or_else(|| self.settings_window.game().and(game_system))
            .unwrap_or(System::MegaDrive);
        let ngcd_universe_cdz_blank_card =
            if self.settings_window.is_open() && active_system == System::NeoGeoCd {
                let save_dir = self.folders.path(DataFolder::Saves, &self.config.settings);
                let status = self.bios.ngcd_status(
                    &self.config.settings,
                    self.settings_window.game().unwrap_or_default(),
                    &save_dir,
                );
                status.is_some_and(|status| {
                    self.options.set_ngcd_status(status);
                    status.universe_cdz_blank_card
                })
            } else {
                false
            };
        self.options
            .set_automatic_region(self.shown_console().and_then(|console| console.region));
        if self.settings_window.is_open() {
            let page = self.profile_page(active_system, self.settings_window.game());
            self.settings_window.set_execution(page);
        }
        let cd_bios = self.shown_console().and_then(|console| {
            crate::bios::cd_option(
                &self.config.settings,
                &self.bios.page,
                console,
                self.options.region_option(),
            )
        });
        self.options.set_cd_bios(cd_bios);
        let status = self.game.as_mut().map(read_status);
        let status_two = (self.compare.as_mut()).map(|compare| read_status(compare.running_mut()));
        if let Some(status) = status {
            self.vdp_viewers.set_status(
                status.debug_modified,
                status.paused,
                status.slot_ready || status.cut.edge == 0,
            );
        }
        self.sync_cheats();
        let mut cheat_actions = Vec::new();
        let record_toggle = std::rc::Rc::new(std::cell::Cell::new(false));
        let mut panel = self.performance_panel(fullscreen, status.as_ref(), record_toggle.clone());
        // With screen 2 active, the playback hotkeys, menus, main toolbar
        // and slot picker act on it, so they read its state (issue #291).
        let jag_in_use = self.jag_saves_in_use();
        let start_buttons = self.start_buttons();
        let two = super::compare::Compare::active_two(self.compare.as_ref());
        let screen_two = two.and(status_two);
        // Screen 2 is drawn and aimed at whichever screen is active.
        self.presenter.compare_rotation =
            status_two.map_or(top_gfx::Rotation::R0, |s| s.video_rotation);
        // With time locked, a slot holds both games.
        let slots = self
            .compare
            .as_ref()
            .and_then(|compare| compare.bench.as_deref())
            .map(super::locked::Bench::slots)
            .or_else(|| two.or(self.game.as_ref()).map(|game| &game.slots))
            .map_or([None; SLOT_COUNT], |slots| {
                std::array::from_fn(|index| slots[index].as_ref().map(slots::Slot::view))
            });
        let hacks: Vec<_> =
            top_session::fired_video_hack_titles(status.map_or(0, |s| s.fired_video_hacks))
                .collect();
        let now = self.clock.now().as_secs_f64();
        let covered =
            (self.notice.as_ref()).is_some_and(|(_, until)| until.is_finite() && *until > now);
        let saves_detached = !self.active_kept_apart().1.is_empty();
        let running = self.running_ids();
        self.detached_saves.update(now, covered, running);
        let notice = if let Some((message, until)) = self.detached_saves.shown() {
            Some(Notice {
                reveal_screenshot: false,
                copy_path: None,
                message,
                until,
            })
        } else {
            self.notice.as_ref().map(|(message, until)| Notice {
                reveal_screenshot: self.screenshot_file.is_some(),
                copy_path: self.copy_path.as_deref(),
                message,
                until: *until,
            })
        };
        let backend = if self.gl_active() {
            "OpenGL"
        } else {
            self.presenter.backend.renderer_name().unwrap_or("SDL")
        };
        let shader_off = (self.shader_off.as_ref())
            .filter(|(preset, _)| self.shader == Some(*preset))
            .map(|(_, reason)| reason.as_str());
        let board = (self.game.as_ref()).and_then(|game| board_reading(game, status.as_ref()));
        let mut status_model = status_bar(
            self.game.as_ref(),
            status.as_ref(),
            (backend, shader_off),
            self.audio_config,
            &hacks,
            board.as_ref(),
        );
        status_model.saves_detached = saves_detached;
        // The bench has the machines; its movies are edited in the input roll.
        if self.bench().is_some() {
            status_model.record_movie = None;
            status_model.record_movie_start = None;
            status_model.can_play_movie = false;
        }
        status_model.clock = self.game.is_some() && self.clocks.any();
        self.presenter.neogeo_crop_304 = self.neogeo_crop_304();
        status_model.mars_view = self
            .game
            .as_ref()
            .filter(|g| g.hosted.is_none() && g.has_mars_video())
            .map(|_| self.presenter.mars_view);
        status_model.events_open = self.events.open;
        status_model.keypad = self
            .game
            .as_ref()
            .and_then(super::Running::keypad)
            .is_some_and(|(_, ports, _)| !ports.is_empty());
        let console_rows = self.console_rows();
        status_model.console_panel = !console_rows.is_empty();
        status_model.start_buttons = start_buttons.as_deref();
        let start_keys = status
            .as_ref()
            .filter(|status| status_model.keypad && !status.played_after_start_key)
            .and_then(|status| self.start_keys(&status.ports));
        status_model.start_keys = start_keys.as_ref();
        status_model.stick_calibration =
            self.game.as_ref().is_some_and(|game| game.a5200.is_some());
        self.shell.set_memory_windows(
            self.game
                .as_ref()
                .filter(|game| game.supports_memory_windows())
                .map(|_| self.debugger.memory_windows_open()),
        );
        status_model.can_link_gg = self.game.as_ref().is_some_and(|game| {
            game.hosted.is_none() && game.family == top_content::Family::GameGear && !game.linked
        });
        status_model.linked_gg =
            self.game
                .as_ref()
                .filter(|game| game.linked)
                .map(|_| top_ui::shell::GgPresentation {
                    view: self.presenter.gg_view,
                    audio_b: status.and_then(|status| status.gg_audio_focus)
                        == Some(top_session::GgSeat::B),
                });
        let ra_pill_data = self
            .achievements
            .status_pill(&self.config.settings.retroachievements);
        let ra_pill =
            super::achievements::DesktopAchievements::as_status_pill(ra_pill_data.as_ref());
        status_model.achievements = ra_pill.as_ref();
        // Each of two machines has a status bar of its own, built the same way.
        let running_two = self.compare.as_ref().map(super::compare::Compare::running);
        let hacks_two: Vec<_> =
            top_session::fired_video_hack_titles(status_two.map_or(0, |s| s.fired_video_hacks))
                .collect();
        let board_two = running_two.and_then(|two| board_reading(two, status_two.as_ref()));
        let status_model_two = status_bar(
            running_two,
            status_two.as_ref(),
            (backend, shader_off),
            self.audio_config,
            &hacks_two,
            board_two.as_ref(),
        );
        let sides =
            self.compare
                .as_ref()
                .zip(status.zip(status_two))
                .map(|(compare, (one, two))| {
                    let owners = [self.game.as_ref(), running_two].map(|running| {
                        running.is_some_and(|running| running.audio_owner.is_some())
                    });
                    let sound = SideSound {
                        active: compare.active,
                        owners,
                        bench: compare.bench.as_deref().map(super::locked::Bench::state),
                    };
                    [
                        sound.side(Screen::One, status_model, &one),
                        sound.side(Screen::Two, status_model_two, &two),
                    ]
                });
        if let Some(two) = screen_two {
            status_model.rewind_fields = two.rewind_fields;
            status_model.rewinding = two.rewinding;
        }
        status_model.rejoining = self.bench_rejoining();
        status_model.recording_seconds = self.recording.as_ref().map(|r| r.elapsed().as_secs_f64());
        let now = self.clock.now();
        let launching = self
            .launch_pending()
            .map(|pending| top_ui::shell::Launching {
                title: pending.title.clone(),
                game: pending.game,
                elapsed: now.saturating_sub(pending.started).as_secs_f64(),
                cloud_file: self.cloud_file(),
            });
        self.shell.set_launching(launching);
        self.shell.set_compare(self.compare_model());
        // The game stays in the model behind the library (UX-A4): only its
        // picture is left out, by the shell.
        let quick_menu = self.quick_menu_model();
        let host_overlay = self.host_overlay_open();
        // A game started in the living room plays full screen with the
        // living room's quick menu, in the Player view (UX-D3).
        status_model.can_link_handhelds = self.game.is_none() && !living_game;
        let living_players = if living_game {
            self.living_room_players()
        } else {
            Vec::new()
        };
        let (living_integer, living_shader) = self.living_room_display();
        let (auto_hdr, hdr_game, hdr_note) = if living_game && self.session.quick_menu_open() {
            // Like the shader row, step the layer that supplies the value.
            let owner = self.game.as_ref().and_then(Running::hdr_key).filter(|key| {
                self.config
                    .settings
                    .game_options
                    .get(*key)
                    .and_then(top_runtime::config::game_hdr_mode)
                    .is_some()
            });
            (Some(self.display_hdr().mode), owner, self.hdr_output_note())
        } else {
            (None, None, None)
        };
        let living_model = LivingRoomModel {
            players: &living_players,
            display: DisplayModel {
                integer_scaling: living_integer,
                shader: Some(&living_shader),
                auto_hdr,
                hdr_game,
                hdr_note: hdr_note.as_deref(),
            },
            ..self.living_room_model()
        };
        let mut living_output = LivingRoomOutput::default();
        let model = ShellModel {
            debug_modified: status.is_some_and(|s| s.debug_modified),
            game: self
                .game
                .as_ref()
                .zip(status)
                .map(|(game, status)| match screen_two {
                    Some(two) => RunningGame {
                        id: game.id,
                        paused: two.paused,
                        slot_ready: two.slot_ready,
                        // Screen 2 has no queue: a save there always
                        // waits for a completed picture.
                        debug_stop: true,
                        slots: &slots,
                        video: self.presenter.compare_video(),
                    },
                    None => RunningGame {
                        id: game.id,
                        paused: status.paused,
                        slot_ready: status.slot_ready,
                        debug_stop: game.debug_stop,
                        slots: &slots,
                        video: self.presenter.game_video(),
                    },
                }),
            status: status_model,
            sides: sides.as_ref(),
            integer_scaling: self.integer_scaling,
            fullscreen,
            notice,
            audience: if living_game {
                Audience::Player
            } else {
                self.audience
            },
            motion: self.motion,
            quick_menu,
            // Field by field, not a method on `self`: the pass below
            // borrows the other fields mutably.
            background: self
                .game
                .as_ref()
                .filter(|_| self.session.in_library())
                .map(|game| game.title.as_str()),
            host_overlay,
        };
        self.vdp_viewers.set_capture_ready(
            self.presenter
                .picture
                .as_ref()
                .is_some_and(|p| p.palette.is_some()),
        );
        let run_ahead = self
            .game
            .as_ref()
            .and_then(|game| self.config.settings.game_options.get(&game.key))
            .and_then(|options| options.get("run_ahead"))
            .or_else(|| self.config.settings.options.get("run_ahead"))
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or_default();
        self.vdp_viewers.set_run_ahead_depth(run_ahead);
        let input_focused = input.focused;
        let suggestion = self.suggestion();
        let mut profile_click = None;
        let mut gun = super::gun::Presentation::new(self, input_focused);
        let config = &self.config.settings;
        let mut pointer_down = false;
        let mut neogeo_action = None;
        let mut a5200_actions = None;
        let a5200_model = self.a5200_model();
        let mut screen_overlay_action = None;
        let screen_overlay_model = self.screen_overlay_model();
        let mut roll_action = None;
        let mut close_fields = false;
        let seats = self.bench().map_or(0, |bench| {
            u8::try_from(bench.state().seats.len()).unwrap_or(u8::MAX)
        });
        let busy = self.game.as_ref().is_some_and(|game| {
            game.pending
                .values()
                .any(|p| matches!(p, super::Pending::Movie))
        });
        let mut console_actions = Vec::new();
        let movie_plays = self.movie_plays();
        let adjust_pass = self.adjust_pass();
        if adjust_pass.is_none() {
            self.declared_adjust = None;
        }
        let mut adjust_actions = None;
        let neogeo_model = self
            .neogeo_manager
            .is_open()
            .then(|| self.neogeo_manager_model(status.as_ref()));
        let mut disc_answer = None;
        let mut lynx_geometry_answer = None;
        let mut a5200_scheme_answer = None;
        let mut a8_type_answer = None;
        let mut libretro_picker_answer = None;
        let mut nes_board_answer = None;
        let mut pce_order_answer = None;
        let mut a7800_board_answer = None;
        let mut dialog_outcome = None;
        let mut mdplus_answer = None;
        let mut mdplus_failure_answer = None;
        let mut ra_reset_answer = None;
        // Built only for a sidebar that is open: a game paints without them.
        let settings_pages = self
            .settings_window
            .is_open()
            .then(|| self.settings_pages());
        let mut frame = self.bridge.run(input, events, |ui| {
            if status_model.recording_seconds.is_some() {
                ui.request_repaint_after(Duration::from_secs(1));
            }
            let workspace = self
                .game
                .as_ref()
                .filter(|_| self.show_debugger)
                .map(|game| (&mut self.debugger, &game.view as &dyn top_host_api::Probe));
            pointer_down = ui.input(|input| input.pointer.primary_down());
            let cheat_panel = &mut self.cheats.panel;
            let mut draw_cheats = |ui: &mut top_ui::Ui| {
                cheat_actions = cheat_panel.show(ui);
            };
            let mut draw_settings = |ui: &mut top_ui::Ui| {
                let Some(pages) = &settings_pages else {
                    return;
                };
                let hosted_per_game = self.settings_window.game().and_then(|key| {
                    self.game
                        .as_ref()
                        .filter(|game| game.key == key)
                        .and_then(|game| game.hosted.as_ref())
                });
                let empty_hosted_global = std::collections::BTreeMap::new();
                if active_system == System::Arcade
                    && let Some(key) = self.settings_window.game()
                {
                    self.options.set_cabinet(key);
                }
                let (native_options, active_meta) = self
                    .options
                    .resolve_game(active_system, self.settings_window.game());
                let active_options: &dyn top_host_api::OptionSet = hosted_per_game
                    .map_or(native_options, |hosted| {
                        hosted as &dyn top_host_api::OptionSet
                    });
                let settings_game_system = if hosted_per_game.is_some() {
                    None
                } else {
                    game_system
                };
                // The Shader row shows the page system's resolved global entry
                // (#1223); the stored map is only copied when that entry
                // differs from the legacy one.
                let global = if let Some(hosted) = hosted_per_game {
                    std::borrow::Cow::Borrowed(
                        config
                            .libretro
                            .core_options
                            .get(&hosted.core_id)
                            .unwrap_or(&empty_hosted_global),
                    )
                } else {
                    crate::shading::settings_global_view(&config.options, active_system)
                };
                // The High Score Cartridge's global choice has its own setting.
                let mut global = global;
                if !config.a7800_hsc.is_default() {
                    global.to_mut().insert(
                        top_runtime::launch::a7800::A7800_HSC_KEY.into(),
                        config.a7800_hsc.key().into(),
                    );
                }
                let running_options: Option<&dyn top_host_api::OptionSet> =
                    self.game.as_ref().map(|game| {
                        game.hosted.as_ref().map_or_else(
                            || self.options.for_system(running_system(game)),
                            |hosted| hosted as &dyn top_host_api::OptionSet,
                        )
                    });
                let shown_bios = crate::bios::shown_page(
                    &self.bios.page,
                    self.settings_window.selected_system(),
                    config,
                );
                let show_enhanced_psg = if self.settings_window.game().is_some() {
                    self.cartridge_page
                        .as_ref()
                        .is_some_and(|(_, _, page, _)| page.supports_enhanced_psg)
                } else {
                    active_meta.supports_enhanced_psg
                };
                let per_game = super::settings_ui::per_game_options(
                    &config.game_options,
                    self.settings_window
                        .game()
                        .and_then(|key| self.consoles.get(key)),
                );
                let ra_settings = self
                    .achievements
                    .settings_page(&config.retroachievements, self.game.is_some());
                let ngcd_card_prep = ngcd_universe_cdz_blank_card.then_some(NgcdCardPrepPage {
                    busy: self.ngcd_card_prep.is_some(),
                    blocked_by_running_game: self.game.as_ref().is_some_and(|game| game.ngcd),
                });
                let audio = screen_two.or(status).map(|status| status.audio);
                let settings = SettingsModel {
                    save_diagnostic_logs: Some(config.save_diagnostic_logs),
                    console_window: Some(crate::console::wanted()),
                    enhanced_psg_running: self.game.as_ref().and_then(|game| game.enhanced_psg),
                    ngcd_card_prep,
                    solar_light: self
                        .game
                        .as_ref()
                        .and_then(|game| game.gba_sensors)
                        .filter(|host| host.sensors.solar)
                        .map(|host| host.solar),
                    master_volume: Some(top_ui::settings::MasterVolumePage {
                        percent: config.master_volume.percent(),
                        muted: config.master_volume.muted,
                        readout: config.master_volume.readout(),
                    }),
                    audio_latency: Some(AudioLatencyPage {
                        requested_ms: config.audio_buffer_target.ms(),
                        effective_ms: audio.map(|audio| audio.effective_target_ms),
                        fallback: audio.and_then(|audio| audio.fallback).map(
                            |reason| match reason {
                                AudioTargetFallback::DeviceBufferTooLarge => {
                                    AudioBufferFallback::DeviceBufferTooLarge
                                }
                                AudioTargetFallback::RecurrentUnderruns => {
                                    AudioBufferFallback::RecurrentUnderruns
                                }
                            },
                        ),
                    }),
                    options: active_options,
                    running_options,
                    systems: System::CATALOG,
                    game_system: settings_game_system,
                    video: Some(&pages.video),
                    audio_output: Some(&pages.audio_output),
                    guest_diagnostics: Some(self.options.guest_diagnostics()),
                    show_enhanced_psg,
                    shared_console_note: active_meta.shared_console,
                    shared_controls_note: active_meta.shared_controls,
                    system_note: None,
                    global: &global,
                    per_game: &per_game,
                    running_game: self.game.as_ref().map(|game| game.key.as_str()),
                    integrity_mode: status.is_some_and(|status| status.integrity),
                    library: Some(&pages.library),
                    bios: Some(&shown_bios),
                    folders: Some(&pages.locations),
                    controls: Some(&pages.controls),
                    hotkeys: Some(&pages.hotkeys),
                    cartridge: self.cartridge_page.as_ref().map(|(_, _, page, _)| page),
                    playback: Some(playback::page(
                        playback::config(config),
                        status.as_ref(),
                        pages.rewind_controller.as_deref(),
                    )),
                    achievements: Some(&ra_settings),
                    libretro: Some(&pages.libretro),
                    audience: self.audience,
                };
                changes = if living_game {
                    self.settings_window.show_living_room(ui, &settings)
                } else {
                    self.settings_window.show(ui, &settings)
                };
                crate::shading::scope_shader_changes(&mut changes, active_meta.shader_key);
            };
            if living_game {
                (output, living_output) =
                    self.shell.show_living_room_game(ui, model, &living_model);
                draw_settings(ui);
            } else {
                let performance = self.shell.library.view.performance;
                let cheats = self.shell.library.view.cheats;
                output = self.shell.show_with_panels(
                    ui,
                    model,
                    workspace,
                    Some(&mut panel),
                    Some(&mut draw_cheats),
                    settings_pages
                        .as_ref()
                        .map(|_| &mut draw_settings as &mut dyn FnMut(&mut top_ui::Ui)),
                );
                if (!performance && self.shell.library.view.performance)
                    || (!cheats && self.shell.library.view.cheats)
                    || self.shell.game_only()
                {
                    self.settings_window.close();
                }
            }
            if output.game_only {
                super::gun::tdo_pointer(
                    ui,
                    &output,
                    &self.presenter,
                    self.game.as_ref(),
                    self.compare.as_ref(),
                    input_focused,
                );
                gun.sample(
                    ui,
                    output.video_rect,
                    output.game_rect,
                    &self.input,
                    true,
                    self.shell.justifier_reload_down(ui),
                );
                return;
            }
            if let Some((offer, banner)) = &suggestion {
                profile_click = banner.show(ui).map(|action| (*offer, action));
            }
            self.vdp_viewers.pick_picture(
                ui,
                output
                    .video_rect
                    .map(|rect| (rect, self.presenter.video_rotation)),
                self.presenter
                    .picture
                    .as_ref()
                    .and_then(|p| p.palette.as_deref()),
                input.focused
                    && !self.settings_window.owns_input()
                    && self.dialog.is_none()
                    && self.lynx_geometry_prompt.is_none()
                    && self.a5200_scheme_prompt.is_none()
                    && self.a8_type_prompt.is_none()
                    && !self.libretro.picker.is_open()
                    && self.nes_board_prompt.is_none()
                    && self.pce_order_prompt.is_none()
                    && self.a7800_board_prompt.is_none()
                    && self.xband_prompt.is_none()
                    && self.mdplus_prompt.is_none()
                    && self.mdplus_import.is_none(),
            );
            self.vdp_viewers.show(ui);
            if let Some(model) = &neogeo_model {
                neogeo_action = self.neogeo_manager.show(ui.ctx(), model);
            }
            let cards = &mut self.memory_cards;
            if let Some(action) = cards.window.show(ui.ctx(), &cards.rows) {
                output.commands.push(ShellCommand::MemoryCard(None, action));
            }
            let clocks = &mut self.clocks;
            let shown = clocks.rows.as_deref().unwrap_or_default();
            if let Some(action) = clocks.window.show(ui.ctx(), shown) {
                output.commands.push(ShellCommand::Clock(action));
            }
            if let Some(model) = &a5200_model {
                a5200_actions = Some(self.a5200.show(ui, model));
            }
            let screen_one_rect = if self.compare.is_some() {
                output.video_rect.or(output.game_rect)
            } else {
                output.game_rect
            };
            super::a5200::show_key_pickers(
                ui,
                0,
                screen_one_rect,
                status.as_ref(),
                self.game.as_ref(),
            );
            if let Some(compare) = self.compare.as_ref() {
                super::a5200::show_key_pickers(
                    ui,
                    1,
                    output.compare_rect,
                    status_two.as_ref(),
                    Some(&compare.running),
                );
            }
            screen_overlay_action = self.screen_overlay.show(ui, screen_overlay_model.as_ref());
            roll_action = self.input_roll.show(ui.ctx(), busy);
            close_fields = self.bench_fields.show(ui.ctx(), seats);
            console_actions = self
                .console_panel
                .show(ui.ctx(), &console_rows, movie_plays);
            if !fullscreen
                && !status_model.integrity
                && self.audience.is_developer()
                && let Some(game) = &self.game
                && let Some(command) = self.debugger.show_console(ui, &game.view)
            {
                output.debug_command = output.debug_command.take().or(Some(command));
            }
            if !fullscreen
                && !status_model.integrity
                && self.audience.is_developer()
                && let Some(game) = &self.game
                && self.debugger.show_memory_windows(ui, &game.view)
            {
                self.show_debugger = true;
            }
            if !status_model.integrity
                && self.audience.is_developer()
                && let Some(game) = &self.game
            {
                self.debugger.show_watch_overlay(ui, &game.view);
            }
            if self
                .hack_browser
                .as_mut()
                .is_some_and(|browser| browser.show(ui))
            {
                self.hack_browser = None;
            }
            if self.events.open
                && let Some(game) = &self.game
                && !game.is_pbc()
            {
                let packet = game
                    .event_feed
                    .as_ref()
                    .and_then(super::events::Reader::latest)
                    .filter(|p| {
                        status.and_then(|s| s.event_version).is_some_and(
                            |(epoch, generation, _)| {
                                (epoch, generation) == (p.header.epoch, p.header.generation)
                            },
                        )
                    });
                if let Some(rule) = self.events.show(
                    ui,
                    packet.as_deref(),
                    super::events::unavailable(game, status.is_some_and(|s| s.integrity)),
                ) {
                    output.debug_command = Some(top_ui::debugger::Command::SetRule(rule));
                }
            }
            open_settings(
                &mut self.settings_window,
                &output,
                self.game.as_ref(),
                self.shell.library.view.system,
            );
            if self.settings_window.is_open() && output.settings_opener.is_some() {
                ui.ctx().request_repaint();
            } else {
                self.settings_window.show_closed(ui);
            }
            if let Some((open, pass)) = self.declared_adjust.as_mut().zip(adjust_pass.as_ref()) {
                adjust_actions = Some(open.show(ui, pass));
            }
            if let Some(import) = &self.import
                && notice::importing(ui, &import.label())
            {
                self.import = None;
            }
            if let Some(search) = &self.disc_search
                && notice::preparing(ui, &top_i18n::t!("md-find-disc-title"), &search.label())
            {
                self.disc_search = None;
            }
            let tdo_in_use = self
                .game
                .iter()
                .chain(self.compare.iter().map(super::compare::Compare::running))
                .any(|game| game.files.save == self.tdo_nvram.path());
            self.tdo_nvram.show(ui, tdo_in_use);
            self.jag_saves.show(ui, &jag_in_use);
            if let Some((source, choice, problem)) = &self.disc_prompt {
                disc_answer = select_disc_family(ui, source, choice, problem);
            }
            if let Some((source, choice, problem)) = &self.lynx_geometry_prompt {
                let title = top_i18n::t!("dialog-lynx-geometry-title", title = source.title());
                let body = top_i18n::t!(
                    "dialog-lynx-geometry-body",
                    bytes = choice.file_len.to_string()
                );
                let choices: Vec<String> = choice
                    .candidates
                    .iter()
                    .copied()
                    .map(top_runtime::launch::lynx::describe_geometry)
                    .collect();
                lynx_geometry_answer = notice::choose_lynx_geometry(
                    ui,
                    &title,
                    &body,
                    (!problem.detail.is_empty()).then_some(problem.detail.as_str()),
                    &choices,
                );
            }
            if let Some((source, choice, _)) = &self.a5200_scheme_prompt {
                let title = top_i18n::t!("dialog-a5200-type-title", title = source.title());
                let body = top_i18n::t!("dialog-a5200-type-body");
                let choices: Vec<String> = choice
                    .candidates
                    .iter()
                    .copied()
                    .map(crate::launch::a5200::scheme_label)
                    .collect();
                a5200_scheme_answer = notice::choose_from_list(
                    ui,
                    "choose a5200 type",
                    &title,
                    &body,
                    None,
                    &choices,
                );
            }
            if let Some((source, choice, _)) = &self.a8_type_prompt {
                let title = top_i18n::t!("a8-type-title", title = source.title());
                let body = top_i18n::t!("a8-type-body");
                let choices: Vec<String> = choice
                    .candidates
                    .iter()
                    .copied()
                    .map(crate::launch::a8::type_label)
                    .collect();
                a8_type_answer =
                    notice::choose_from_list(ui, "choose a8 type", &title, &body, None, &choices);
            }
            if let Some(ctx) = &self.libretro.picker_context {
                let model = top_ui::libretro_picker::LibretroPickerModel {
                    rom_title: &ctx.rom_title,
                    extension: &ctx.extension,
                    cores: &ctx.cores,
                    default_remember: false,
                };
                libretro_picker_answer = self.libretro.picker.show(ui, &model);
            }
            if let Some((source, choice, problem)) = &self.nes_board_prompt {
                let title = top_i18n::t!("dialog-nes-board-title", title = source.title());
                let body =
                    top_i18n::t!("dialog-nes-board-body", reason = choice.ambiguity.reason());
                let choices: Vec<String> = choice
                    .candidates
                    .iter()
                    .map(|candidate| candidate.label().to_owned())
                    .collect();
                nes_board_answer = notice::choose_nes_board(
                    ui,
                    &title,
                    &body,
                    (!problem.detail.is_empty()).then_some(problem.detail.as_str()),
                    &choices,
                );
            }
            if let Some((source, prompt, problem)) = &self.a7800_board_prompt {
                let title = top_i18n::t!("dialog-a7800-board-title", title = source.title());
                let body = if prompt.conflict {
                    top_i18n::t!("dialog-a7800-board-conflict-body")
                } else {
                    let size = prompt.file_len.div_ceil(1024).to_string();
                    top_i18n::t!("dialog-a7800-board-body", size = size.as_str())
                };
                let choices: Vec<String> = prompt
                    .choices
                    .iter()
                    .map(|id| crate::launch::a7800::choice_label(id))
                    .collect();
                a7800_board_answer = notice::choose_from_list(
                    ui,
                    "choose 7800 board",
                    &title,
                    &body,
                    (!problem.detail.is_empty()).then_some(problem.detail.as_str()),
                    &choices,
                );
            }
            if let Some((source, _)) = &self.pce_order_prompt {
                let title = top_i18n::t!("dialog-pce-order-title", title = source.title());
                pce_order_answer = notice::choose_card_order(
                    ui,
                    &title,
                    &top_i18n::t!("dialog-pce-order-body"),
                    &[
                        top_i18n::t!("dialog-pce-order-standard"),
                        top_i18n::t!("dialog-pce-order-flipped"),
                    ],
                );
            }
            if let Some(outcome) = show_dialog(ui, &mut self.dialog, &mut self.settings_window) {
                dialog_outcome = Some(outcome);
            }
            if self.mdplus_import.as_ref().is_some_and(|import| {
                notice::preparing(
                    ui,
                    &top_i18n::t!("dialog-preparing-mdplus"),
                    &import.cue.display().to_string(),
                )
            }) {
                self.mdplus_import = None;
            }
            if let Some(prompt) = &self.mdplus_prompt
                && let Some(answer) = notice::mdplus_pairing(
                    ui,
                    &prompt
                        .staged
                        .locator
                        .file()
                        .map(top_content::Source::title)
                        .unwrap_or_default(),
                    &prompt.cue.file_name().unwrap_or_default().to_string_lossy(),
                )
            {
                mdplus_answer = Some(answer);
            }
            if let Some(a) = &self.link_prompt
                && let Some(command) = notice::link_game_gears(ui, &a.title())
            {
                output.commands.push(command);
            }
            if self.xband_file_picker.is_none()
                && let Some(prompt) = &mut self.xband_prompt
                && let Some(answer) = prompt.show(ui)
            {
                output.commands.push(ShellCommand::XbandPicker(answer));
            }
            if let Some(failure) = &self.mdplus_failure {
                mdplus_failure_answer = match notice::ask(
                    ui,
                    &Message {
                        title: &failure.title,
                        lines: &failure.lines,
                        detail: Some(&failure.detail),
                        action: Some("Play without MD+ music"),
                        secondary: Some("Choose a different pack…"),
                        dismiss: Some("Cancel"),
                    },
                ) {
                    Answer::Open => None,
                    Answer::Done => Some(notice::MdPlusAnswer::Cancel),
                    Answer::Action(_) => Some(notice::MdPlusAnswer::No),
                    Answer::Secondary(_) => Some(notice::MdPlusAnswer::Choose),
                };
            }
            if let Some(prompt) = &self.achievements.reset_prompt {
                let lines = [
                    prompt.reason.clone(),
                    "Unsaved progress in the current session will be lost if you reboot."
                        .to_owned(),
                ];
                ra_reset_answer = match notice::ask(
                    ui,
                    &Message {
                        title: "Cold reboot required for Hardcore mode",
                        lines: &lines,
                        detail: None,
                        action: Some("Cold reboot into Hardcore"),
                        secondary: Some("Stay in Softcore"),
                        dismiss: None,
                    },
                ) {
                    Answer::Open => None,
                    Answer::Done | Answer::Secondary(_) => Some(false),
                    Answer::Action(_) => Some(true),
                };
            }
            self.achievements.draw_overlays(
                ui,
                output.video_rect,
                &config.retroachievements,
                output.game_only,
            );
            super::gun::tdo_pointer(
                ui,
                &output,
                &self.presenter,
                self.game.as_ref(),
                self.compare.as_ref(),
                input_focused
                    && !self.settings_window.owns_input()
                    && !self.tdo_nvram.is_open()
                    && !self.jag_saves.is_open(),
            );
            gun.sample(
                ui,
                output.video_rect,
                output.game_rect,
                &self.input,
                !self.settings_window.owns_input()
                    && self.dialog.is_none()
                    && self.lynx_geometry_prompt.is_none()
                    && self.a5200_scheme_prompt.is_none()
                    && self.a8_type_prompt.is_none()
                    && !self.libretro.picker.is_open()
                    && self.nes_board_prompt.is_none()
                    && self.pce_order_prompt.is_none()
                    && self.a7800_board_prompt.is_none()
                    && self.xband_prompt.is_none()
                    && self.mdplus_prompt.is_none()
                    && self.mdplus_import.is_none(),
                self.shell.justifier_reload_down(ui),
            );
        });
        self.play_nav_sounds(&living_output.sounds);
        for hook in std::mem::take(&mut living_output.hooks) {
            output.commands.extend(self.living_room_hook(hook));
        }
        if !living_output.edits.is_empty() {
            self.settings_edits(living_output.edits);
        }
        if output.game_only {
            // Discard any fading popup meshes, but deliver the atlas updates
            // so the normal UI can resume on the next Escape.
            frame.meshes.clear();
            frame.cursor_icon = top_ui::CursorIcon::None;
            self.presenter.preview.set(None);
            self.presenter.crosshair = None;
            self.presenter.shot_marker = None;
            self.gun_presses = gun.presses;
            return (frame, output, changes);
        }
        let preview = self.presenter.picture.as_ref().and_then(|p| {
            self.vdp_viewers
                .preview_frame(p.as_frame(), p.palette.as_deref())
        });
        self.presenter.preview.set(preview);
        self.gun_presses = gun.presses;
        self.presenter.crosshair = gun.crosshair;
        if let Some((offer, action)) = profile_click
            && let Err(error) = self.answer_suggestion(offer, action, input_focused)
        {
            self.report(error);
        }
        if let Some(answer) = mdplus_answer
            && let Err(error) = self.answer_mdplus(answer)
        {
            self.report(error);
        }
        match dialog_outcome {
            Some(DialogOutcome::MegaCdRetry(source)) => self.request_mega_cd_retry(source),
            Some(DialogOutcome::FindDisc(source)) => self.find_moved_disc(source),
            Some(DialogOutcome::LocateFile(source)) => self.locate_missing = Some(source),
            Some(DialogOutcome::RemoveFromLibrary(source)) => self.remove_missing_file(&source),
            Some(DialogOutcome::ChooseAttached(action)) => self.replace_attached(action),
            Some(DialogOutcome::StartWithoutAttached(action)) => {
                self.start_without_attached(&action);
            }
            Some(DialogOutcome::StartWithoutSave(start)) => self.start_without_save(start),
            Some(DialogOutcome::CardForState(wanted)) => {
                if let Err(error) = self.change_card_for_state(wanted) {
                    self.report(error);
                }
            }
            None => {}
        }
        if let Some(action) = neogeo_action {
            self.handle_neogeo_manager(action);
        }
        if let Some(actions) = a5200_actions {
            self.handle_a5200(actions);
        }
        if let Some(action) = screen_overlay_action {
            self.handle_screen_overlay(action);
        }
        if let Some(action) = roll_action
            && let Err(error) = self.send_roll(super::movies::roll_action(action))
        {
            self.report(error);
        }
        if close_fields
            && let Some(bench) = self.bench_mut()
            && let Err(error) = bench.observe_fields(false)
        {
            self.report(error);
        }
        self.handle_console_panel(console_actions);
        if let Some(actions) = adjust_actions {
            self.handle_adjust(actions);
        }
        if let Some(answer) = disc_answer {
            let prompt = self.disc_prompt.take();
            if let Some(((source, choice, _), family)) = prompt.zip(answer) {
                self.request_ngcd(Some((source, choice, family)));
            }
        }
        if let Some(answer) = lynx_geometry_answer {
            let prompt = self.lynx_geometry_prompt.take();
            if let Some(((source, choice, _), index)) = prompt.zip(answer)
                && let Some(&geometry) = choice.candidates.get(index)
            {
                self.apply_lynx_geometry_choice(&source, &choice.key, geometry);
            }
        }
        if let Some(answer) = a5200_scheme_answer {
            let prompt = self.a5200_scheme_prompt.take();
            if let Some(((source, choice, _), index)) = prompt.zip(answer)
                && let Some(&scheme) = choice.candidates.get(index)
            {
                self.apply_a5200_scheme_choice(&source, &choice.key, scheme);
            }
        }
        if let Some(answer) = a8_type_answer {
            let prompt = self.a8_type_prompt.take();
            if let Some(((source, choice, _), index)) = prompt.zip(answer)
                && let Some(&type_id) = choice.candidates.get(index)
            {
                self.apply_a8_type_choice(&source, &choice.key, type_id);
            }
        }
        if let Some(answer) = libretro_picker_answer {
            self.handle_libretro_picker_answer(answer);
        }
        if let Some(answer) = nes_board_answer {
            let prompt = self.nes_board_prompt.take();
            if let Some(((source, choice, _), index)) = prompt.zip(answer)
                && let Some(&picked) = choice.candidates.get(index)
            {
                self.apply_nes_board_choice(&source, &choice.key, picked);
            }
        }
        if let Some(answer) = a7800_board_answer {
            let prompt = self.a7800_board_prompt.take();
            if let Some(((source, prompt, _), index)) = prompt.zip(answer)
                && let Some(&choice) = prompt.choices.get(index)
            {
                self.apply_a7800_board_choice(&source, &prompt.key, choice);
            }
        }
        if let Some(answer) = pce_order_answer {
            let prompt = self.pce_order_prompt.take();
            if let Some(((source, key), index)) = prompt.zip(answer)
                && let Some(order) = ["cpu", "reversed"].get(index)
            {
                self.apply_pce_order_choice(&source, &key, order);
            }
        }
        if let Some(answer) = mdplus_failure_answer
            && let Err(error) = self.answer_mdplus_failure(answer)
        {
            self.report(error);
        }
        if let Some(reboot) = ra_reset_answer {
            if reboot {
                self.achievements.reset_prompt = None;
                if let Some(locator) = self.game.as_ref().map(|g| g.locator.clone()) {
                    self.config.settings.retroachievements.hardcore = true;
                    self.save_config();
                    if let Err(error) = self.open_source(&locator) {
                        self.report(error);
                    }
                }
            } else {
                self.achievements.stay_in_softcore();
                self.config.settings.retroachievements.hardcore = false;
                self.save_config();
                for line in self.achievements.drain_logs() {
                    self.diagnostic(format_args!("{line}"));
                }
            }
        }
        self.presenter.shot_marker = gun.marker;
        self.cheat_actions(std::mem::take(&mut cheat_actions));
        if record_toggle.get() {
            output
                .commands
                .push(ShellCommand::TogglePerformanceRecording);
        }
        if let Some(opener) = output.settings_opener.as_ref() {
            if let Some(id) = output.commands.iter().find_map(|command| match command {
                ShellCommand::OpenLibraryGameSettings(id) => Some(*id),
                _ => None,
            }) {
                self.open_library_settings(id, opener);
            } else {
                self.library_settings = None;
            }
        }
        if !pointer_down {
            self.save_library_view();
        }
        (frame, output, changes)
    }
}

/// A machine's published status, with what its disc drive holds now.
fn read_status(game: &mut Running) -> top_runtime::Status {
    let status = game.core.runtime.status();
    if let Some(cd) = game.cd.as_mut() {
        cd.reading.tray = status.cd_tray.map(top_runtime::CdTrayStatus::state);
    }
    status
}

/// The switches of a running console that has them.
fn console_reading(game: &Running, status: &top_runtime::Status) -> Option<ConsoleReading> {
    use top_content::Family;
    if game.hosted.is_some() {
        return None;
    }
    if game.family == Family::Atari2600
        && let Some(console) = status.console
    {
        return Some(ConsoleReading::new(
            console.reset,
            console.select,
            console.colour,
            console.colour_wired,
            console.difficulty_a,
        ));
    }
    if game.hardware_family == Family::Atari7800
        && let Some(console) = status.a7800_console
    {
        return Some(ConsoleReading::a7800(
            console.reset,
            console.select,
            console.pause,
            console.difficulty_a,
        ));
    }
    (status.a8_keyboard)
        .filter(|_| game.family == Family::Atari8Bit)
        .map(ConsoleReading::xegs)
}

/// The board of a running game, unless a hosted core runs it.
fn board_reading<'a>(
    game: &'a Running,
    status: Option<&top_runtime::Status>,
) -> Option<BoardReading<'a>> {
    use top_content::Family;
    game.hosted.is_none().then(|| BoardReading {
        short: &game.board.short,
        full: &game.board.full,
        source: game.board.source,
        console: status.and_then(|status| console_reading(game, status)),
        tape: status
            .and_then(|status| status.tape)
            .filter(|_| game.family == Family::Atari2600),
        pocket: game.family.is_pocket(),
        neogeo: (game.family == Family::NeoGeo).then(|| {
            let ng = status.and_then(|status| status.neogeo);
            top_ui::shell::NeoGeoBoardReading {
                is_mvs: ng.is_some_and(|s| s.is_mvs),
                has_card_slot: ng.is_none_or(|s| s.has_card_slot),
            }
        }),
    })
}

/// Which of two machines is heard, and the timeline they may share.
struct SideSound {
    active: Screen,
    /// Whether each game holds a sound output of its own.
    owners: [bool; 2],
    bench: Option<top_runtime::bench::BenchState>,
}

impl SideSound {
    /// Complete one machine's readings with what the pair decides: whether it
    /// is heard and, with time locked, that it waits and how far back the
    /// shared history goes.
    fn side<'a>(
        &self,
        screen: Screen,
        mut status: ShellStatus<'a>,
        read: &top_runtime::Status,
    ) -> SideStatus<'a> {
        let index = screen.index();
        // A bench plays both machines through one output, which one of the two
        // games holds.
        let (output, heard) = match &self.bench {
            Some(bench) => {
                let away = [100, -100][index];
                (self.owners.contains(&true), bench.balance.percent() != away)
            }
            None => (self.owners[index], self.active == screen),
        };
        if let Some(audio) = status.audio.as_mut() {
            *audio = shell_audio(read);
            if !output {
                audio.band = AudioBand::Muted;
                audio.muted = true;
            } else if !heard {
                audio.band = AudioBand::OtherScreen;
                audio.muted = true;
            }
        }
        if let Some(bench) = &self.bench {
            status.rewind_seconds = bench.rewind_span.map(|span| span.as_secs_f64());
            status.waiting = bench.seats.get(index).is_some_and(|seat| seat.held);
            if let Some(audio) = &mut status.audio {
                audio.muted |= status.waiting;
            }
        }
        SideStatus {
            paused: read.paused,
            debug_modified: read.debug_modified,
            status,
        }
    }
}

/// The status bar's readings: the runtime's, the board in use, a muted
/// audio device, and why a preset was turned off.
fn status_bar<'a>(
    game: Option<&'a Running>,
    status: Option<&top_runtime::Status>,
    (backend, shader_off): (&'a str, Option<&'a str>),
    audio: AudioConfig,
    hacks: &'a [(&'a str, &'a str)],
    board: Option<&'a BoardReading<'a>>,
) -> top_ui::shell::ShellStatus<'a> {
    let mut model = status.map_or_else(top_ui::shell::ShellStatus::default, |status| {
        let mut model = shell_status(status, audio, backend, hacks);
        model.loose_cartridge = game.is_some_and(|game| {
            game.hosted.is_none()
                && game.core.runtime.status().video_accuracy_label.is_none()
                && game.family == top_content::Family::MegaDrive
                && !game.no_disc
                && game.core.runtime.status().cd_tray.is_none()
                && game
                    .locator
                    .file()
                    .is_some_and(|file| file.member.is_none())
                && game.patched.is_none()
        });
        model.no_disc = game.is_some_and(|game| game.no_disc);
        model.patched_rom = game.is_some_and(|game| game.patched.is_some());
        model.record_movie = game.and_then(super::movies::record_offer);
        model.record_movie_start = game.and_then(super::movies::start_offer);
        model.can_play_movie = game.is_some_and(super::movies::can_play);
        model.sms_vdp = game.is_some_and(|game| {
            game.hosted.is_none()
                && matches!(
                    game.family,
                    top_content::Family::MasterSystem | top_content::Family::GameGear
                )
        });
        model.cd = game.and_then(|g| g.cd.as_ref()).map(|cd| &cd.reading);
        model.pce_saves = game
            .and_then(|g| g.pce_saves.as_ref())
            .map_or([false; 3], |(_, files)| {
                std::array::from_fn(|i| files[i].is_some())
            });
        model.ereader = game.is_some_and(|game| game.ereader);
        model.memory_cards = game.is_some_and(|game| {
            game.hosted.is_none() && super::memory_cards::has_slots(game.family)
        });
        model.mdplus = game
            .and_then(|g| g.mdplus.as_ref())
            .map(|m| (&m.reading, m.warning));
        if game.is_some_and(|game| game.audio_owner.is_none())
            && let Some(audio) = &mut model.audio
        {
            audio.muted = true;
            audio.band = top_ui::shell::AudioBand::Muted;
        }
        model
    });
    model.shader_off = shader_off;
    model.board = board;
    model.hosted_core =
        game.and_then(|game| game.hosted.as_ref())
            .map(|hosted| top_ui::shell::HostedCoreReading {
                name: &hosted.snapshot.info.name,
                version: &hosted.snapshot.info.version,
                serialization_note: hosted.serialization_note.as_deref(),
            });
    model
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn neogeo_store_dir(&self) -> std::path::PathBuf {
        let saves = self.folders.path(DataFolder::Saves, &self.config.settings);
        crate::launch::neogeo::store_dir(&saves)
    }

    fn neogeo_manager_model(
        &self,
        status: Option<&top_runtime::Status>,
    ) -> top_ui::neogeo_manager::ManagerModel {
        use top_session::neogeo_persist::{CabinetId, CardBody, Store};
        use top_ui::neogeo_manager::{CabinetDefEntry, CardEntry, LibraryGameChoice, ManagerModel};

        let ng = status.and_then(|s| s.neogeo);
        let dir = self.neogeo_store_dir();
        let saved_defs = crate::launch::neogeo::load_cabinets(&dir);
        let mut store = Store::new(crate::launch::neogeo::FsFiles::new(dir));
        let mut cards = Vec::new();
        let active_id = ng.and_then(|s| s.active_card_id);
        if let Ok(ids) = store.list_cards() {
            for (index, id) in ids.into_iter().enumerate() {
                let (sealed, head) = store
                    .load_card(id)
                    .map_or((None, 0), |(bytes, head, _)| (bytes, head));
                let wp = sealed
                    .as_deref()
                    .and_then(|bytes| CardBody::open(bytes).ok())
                    .is_some_and(|(body, _)| body.write_protected);
                cards.push(CardEntry {
                    id: id.0,
                    label: format!("Card {}", index + 1),
                    generation: head,
                    write_protected: wp,
                    active: active_id == Some(id.0),
                });
            }
        }
        let cab_id = ng.filter(|s| s.is_mvs).and_then(|s| {
            s.active_cabinet_id
                .map(CabinetId)
                .or(Some(crate::launch::neogeo::DEFAULT_CABINET_ID))
        });
        let cab_gen = cab_id
            .and_then(|id| store.load(Some(id), None, &[]).ok())
            .and_then(|loaded| loaded.expected.cabinet.map(|(_, head)| head))
            .unwrap_or(0);
        let saved_cabinets = saved_defs
            .into_iter()
            .map(|def| {
                let variant = top_runtime::NeoGeoBoardVariant::from_key(&def.variant);
                let slot_count = variant.map_or(u8::try_from(def.slots.len()).unwrap_or(0), |v| {
                    v.spec().slots
                });
                let filled_slots = u8::try_from(
                    def.slots
                        .iter()
                        .filter(|s| s.as_deref().is_some_and(|p| !p.is_empty()))
                        .count(),
                )
                .unwrap_or(0);
                let generation = store
                    .load(Some(CabinetId(def.id)), None, &[])
                    .ok()
                    .and_then(|loaded| loaded.expected.cabinet.map(|(_, head)| head))
                    .unwrap_or(0);
                CabinetDefEntry {
                    id: def.id,
                    name: def.name,
                    variant_name: variant.map_or_else(|| def.variant.clone(), |v| v.name().into()),
                    variant_key: def.variant,
                    slot_count,
                    filled_slots,
                    generation,
                }
            })
            .collect();
        let library_games = self
            .library
            .neogeo_sources()
            .into_iter()
            .map(|(label, path)| LibraryGameChoice {
                label,
                path: path.to_string_lossy().into_owned(),
            })
            .collect();
        ManagerModel {
            board_name: self
                .game
                .as_ref()
                .map_or_else(|| "Neo Geo".into(), |g| g.board.short.clone()),
            is_mvs: ng.is_some_and(|s| s.is_mvs),
            has_card_slot: ng.is_none_or(|s| s.has_card_slot),
            card_inserted: ng.is_some_and(|s| s.card_inserted),
            card_write_protected: ng.is_some_and(|s| s.card_write_protected),
            saves_detached: ng.is_some_and(|s| s.saves_detached),
            cabinet_id: cab_id.map(|id| crate::launch::neogeo::cabinet_hex(&id.0)),
            cabinet_generation: cab_gen,
            bios_change_notice: None,
            status_note: self.neogeo_manager_note.clone(),
            cards,
            active_slot: ng.map_or(0, |s| s.active_slot),
            slot_count: ng.map_or(1, |s| s.slot_count),
            led1: ng.map_or(0, |s| s.led1),
            led2: ng.map_or(0, |s| s.led2),
            marquee_lamp: ng.and_then(|s| s.marquee_lamp),
            saved_cabinets,
            library_games,
        }
    }

    #[allow(clippy::too_many_lines)] // Keep each manager action with its dispatch and feedback.
    fn handle_neogeo_manager(&mut self, action: top_ui::neogeo_manager::ManagerAction) {
        use top_runtime::{Command, NeoGeoCabinetAction};
        use top_session::neogeo_persist::{CardId, Store};
        use top_ui::neogeo_manager::ManagerAction;

        let dir = self.neogeo_store_dir();
        match action {
            ManagerAction::SaveAndLaunchCabinet(draft) => {
                let Some(variant) = top_runtime::NeoGeoBoardVariant::from_key(&draft.variant_key)
                else {
                    self.neogeo_manager_note =
                        Some(format!("Unknown board variant: {}", draft.variant_key));
                    return;
                };
                let slot_count = usize::from(variant.spec().slots);
                let mut cabinets = crate::launch::neogeo::load_cabinets(&dir);
                let id = crate::launch::neogeo::next_cabinet_id(&dir, &cabinets).0;
                let name = if draft.name.trim().is_empty() {
                    format!("{} cabinet", variant.name())
                } else {
                    draft.name.trim().to_owned()
                };
                let slots = draft
                    .slots
                    .iter()
                    .take(slot_count)
                    .map(|p| (!p.is_empty()).then(|| p.clone()))
                    .collect();
                let cab = crate::launch::neogeo::SavedCabinet {
                    id,
                    name,
                    variant: variant.key().into(),
                    slots,
                };
                cabinets.push(cab.clone());
                if let Err(err) = crate::launch::neogeo::save_cabinets(&dir, &cabinets) {
                    self.neogeo_manager_note = Some(format!("Could not save cabinet: {err}"));
                    return;
                }
                self.neogeo_manager.close();
                if let Err(err) = self.open_neogeo_cabinet(&cab) {
                    self.neogeo_manager_note = Some(format!("Could not launch cabinet: {err}"));
                }
                return;
            }
            ManagerAction::LaunchCabinet(id) => {
                let cabinets = crate::launch::neogeo::load_cabinets(&dir);
                let Some(cab) = cabinets.into_iter().find(|c| c.id == id) else {
                    self.neogeo_manager_note = Some("Cabinet definition not found.".into());
                    return;
                };
                self.neogeo_manager.close();
                if let Err(err) = self.open_neogeo_cabinet(&cab) {
                    self.neogeo_manager_note = Some(format!("Could not launch cabinet: {err}"));
                }
                return;
            }
            ManagerAction::DeleteCabinet(id) => {
                let mut cabinets = crate::launch::neogeo::load_cabinets(&dir);
                cabinets.retain(|c| c.id != id);
                if let Err(err) = crate::launch::neogeo::save_cabinets(&dir, &cabinets) {
                    self.neogeo_manager_note = Some(format!("Could not delete cabinet: {err}"));
                } else {
                    self.neogeo_manager_note = Some(
                        "Removed cabinet definition (its backup RAM stays in the save store)."
                            .into(),
                    );
                }
                return;
            }
            _ => {}
        }

        let Some(game) = &mut self.game else {
            return;
        };
        if game.family != top_content::Family::NeoGeo {
            return;
        }
        match action {
            ManagerAction::Close => {
                self.neogeo_manager_note = None;
            }
            ManagerAction::NewCard => {
                let mut store = Store::new(crate::launch::neogeo::FsFiles::new(dir));
                let next_num = store.list_cards().map_or(1u128, |ids| {
                    ids.into_iter()
                        .map(|id| u128::from_be_bytes(id.0))
                        .max()
                        .unwrap_or(0)
                        .saturating_add(1)
                });
                let id = next_num.to_be_bytes();
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::InsertCard {
                        id,
                        sealed: None,
                        expected_head: 0,
                        write_protected: false,
                    }));
                self.neogeo_manager_note =
                    Some("Created and inserted a new blank memory card.".into());
            }
            ManagerAction::InsertCard(id) => {
                let mut store = Store::new(crate::launch::neogeo::FsFiles::new(dir));
                let (sealed, expected_head) = store
                    .load_card(CardId(id))
                    .map_or((None, 0), |(bytes, head, _)| (bytes, head));
                let wp = sealed
                    .as_deref()
                    .and_then(|bytes| top_session::neogeo_persist::CardBody::open(bytes).ok())
                    .is_some_and(|(body, _)| body.write_protected);
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::InsertCard {
                        id,
                        sealed,
                        expected_head,
                        write_protected: wp,
                    }));
                self.neogeo_manager_note = Some("Inserted memory card.".into());
            }
            ManagerAction::EjectCard => {
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::EjectCard));
                self.neogeo_manager_note = Some("Ejected memory card.".into());
            }
            ManagerAction::SetWriteProtect(wp) => {
                let _ = game.core.send(Command::NeoGeoCabinet(
                    NeoGeoCabinetAction::SetCardWriteProtect(wp),
                ));
                self.neogeo_manager_note = Some(if wp {
                    "Memory card write-protect enabled.".into()
                } else {
                    "Memory card write-protect disabled.".into()
                });
            }
            ManagerAction::ExportCard => {
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::ExportCard));
                self.neogeo_manager_note =
                    Some("Requested memory card export (2,048 bytes).".into());
            }
            ManagerAction::BiosMigration(_) => {
                self.neogeo_manager_note =
                    Some("BIOS-change policy will apply the next time the cabinet starts.".into());
            }
            ManagerAction::Coin3 => {
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin3));
            }
            ManagerAction::Coin4 => {
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin4));
            }
            ManagerAction::NextGame => {
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::NextGame));
            }
            ManagerAction::PrevGame => {
                let _ = game
                    .core
                    .send(Command::NeoGeoCabinet(NeoGeoCabinetAction::PrevGame));
            }
            ManagerAction::SaveAndLaunchCabinet(_)
            | ManagerAction::LaunchCabinet(_)
            | ManagerAction::DeleteCabinet(_) => {}
        }
    }
}

/// The waiting dialog can open settings, retry a refused disc, or recover a
/// missing file (UX-A5: Locate file…, Remove from library).
fn show_dialog(
    ui: &top_ui::Ui,
    dialog: &mut Option<Dialog>,
    settings: &mut SettingsWindow,
) -> Option<DialogOutcome> {
    let shown = dialog.as_ref()?;
    // Worded on every pass in the interface language (UX-B3); the detail
    // stays as the program reported it.
    let (title, lines) = shown.text();
    let missing = shown.missing_file.as_ref();
    let locate = missing.map(|_| crate::load_error::MissingFileAction::Locate.label());
    let remove = missing
        .filter(|missing| missing.in_library)
        .map(|_| crate::load_error::MissingFileAction::Remove.label());
    let mega_cd = shown
        .mega_cd_retry
        .as_ref()
        .map(|_| top_i18n::t!("error-action-start-mega-cd"));
    let find_disc = shown
        .find_disc
        .as_ref()
        .map(|_| top_i18n::t!("md-find-disc"));
    let secondary = mega_cd
        .clone()
        .filter(|_| shown.cartridge_action.is_some())
        .or(remove)
        .or_else(|| {
            let without = shown.attached.is_some() || shown.without_save.is_some();
            without.then(|| top_i18n::t!("error-action-start-without"))
        });
    let action = shown
        .cartridge_action
        .as_ref()
        .map(|(_, _, choice)| choice.label())
        .or(mega_cd)
        .or(find_disc)
        .or(locate)
        .or_else(|| {
            let attached = shown.attached.as_ref().filter(|attached| attached.choose);
            attached.map(|_| top_i18n::t!("error-action-choose-attached"))
        })
        .or_else(|| {
            shown
                .card_for_state
                .map(super::memory_cards::CardForState::label)
        });
    let answer = notice::ask(
        ui,
        &Message {
            title: &title,
            lines: &lines,
            detail: shown.detail.as_deref(),
            secondary: secondary.as_deref(),
            dismiss: None,
            action: action.as_deref(),
        },
    );
    match answer {
        Answer::Open => {}
        Answer::Secondary(_) => {
            let dialog = dialog.take()?;
            return dialog
                .mega_cd_retry
                .map(DialogOutcome::MegaCdRetry)
                .or_else(|| {
                    dialog
                        .missing_file
                        .map(|missing| DialogOutcome::RemoveFromLibrary(missing.source))
                })
                .or_else(|| dialog.attached.map(DialogOutcome::StartWithoutAttached))
                .or_else(|| dialog.without_save.map(DialogOutcome::StartWithoutSave));
        }
        Answer::Done => *dialog = None,
        Answer::Action(opener) => {
            let dialog = dialog.take()?;
            if let Some((key, title, choice)) = dialog.cartridge_action {
                match choice {
                    CartridgeChoice::Board => settings.open_cartridge(&opener, key, title),
                    CartridgeChoice::System => settings.open_cartridge_system(&opener, key, title),
                    CartridgeChoice::Bios(system) => settings.open_bios_for(&opener, system),
                }
            } else {
                return dialog
                    .mega_cd_retry
                    .map(DialogOutcome::MegaCdRetry)
                    .or_else(|| dialog.find_disc.map(DialogOutcome::FindDisc))
                    .or_else(|| {
                        dialog
                            .missing_file
                            .map(|missing| DialogOutcome::LocateFile(missing.source))
                    })
                    .or_else(|| dialog.attached.map(DialogOutcome::ChooseAttached))
                    .or_else(|| dialog.card_for_state.map(DialogOutcome::CardForState));
            }
        }
    }
    None
}

/// The systems a disc can be started as when it does not name one. Every disc
/// family that starts from here is in both lists: the older ones first, then
/// the later ones. `DiscDecl` takes the place of these lists (ADR-0064 §6.3,
/// rule 4 and step 9).
fn offered_disc_families(
    identification: top_content::DiscIdentification,
) -> Vec<top_content::DiscFamily> {
    use top_content::{DiscFamily, DiscIdentification};
    match identification {
        DiscIdentification::Ambiguous { candidates } => candidates.as_slice().to_vec(),
        DiscIdentification::AudioOnly => vec![
            DiscFamily::NeoGeoCd,
            DiscFamily::Sega,
            DiscFamily::Tdo,
            DiscFamily::PcFx,
            DiscFamily::JaguarCd,
            DiscFamily::PceCd,
            DiscFamily::PlayStation,
            DiscFamily::Dreamcast,
            DiscFamily::Saturn,
        ],
        _ => vec![
            DiscFamily::NeoGeoCd,
            DiscFamily::Sega,
            DiscFamily::Tdo,
            DiscFamily::PceCd,
            DiscFamily::PcFx,
            DiscFamily::JaguarCd,
            DiscFamily::PlayStation,
            DiscFamily::Dreamcast,
            DiscFamily::Saturn,
        ],
    }
}

#[allow(clippy::option_option)] // Waiting, cancelled or chosen.
fn select_disc_family(
    ui: &top_ui::Ui,
    source: &top_content::Source,
    choice: &crate::launch::ngcd::Candidate,
    problem: &crate::load_error::Problem,
) -> Option<Option<top_content::DiscFamily>> {
    use top_content::DiscFamily;
    let families = offered_disc_families(choice.probe.evidence.identification);
    let title = top_i18n::t!("dialog-choose-system-title", title = source.title());
    let body = problem.message();
    let detail = (!problem.detail.is_empty()).then_some(problem.detail.as_str());
    if let [DiscFamily::Sega, DiscFamily::NeoGeoCd] = families.as_slice() {
        let cancel = top_i18n::t!("dialog-cancel");
        return match notice::ask(
            ui,
            &Message {
                title: &title,
                lines: &[body],
                detail,
                action: Some(DiscFamily::NeoGeoCd.label()),
                secondary: Some(DiscFamily::Sega.label()),
                dismiss: Some(&cancel),
            },
        ) {
            Answer::Open => None,
            Answer::Done => Some(None),
            Answer::Action(_) => Some(Some(DiscFamily::NeoGeoCd)),
            Answer::Secondary(_) => Some(Some(DiscFamily::Sega)),
        };
    }
    let labels = families
        .iter()
        .map(|family| family.label().to_owned())
        .collect::<Vec<_>>();
    notice::choose_from_list(ui, "choose disc family", &title, &body, detail, &labels)
        .map(|answer| answer.and_then(|index| families.get(index).copied()))
}

#[cfg(test)]
mod side_tests {
    use super::*;
    use top_runtime::{Balance, bench::BenchState};
    use top_ui::shell::AudioState;

    fn band(sound: &SideSound, screen: Screen) -> AudioBand {
        let read = top_runtime::Status::default();
        let status = ShellStatus {
            audio: Some(shell_audio(&read)),
            ..ShellStatus::default()
        };
        let AudioState { band, .. } = sound.side(screen, status, &read).status.audio.unwrap();
        band
    }

    /// Unlocked, the active screen is heard. Locked, the slider says who is.
    #[test]
    fn each_side_says_whether_it_is_heard() {
        use AudioBand::{Dynamic, Muted, OtherScreen};
        let bands = |sound: &SideSound| Screen::BOTH.map(|screen| band(sound, screen));
        let mut sound = SideSound {
            active: Screen::Two,
            owners: [true, true],
            bench: None,
        };
        assert_eq!(bands(&sound), [OtherScreen, Dynamic]);
        sound.owners = [false, true];
        assert_eq!(bands(&sound), [Muted, Dynamic]);

        // One output plays both, whichever game holds it.
        sound.owners = [true, false];
        for (percent, expected) in [
            (-100, [Dynamic, OtherScreen]),
            (-99, [Dynamic, Dynamic]),
            (0, [Dynamic, Dynamic]),
            (100, [OtherScreen, Dynamic]),
        ] {
            sound.bench = Some(BenchState {
                balance: Balance::new(percent),
                ..BenchState::default()
            });
            assert_eq!(bands(&sound), expected, "{percent}");
        }
        sound.owners = [false, false];
        assert_eq!(bands(&sound), [Muted, Muted]);
    }
}

#[cfg(test)]
mod disc_choice_tests {
    use top_content::{DiscCandidates, DiscIdentification};

    use super::offered_disc_families;

    #[test]
    fn a_disc_without_a_system_is_offered_every_one_that_starts() {
        for unknown in [
            DiscIdentification::Unidentified,
            DiscIdentification::AudioOnly,
        ] {
            let offered = offered_disc_families(unknown);
            for family in &DiscCandidates::all() {
                let times = offered.iter().filter(|&&other| other == family).count();
                assert_eq!(times, usize::from(!family.is_import_only()), "{family:?}");
            }
        }
    }
}
