// SPDX-License-Identifier: MPL-2.0
mod a5200;
mod a8;
mod achievements;
mod after_first_frame;
#[cfg(test)]
pub(crate) use after_first_frame::tests::{CLOUD_FOLDER, use_test_cloud};
mod attached;
mod audio;
mod bram;
mod cheats;
mod compare;
#[cfg(all(test, unix))]
mod config_edits;
mod console_memory;
pub(crate) mod console_window;
mod continue_flow;
mod controls;
mod data_folders;
mod declared_controls;
mod detached_saves;
mod diagnostics;
mod disc;
mod ereader;
mod events;
#[cfg(test)]
mod family_tables_tests;
mod fonts;
mod game_clock;
mod game_runtime;
mod game_switch;
pub(crate) mod gb_camera;
mod gb_pair;
mod gba_link;
mod gba_sensors;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod gl;
mod guest;
mod gun;
mod hack_browser;
mod input_latency;
mod input_profiles;
mod input_profiles_pads;
mod jag_saves;
mod layout;
mod leaving;
mod library_data;
mod library_details;
mod library_media;
mod library_meta;
#[cfg(test)]
mod library_scan_tests;
mod library_view;
mod libretro;
mod living_room;
mod loading;
mod locked;
mod lynx_link;
mod mdplus;
mod memory_cards;
mod movies;
mod music;
mod names;
mod nav_sounds;
mod patch_file;
mod patched_rom;
mod pce_saves;
mod performance;
mod playback;
mod presentation;
mod pro;
mod profiles;
mod recent_saves;
mod redraw;
mod rumble;
mod screen_overlay;
mod screenshots;
mod seat_window;
mod session_flow;
mod settings_ui;
mod shutdown;
mod slots;
mod slowdown;
mod soundtrack;
mod speed_line;
mod starting;
mod starting_two;
mod tdo_nvram;
mod variants;
mod vdp;
mod visual;
mod watches;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod window_icon;
mod xband;

#[cfg(test)]
use std::path::Path;

use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

use top_activity::{Area, Heart, Level, Step, activity, step};
use top_gfx::{GfxBackend, Vsync};
use top_gfx_sdl::SdlBackend;
use top_host_api::{Ratio, StopReason};
use top_platform_sdl::{
    AudioSubsystem, SdlAudio, SdlInput, SdlPlatform, Window, choose_rom, create_canvas,
    create_window, is_fullscreen, recover_renderer, ui_input,
};
use top_runtime::{
    AudioConfig, Clock, MonotonicClock,
    config::ConfigFile,
    input::{self, Control},
};
use top_ui::{
    UiBridge, UiFrame,
    debugger::{self, Debugger, View, ViewRequest},
    game_list::{GameId, LibraryView},
    settings::{CartridgePage, DataFolder, SettingsChange, SettingsWindow},
    shell::{Audience, SLOT_COUNT, Shell, ShellCommand, SlotNumber},
};

use crate::{
    folders::Folders,
    launch,
    library::{self, Scanner},
    presenter::Presenter,
    shading::DesktopOptions,
};

use self::data_folders::config_directory;
pub(crate) use self::data_folders::{cache_directory, config_parent};
pub(crate) use self::guest::{GUEST_DIAGNOSTICS_KEY, card as guest_card, option as guest_option};

type FileChoice = io::Result<Option<PathBuf>>;
type VdpExportChoice = (top_ui::vdp::Export, FileChoice);
type LocationChoice = (DataFolder, FileChoice);
type FolderChoice = io::Result<Vec<PathBuf>>;

/// A dialog that waits for the player: warnings, or why a game did not start.
struct Dialog {
    /// The title and lines in `en-US`, as made. A launch failure is worded
    /// again on every pass from [`Dialog::failure`] instead ([`Dialog::text`]).
    title: String,
    lines: Vec<String>,
    /// The technical detail, verbatim in every language: Copy and the log
    /// carry it as the program reported it.
    detail: Option<String>,
    /// Why a game did not start, kept typed (UX-B3).
    failure: Option<LaunchFailure>,
    /// The refused game and the choice that can help it start.
    cartridge_action: Option<(String, String, CartridgeChoice)>,
    mega_cd_retry: Option<top_content::Source>,
    /// The cartridge whose paired Mega CD disc is gone: the dialog offers to
    /// search the library for the disc.
    find_disc: Option<top_content::Source>,
    /// A file that is gone (UX-A5): the dialog offers Locate file… and,
    /// for an entry the library lists, Remove from library.
    missing_file: Option<MissingFile>,
    /// The game needs media the player attached to it: the dialog offers to
    /// choose the file and to start without it (ADR-0066 rule B7).
    attached: Option<attached::Action>,
    /// The save file does not fit: the dialog offers to start without it
    /// (ADR-0070 B4).
    without_save: Option<WithoutSave>,
    /// A state needs another memory card: the dialog offers to change it and to
    /// load the state (ADR-0070 T3).
    card_for_state: Option<memory_cards::CardForState>,
}

/// A start that waits for the player to leave its save file out.
struct WithoutSave {
    staged: Box<crate::launch::Staged>,
    opened_whole: Option<PathBuf>,
}

/// Why a game did not start, as the launch-failure dialog words it in the
/// interface language on every pass, so a language switch reaches it.
struct LaunchFailure {
    /// The game's title, or `None` when the library entry names none.
    game: Option<String>,
    problem: crate::load_error::Problem,
    /// The dialog offers to start the disc as Mega CD.
    mega_cd_note: bool,
}

impl LaunchFailure {
    /// The dialog's title and lines in the interface language bound for
    /// this pass.
    fn text(&self) -> (String, Vec<String>) {
        let title = match &self.game {
            Some(game) => top_i18n::t!("error-launch-title", game = game.as_str()),
            None => top_i18n::t!("error-launch-title-unknown"),
        };
        let mut lines = vec![self.problem.message()];
        if self.mega_cd_note {
            lines.push(top_i18n::t!("error-mega-cd-retry-note"));
        }
        (title, lines)
    }
}

/// The missing file of a launch-failure dialog.
struct MissingFile {
    source: top_content::Source,
    /// Listed by the library or by Recently played, so it can be removed.
    in_library: bool,
}

/// What the player chose in the launch-failure dialog, for the desktop to do
/// after the pass.
enum DialogOutcome {
    MegaCdRetry(top_content::Source),
    /// Search the library for this cartridge's moved Mega CD disc.
    FindDisc(top_content::Source),
    /// Pick where the missing file is now and open it from there.
    LocateFile(top_content::Source),
    /// Drop the missing file's entry from the library.
    RemoveFromLibrary(top_content::Source),
    /// Choose the file of an attached medium, then start.
    ChooseAttached(attached::Action),
    /// Empty the slots, then start.
    StartWithoutAttached(attached::Action),
    /// Leave the save file as it is and start.
    StartWithoutSave(WithoutSave),
    /// Change a memory card, then load the state.
    CardForState(memory_cards::CardForState),
}

#[derive(Clone, Copy)]
enum CartridgeChoice {
    Board,
    System,
    Bios(top_ui::game_list::System),
}

impl CartridgeChoice {
    /// The dialog button, in the interface language.
    fn label(self) -> String {
        match self {
            Self::Board => top_i18n::t!("error-action-choose-board"),
            Self::System => top_i18n::t!("error-action-choose-system"),
            Self::Bios(_) => top_i18n::t!("error-action-open-bios"),
        }
    }
}

impl Dialog {
    fn plain(title: &str, lines: Vec<String>) -> Self {
        Self {
            title: title.into(),
            lines,
            detail: None,
            failure: None,
            cartridge_action: None,
            mega_cd_retry: None,
            find_disc: None,
            missing_file: None,
            attached: None,
            without_save: None,
            card_for_state: None,
        }
    }

    /// A launch failure: the `en-US` title and lines for tests and logs,
    /// and the typed failure the dialog words on every pass.
    fn launch_failure(failure: LaunchFailure) -> Self {
        let (title, lines) =
            top_i18n::with_locale(&top_i18n::LocaleSnapshot::source(), || failure.text());
        Self {
            title,
            lines,
            detail: Some(failure.problem.detail.clone()),
            failure: Some(failure),
            cartridge_action: None,
            mega_cd_retry: None,
            find_disc: None,
            missing_file: None,
            attached: None,
            without_save: None,
            card_for_state: None,
        }
    }

    /// The title and lines to draw this pass: a launch failure in the
    /// interface language, any other dialog as it was made. Lines added
    /// after a failure's own (configuration warnings) follow as they are.
    fn text(&self) -> (String, Vec<String>) {
        match &self.failure {
            Some(failure) => {
                let (title, mut lines) = failure.text();
                let own = lines.len();
                lines.extend(self.lines.iter().skip(own).cloned());
                (title, lines)
            }
            None => (self.title.clone(), self.lines.clone()),
        }
    }
}

/// Write a line to stderr, best effort: neither the desktop's way out nor a
/// shader build may unwind because stderr is closed or full (review of reference 337).
pub(crate) fn say(message: &str) {
    crate::diagnostic_log::console(format_args!("topemu: {message}"));
}

pub(crate) fn run(launch: crate::DesktopArgs) -> io::Result<()> {
    run_desktop(launch, None)
}

pub(crate) fn run_jaguar(launch: launch::jag::Args) -> io::Result<()> {
    run_desktop(crate::DesktopArgs::default(), Some(launch))
}

#[allow(clippy::too_many_lines)] // Startup and the corresponding desktop shutdown.
fn run_desktop(launch: crate::DesktopArgs, jaguar: Option<launch::jag::Args>) -> io::Result<()> {
    crate::diagnostic_log::runtime_console();
    // The last one is inside the first. The first picture ends them.
    let mut opening = vec![
        step!(Start, "Open TopEmu"),
        step!(Start, "Find the folder of the settings"),
    ];
    let mut next = |name| {
        if let Some(step) = opening.last_mut() {
            step.next(name);
        }
    };
    let legacy = config_directory()?;
    next("Open the data folder and read the settings");
    let (folders, config, mut warnings) = crate::folders::startup(legacy)?;
    let machine = cache_directory().ok();
    let folders = folders.with_cache(machine.clone());
    warnings.extend(profiles::warnings(&config));
    let (hotkeys, unreadable) = library::load_hotkeys(&config.settings.hotkeys);
    warnings.extend(unreadable);

    next("Start SDL");
    let sdl = top_platform_sdl::init()?;
    let video = sdl.video().map_err(io::Error::other)?;
    next("Open the main window");
    // The window as without shaders: SDL's `opengl` renderer makes it an
    // OpenGL window where it can, and a preset needs nothing more (Q88).
    let window = create_window(&video, env!("TOP_APP_VERSION"), [1152, 720], false)?;
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let window = window_icon::set(window);
    #[cfg(target_os = "linux")]
    let accessibility = top_platform_sdl::AtSpi::default();
    #[cfg(not(target_os = "linux"))]
    let accessibility = top_platform_sdl::NoAccessibility;
    next("Start the input devices");
    let mut platform = SdlPlatform::new(&sdl, accessibility)?;
    next("Create the renderer");
    let mut backend = SdlBackend::default();
    backend.attach_window(create_canvas(&window, None)?);
    next("Start the audio system");
    // The Audio page's driver (UX-A9). If it does not start, SDL's
    // automatic choice does, and the player is told.
    let chosen_driver = config.settings.audio_driver.clone();
    top_platform_sdl::prefer_audio_driver(&chosen_driver);
    let mut driver_fallback = false;
    let audio_subsystem = sdl.audio().or_else(|error| {
        if chosen_driver.is_empty() {
            return Err(error);
        }
        warnings.push(top_i18n::t!(
            "shell-audio-driver-failed",
            driver = chosen_driver.clone(),
            error = error.to_string()
        ));
        driver_fallback = true;
        top_platform_sdl::prefer_audio_driver("");
        sdl.audio()
    });
    next("Load the desktop");
    let mut app = Desktop::assemble(
        config,
        folders,
        backend,
        audio_subsystem.map_err(|error| error.to_string()),
        platform.input_provider(),
    );
    if driver_fallback {
        let mut wanted = audio::Wanted::from_config(&app.config.settings);
        wanted.driver.clear();
        app.audio.configure(wanted);
    }
    let waker: std::sync::Arc<dyn Fn() + Send + Sync> =
        std::sync::Arc::new(top_platform_sdl::repaint_waker(&sdl)?);
    app.library_data.repaint = Some(std::sync::Arc::clone(&waker));
    app.library.set_wake(std::sync::Arc::clone(&waker));
    app.frame_wake = Some(waker);
    app.reads.identities = machine.map(|folder| folder.join("firmware.json"));
    app.gdb = launch.gdb;
    app.shell.hotkeys = hotkeys;
    next("Look for fonts of other scripts");
    app.set_system_fonts();
    next("Prepare the first picture");
    // `--living-room` or "Start in living room" (UX-D5): full screen from
    // the first pass.
    if living_room::starts_in_living_room(launch.living_room, &app.config.settings) {
        // Leaving restores the window as it opened, not windowed.
        app.tv_window.seen(is_fullscreen(&window));
        app.enter_living_room();
        app.apply_window_request(&window);
    }
    if let Some(args) = jaguar {
        match args.stage(&app.folders, &app.config.settings) {
            Ok(staged) => app.switch(staged, None, None)?,
            Err(error) => app.report(error),
        }
    } else if let Some(core_path) = launch.core {
        app.request_open_libretro(core_path, launch.rom.map(top_content::Source::file), None);
    } else if let Some(path) = launch.rom {
        app.request_open(&path);
    }
    if !warnings.is_empty() {
        if let Some(dialog) = &mut app.dialog {
            dialog.lines.extend(warnings);
        } else {
            app.dialog = Some(Dialog::plain("Desktop data", warnings));
        }
    }

    // One way out, for returns, errors and panics alike (`shutdown`).
    let leave = shutdown::shut_down(&mut app, |app| {
        let result = event_loop(&sdl, &window, app, &mut platform, &mut opening);
        if let Err(error) = &result {
            app.diagnostic_as(
                Level::Error,
                Area::App,
                format_args!("Desktop event loop failed: {error}"),
            );
        }
        result
    });
    // Shutdown flushed the configuration; dropping closes its I/O worker.
    drop(app);
    match leave {
        shutdown::Leave::Return(result) => result,
        shutdown::Leave::Resume(panic) => std::panic::resume_unwind(panic),
        shutdown::Leave::Exit { code, messages } => shutdown::leave_now(code, &messages),
    }
}

impl shutdown::Shutdown for Desktop {
    fn close(&mut self) -> io::Result<()> {
        // Flush any debounced edits and wait for older snapshots before writing
        // the final one.
        let mut step = step!(App, "Close TopEmu: save the settings");
        let config = self.config.save();
        step.next("Close TopEmu: close the music and the other screens");
        let recovery = self.flush_music_shutdown().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Could not write music recovery copy. {error}"),
            )
        });
        self.close_music_scene();
        let compare = self.leave_compare();
        let gb_pair = self.gb_pair.stop();
        let lynx_link = self.lynx_link.stop();
        let gba_link = self.gba_link.stop();
        step.next("Close TopEmu: close the audio output");
        self.audio.shutdown();
        step.next("Close TopEmu: close the game");
        let close = Desktop::close(self);
        step.next("Close TopEmu: write the library");
        self.keep_early_records();
        self.bios.save_identities();
        let library_meta = self.library_meta.flush();
        self.library_data.finish_hashes();
        step.next("Close TopEmu: finish the recording");
        let recording = self
            .recording
            .take()
            .map_or(Ok(()), |r| r.finish().map(|_| ()));
        shutdown::combine_results([
            config,
            recovery,
            compare,
            gb_pair,
            lynx_link,
            gba_link,
            close,
            recording,
            library_meta,
        ])
    }
    fn settle_builds(&mut self, limit: Duration) -> bool {
        self.finish_shader_builds(limit)
    }
    fn keep_builds(&mut self) {
        self.keep_shader_builds();
    }
    fn release_window(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.gl = None;
        }
        self.presenter.backend.retire_surface();
    }
}

#[allow(clippy::too_many_lines)] // Keep each main-loop pump, UI pass and present in order.
fn event_loop(
    sdl: &top_platform_sdl::Sdl,
    window: &Window,
    app: &mut Desktop,
    platform: &mut SdlPlatform<impl top_platform_sdl::AccessibilityAdapter>,
    opening: &mut Vec<Step>,
) -> io::Result<()> {
    let mut editor: Option<music::EditorWindow> = None;
    let mut redraw = Instant::now();
    let mut previous_input = None;
    let mut previous_mouse_capture = false;
    let mut previous_overlay = false;
    let mut window_title = String::from(env!("TOP_APP_VERSION"));
    let mut redraw_state = redraw::RedrawCoalescer::new();
    redraw_state.request_immediate();
    let mut ui_events = Vec::new();
    let heart = Heart::default();
    loop {
        heart.beat();
        let captures_keys = app.ui_owns_input();
        platform.set_pad_navigation(
            !app.gb_pair.running()
                && !app.lynx_link.running()
                && !app.gba_link.running()
                && app.pad_drives_ui()
                && !app.typing_active(),
        );
        // The quick menu opening or closing returns every pad to neutral
        // (ADR-0024 §5.1).
        let overlay = app.session.quick_menu_open();
        if overlay != previous_overlay {
            previous_overlay = overlay;
            platform.set_pad_overlay(overlay);
        }
        platform.set_typing(app.typing_target());
        platform.set_mouse_enabled(
            window,
            app.relative_mouse() && !captures_keys && window.has_input_focus(),
        );
        platform.set_mouse_start(app.mega_mouse_start_available());
        if let Some(capture) = app.mouse_capture_request
            && (!capture || !captures_keys)
        {
            app.mouse_capture_request = None;
            platform.set_mouse_capture(window, capture);
        }
        let pump_span = app.load_trace.repeated("event_pump");
        if std::mem::take(&mut app.music.requested) {
            if let Some(tool) = &mut editor {
                tool.raise();
            } else {
                match music::EditorWindow::new(sdl, window, platform) {
                    Ok(tool) => {
                        editor = Some(tool);
                        app.open_music();
                    }
                    Err(error) => app.report(error),
                }
            }
        }
        let mut seat_windows = app.lynx_link.window_ids();
        seat_windows.extend(app.gba_link.window_ids());
        platform.set_aux_windows(&seat_windows);
        let trace_input = app.recording.is_some()
            || app
                .game
                .as_ref()
                .is_some_and(|game| game.core.diagnostic_log.is_some());
        platform.set_clock(trace_input.then(|| app.clock.clone()));
        let (batch, music_events) = platform.pump_with_tool(
            window,
            &app.bridge,
            app.game.as_ref().map(|game| &game.core.runtime),
            captures_keys,
            editor.as_mut().map(music::EditorWindow::target),
        );
        drop(pump_span);
        // The core latches as soon as this arrives, so it follows the pump
        // that published the input of the last swap, and precedes every way
        // out of the pass.
        app.release_present(&batch.ui);
        // Pump, including the runtime drain, precedes every skip, resize,
        // paused repaint and drawable frame. The core counts any wait for it.
        debug_assert_eq!(
            app.game
                .as_ref()
                .map_or(0, |game| game.core.runtime.events().stalls()),
            0,
            "the core waited for an undrained event queue"
        );
        if previous_mouse_capture != batch.mouse_captured {
            redraw_state.request_immediate();
        }
        previous_mouse_capture = batch.mouse_captured;
        app.shell
            .set_mouse_capture(app.relative_mouse().then_some(batch.mouse_captured));
        if batch.quit {
            if app.music_can_close() {
                break;
            }
            redraw_state.request_immediate();
        }
        if batch.typing_exited {
            app.set_typing(None);
            if !captures_keys {
                app.shell.show_typing_menu();
            }
            redraw_state.request_immediate();
        }
        let mut immediate = false;
        if app.settings_window.is_open() || app.living_room_controls() {
            // Hot-plug reaches the player cards at once; nothing restarts.
            immediate |= app.set_connected_pads(platform.connected_pads());
        }
        immediate |= app.take_capture(&batch.pressed);
        immediate |= app.poll_audio(&batch.audio_removed);
        immediate |= app.soundtrack_media_keys(&batch.ui);
        if immediate
            || !batch.runtime.is_empty()
            || !batch.errors.is_empty()
            || !batch.render.is_empty()
        {
            redraw_state.request_immediate();
        }
        redraw_state.push_ui_events(&mut ui_events, batch.ui);
        for error in batch.errors {
            app.report(error);
        }
        for event in batch.runtime {
            app.event(event);
        }
        app.sync_rumble(platform, window.has_input_focus());
        app.sync_gba_sensors(platform, window);
        for event in batch.render {
            if app.gl_active() {
                // SDL's renderer events; the window has no canvas now.
                continue;
            }
            app.set_refresh(None)?;
            let _resize = app.load_trace.step("window_renderer_recovery");
            let recovered = recover_renderer(window, &mut app.presenter.backend, event, None);
            app.diagnostic_as(
                Level::Warn,
                Area::Video,
                format_args!("SDL renderer event {event:?}: {recovered:?}"),
            );
            recovered?;
        }
        let files = batch.dropped_files;
        let mut choice_dirty = app.poll_choices();
        choice_dirty |= app.gb_pair.pump(window);
        choice_dirty |= app.pump_a5200(window);
        choice_dirty |= app.pump_screen_overlay(window);
        choice_dirty |= app.lynx_link.pump(
            window,
            &batch.closed_windows,
            &batch.aux_render,
            batch.focused_window,
        );
        choice_dirty |= app.gba_link.pump(
            window,
            &batch.closed_windows,
            &batch.aux_render,
            batch.focused_window,
        );
        if choice_dirty {
            redraw_state.request_immediate();
        }
        if let Some(tool) = &mut editor {
            if let Err(error) = tool.frame(app, music_events) {
                app.report(error);
                if app.music_can_close() {
                    app.close_music_scene();
                    if let Err(error) = app.leave_editor_audio() {
                        app.report(error);
                    }
                }
            }
            if !app.music.active {
                editor = None;
                redraw_state.request_immediate();
            }
        }
        if let Some(path) = files
            .first()
            .filter(|_| !app.gb_pair.open && !app.lynx_link.open && !app.gba_link.open)
        {
            app.request_open(path);
            // The new runtime did not exist during this iteration's pump.
            redraw_state.request_immediate();
            redraw = Instant::now();
            ui_events.clear();
            continue;
        }
        let input = ui_input(window, app.clock.now().as_secs_f64());
        let fullscreen = is_fullscreen(window);
        let drawable = !input.size.contains(&0) && !window.is_minimized();
        if let Err(error) = app.poll_playback(input.focused && drawable) {
            app.report(error);
        }
        let visible = drawable && top_platform_sdl::is_visible(window);
        if let Err(error) = app.sync_suggestions(input.focused, visible) {
            app.report(error);
        }
        let (changed, ticket) = app.refresh_game();
        if !drawable {
            app.presenter.field_timing = None;
            app.presenter.field_input = None;
        }
        let changed = app.refresh_compare() || changed;
        if app.sync_display(window)? {
            redraw_state.request_immediate();
        }
        let title = app
            .game
            .as_ref()
            .filter(|game| game.is_tdo() && !game.no_disc)
            .map_or(env!("TOP_APP_VERSION"), |game| game.title.as_str());
        if title != window_title {
            let _ = window.set_title(title);
            title.clone_into(&mut window_title);
        }
        app.sync_window_orientation(window, fullscreen);
        app.select_pacing(window, drawable)?;
        let (synced, awaiting_field) = app.vsync_state();
        let identity = (input.size, input.scale, input.focused, fullscreen);
        let before = previous_input.replace(identity);
        if before != Some(identity) || changed {
            redraw_state.request_immediate();
        }
        // A window that is being resized has a new size in every pass.
        if before.is_none_or(|(_, scale, focused, full)| {
            (scale, focused, full) != (input.scale, input.focused, fullscreen)
        }) {
            activity!(
                Debug,
                Video,
                "Window: {} x {} pixels, scale {}, {}, {}",
                input.size[0],
                input.size[1],
                input.scale,
                if input.focused { "in front" } else { "behind" },
                if fullscreen {
                    "full screen"
                } else {
                    "windowed"
                },
            );
        }
        let now = app.clock.now();
        let now_instant = Instant::now();
        let deadline_due = now_instant >= redraw;
        let should_paint =
            redraw_state.should_paint(now, synced, awaiting_field, ticket.is_some(), deadline_due);
        let painted = drawable && should_paint;
        if painted {
            redraw_state.mark_painted(now);
            let (output, settings, recovered) = app.measure_paint(|app| {
                let layout_span = app.presenter.load_trace.repeated("ui_layout");
                let (mut frame, output, settings) =
                    app.layout(input, fullscreen, std::mem::take(&mut ui_events));
                drop(layout_span);
                app.laid_out = true;
                app.presenter.compare_active = app.compare.is_some();
                app.presenter.compare_rect = output.compare_rect.filter(|_| app.compare.is_some());
                redraw = Instant::now()
                    .checked_add(frame.repaint_after)
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(60));
                app.apply_frame(platform, window, &mut frame);
                let vsync = if synced { Vsync::On } else { Vsync::Off };
                let recovered =
                    app.draw(window, input.size, output.video_rect, frame, vsync, ticket)?;
                Ok::<_, io::Error>((output, settings, recovered))
            })?;
            // The first picture is on the screen: the program is open. A
            // renderer that had to recover has shown none yet.
            while !recovered && let Some(step) = opening.pop() {
                drop(step);
            }
            let needs_redraw = recovered
                || !output.commands.is_empty()
                || output.debug_command.is_some()
                || !settings.is_empty()
                || app.settings_window.has_edits();
            if app.handle(output, settings, window) {
                break;
            }
            let media_changed = app.poll_library_media();
            if needs_redraw || media_changed {
                redraw_state.request_immediate();
                redraw = Instant::now();
            }
        }
        // A window that is hidden from the start paints nothing.
        if painted || !drawable {
            app.read_after_first_frame();
        }
        // The synchronized swap already waited. Wait on SDL events instead of
        // sleeping blindly so OS input and newly posted frames wake at once.
        // A held acknowledgement goes out after the next pump, at once.
        if !app.holds_present() && (!synced || ticket.is_none()) {
            let wait_instant = if painted { Instant::now() } else { now_instant };
            let max_wait = if drawable && !awaiting_field {
                redraw_state.wait_cap(
                    app.clock.now(),
                    synced,
                    redraw.saturating_duration_since(wait_instant),
                )
            } else {
                None
            };
            app.pacing_wait(synced, max_wait, |timeout| platform.wait_event(timeout));
        }
    }
    platform.stop_all_rumble();
    Ok(())
}

#[allow(clippy::struct_excessive_bools)] // Independent launch, refresh and capture flags.
struct Running {
    slowdown: slowdown::Suggestions,
    speed_line: speed_line::SpeedLine,
    /// Host settings of the sensors of a Game Boy Advance cartridge.
    gba_sensors: Option<top_runtime::gba_sensors::GbaSensorHost>,
    live_m92: bool,
    diagnostic_run: crate::diagnostic_log::Run,
    diagnostic_media: crate::diagnostic_log::Media,
    diagnostic_sha1: Option<String>,
    /// Cartridge or 3DO Redump data-track SHA-1 for per-game cheats.
    cheat_sha1: Option<String>,
    channelf_ram: Option<std::ops::Range<u32>>,
    no_disc: bool,
    /// It can start again as the machine of a movie.
    replays: bool,
    /// The execution profile that recorded the movie it was started for.
    movie_profile: Option<String>,
    linked: bool,
    patched: Option<std::sync::Arc<Vec<u8>>>,
    enhanced_psg: Option<bool>,
    family: top_content::Family,
    hardware_family: top_content::Family,
    /// A Game Boy cartridge on a GBA, so `L` and `R` reach it.
    gb_on_gba: bool,
    /// The controllers in the jacks of a running Atari 5200, fixed at start.
    a5200: Option<a5200::A5200Running>,
    /// Declared printed-card key names for this running title (ADR-0067 C1, C2).
    key_names: Vec<top_runtime::family::KeyNames>,
    ngcd: bool,
    /// The one keyboard device currently receiving the host keyboard in typing
    /// mode (ADR-0067 §4.2, H5).
    typing: Option<top_host_api::DevicePath>,
    locator: top_content::Locator,
    cd: Option<disc::Mounted>,
    /// The disc beside a cartridge, which the game's own file does not name.
    companion: Option<disc::Attachment>,
    mdplus: Option<mdplus::Mounted>,
    xband: Option<crate::launch::xband::Mounted>,
    palette_notice_seen: bool,
    id: GameId,
    key: String,
    title: String,
    files: crate::folders::GameFiles,
    pcb_path: Option<PathBuf>,
    /// An Atari 7800's locked stores, released before another game takes them.
    a7800_stores: Vec<PathBuf>,
    core: crate::GameRuntime,
    audio_owner: Option<SdlAudio>,
    /// Open while this session takes the controllers (`compare`).
    input_gate: compare::Gate,
    load_trace: crate::load_trace::Trace,
    load_wait: Option<crate::load_trace::Span>,
    slots: [Option<slots::Slot>; SLOT_COUNT],
    pending_ra_save: HashMap<SlotNumber, Receiver<Option<Vec<u8>>>>,
    pending: HashMap<u64, Pending>,
    /// The saves folder of a PC Engine game and the file of each memory its
    /// machine holds, in [`top_ui::shell::PceSave::ALL`] order.
    pce_saves: Option<(PathBuf, [Option<String>; 3])>,
    /// The running GBA cartridge is an e-Reader.
    ereader: bool,
    /// The running GBA cartridge's game code.
    gba_game_id: Option<u32>,
    /// The tag of the newest Pause, Resume or step still on its way to the
    /// core, and whether the game is paused once the core takes it. The
    /// published status only moves when the core admits the command, so a
    /// second Pause/Resume press reads this instead (issue 208).
    pause_intent: Option<(u64, bool)>,
    stop: Option<StopReason>,
    /// A save asked for without a completed picture, written at the next
    /// completed field: within a field while running, or once the game
    /// resumes (UX-A3). Dropped with the game, and by a load.
    queued_save: Option<SlotNumber>,
    /// The last stop was inside a field (a breakpoint or an instruction
    /// step), where the Developer view refuses a save until Advance frame.
    debug_stop: bool,
    view: View,
    fired_hacks: u32,
    reader: Option<Receiver<View>>,
    request: Option<ViewRequest>,
    palette_capture: bool,
    a5200_video_capture: bool,
    a7800_display_list_capture: bool,
    a7800_cpu_bus_capture: bool,
    a7800_memory_capture: bool,
    a7800_dma_budget_capture: bool,
    a7800_guest_capture: bool,
    a7800_symbols_capture: bool,
    a7800_audio_panel: bool,
    jag_device_capture: Option<top_host_api::JagDeviceCapture>,
    jag_bus_timeline_capture: bool,
    /// The command that stops the guest-fault detectors the open page started.
    guest_faults_capture: Option<fn(bool) -> top_host_api::WorkspaceCommand>,
    event_feed: Option<events::Reader>,
    refresh: bool,
    display_rate: Option<Ratio>,
    /// Input latency since the session log's last line about it.
    input_latency: input_latency::Window,
    board: launch::BoardStatus,
    playback: playback::Buttons,
    last_port_two_device: Option<u32>,
    /// The launched ROM's hash and sidecar labels for the diagnostic prompt.
    guest_rom: Option<guest::GuestRom>,
    /// What tells the player's own build from a released game.
    guest_image: guest::GuestImage,
    /// Active hosted libretro core state, when running a third-party core.
    hosted: Option<libretro::HostedCoreState>,
}
impl Running {
    fn lighter_execution(&self) -> bool {
        self.core
            .execution
            .as_ref()
            .is_some_and(|report| report.selected != top_host_api::ExecutionProfile::Exact)
    }

    /// Whether the machine keeps another timeline than Accurate, so that no
    /// movie can hold it. Balanced can have the timeline of Accurate.
    fn other_timeline(&self) -> bool {
        self.core
            .execution
            .as_ref()
            .is_some_and(|report| report.identity != top_host_api::ExecutionIdentity::Exact)
    }

    fn is_tdo(&self) -> bool {
        self.family == top_content::Family::Tdo
    }

    /// Whether the game is paused once every Pause or Resume sent so far has
    /// reached the core: the pending intent, else the published status.
    fn paused(&self) -> bool {
        self.pause_intent
            .map_or_else(|| self.core.runtime.status().paused, |(_, paused)| paused)
    }

    /// Send a command that pauses or resumes the game and remember the state
    /// it leaves until its reply arrives.
    fn send_pause(&mut self, command: top_runtime::Command, paused: bool) -> io::Result<u64> {
        let tag = self.core.send(command)?;
        self.pause_intent = Some((tag, paused));
        Ok(tag)
    }

    fn input_layout(&self) -> top_runtime::input::Layout {
        if self.hosted.is_some() {
            top_runtime::input::Layout::Libretro
        } else if self.ngcd {
            top_runtime::input::Layout::NeoGeoCd
        } else {
            controls::input_layout_or_default(Some(self.hardware_family))
        }
    }

    fn is_pbc(&self) -> bool {
        self.board.source == top_ui::shell::BoardSource::Converter
    }

    fn supports_memory_windows(&self) -> bool {
        self.hosted.is_none()
            && self.family == top_content::Family::MegaDrive
            && self.cd.is_none()
            && !self.ngcd
            && !self.is_pbc()
    }

    fn is_x32cd(&self) -> bool {
        self.cd.as_ref().is_some_and(|disc| disc.x32cd)
    }

    fn has_mars_video(&self) -> bool {
        self.family == top_content::Family::S32x || self.is_x32cd()
    }
}

enum Pending {
    EnableIntegrity,
    ExportBram(PathBuf),
    ExportPcfx(PathBuf, top_session::PcfxSaveStore),
    ExportTdoNvram(PathBuf),
    ExportPceSave(PathBuf),
    ImportPceSave,
    /// What the running console was given for the slot with this place.
    MemoryCard(usize, top_runtime::save_units::Choice),
    MemoryCardImage(usize),
    /// *Keep these saves* for this medium.
    KeepSave(top_host_api::SaveId),
    /// The card that was in the slot before. The answer to the new one counts.
    MemoryCardOut,
    ExportMemoryCard(PathBuf),
    /// What the clocks of the running game show.
    Clocks,
    ClockChange,
    /// Card strips sent to the e-Reader.
    SwipeCard(usize),
    Events,
    Palette(bool),
    Cheats,
    GbaCheats,
    Save(SlotNumber),
    Load(SlotNumber),
    /// Start or end a movie recording.
    Movie,
    /// End a recording, if there is one, before the game closes.
    MovieAtClose,
    Debug(debugger::Command),
}

#[allow(clippy::struct_excessive_bools)] // Independent desktop session/UI flags.
struct Desktop<I = SdlInput> {
    database_online: std::sync::Arc<std::sync::atomic::AtomicBool>,
    hack_browser: Option<hack_browser::Browser>,
    game: Option<Running>,
    gb_pair: gb_pair::LinkDesk,
    lynx_link: lynx_link::LinkDesk,
    gba_link: gba_link::LinkDesk,
    /// The compare view's screen 2, beside `game` (issue #291).
    compare: Option<compare::Compare>,
    compare_picker: Option<Receiver<FileChoice>>,
    /// The bench that the next started games join (`locked`).
    forming: Option<locked::Forming>,
    /// Every session's controller gate (`compare`).
    gates: compare::Gates,
    cheats: cheats::State,
    achievements: achievements::DesktopAchievements,
    libretro: libretro::DesktopLibretro,
    performance: Option<performance::History>,
    recording: Option<top_runtime::performance::recording::Recorder>,
    last_present: Option<Duration>,
    recording_underruns: u64,
    paint_started: Option<Instant>,
    frontend_sleep: Duration,
    recording_conversion: Duration,
    launch_id: u64,
    /// Runs once a switch has queued its hold and before it waits for the
    /// answer, so a test can order the core's work against that point.
    #[cfg(test)]
    after_hold_sent: Option<game_switch::AfterHoldSent>,
    /// Called with screen 2 once both games stand on the bench, before they
    /// are sent their states.
    #[cfg(test)]
    before_rejoin_loads: Option<locked::BeforeRejoinLoads>,
    presenter: Presenter<SdlBackend>,
    bridge: UiBridge,
    shell: Shell,
    /// What is in front of the running game and who owns its pause (UX-A4).
    session: session_flow::SessionFlow,
    mouse_capture_request: Option<bool>,
    debugger: Debugger,
    show_debugger: bool,
    vdp_viewers: top_ui::vdp::Viewers,
    events: top_ui::events::Viewer,
    settings_window: SettingsWindow,
    /// How often a pass built the settings pages.
    #[cfg(test)]
    settings_page_builds: std::cell::Cell<usize>,
    neogeo_manager: top_ui::neogeo_manager::ManagerWindow,
    memory_cards: memory_cards::Cards,
    clocks: game_clock::Clocks,
    neogeo_manager_note: Option<String>,
    controls_layout: input::Layout,
    input_profile: Option<input::Profile>,
    input_profile_port: usize,
    /// Every controller seen while the settings were open, by controller
    /// number, with whether it is plugged in now (UX-A10 player cards).
    known_pads: std::collections::BTreeMap<u8, top_ui::settings::AssignedPad>,
    /// Controls test mode: the controls of the last press.
    controls_lit: Vec<input::Control>,
    /// The same for the sticks and triggers of a declared page.
    controls_moved: Vec<input::edit::HostMove>,
    /// The last capture moved a control away from another row.
    controls_conflict: Option<controls::PendingConflict>,
    /// The Controls page of a system that declares its ports: the peripheral
    /// in place of a port's own device, and the sticks while a row waits.
    declared_choice: Option<declared_controls::Choice>,
    move_watch: Option<input::edit::MoveWatch>,
    /// The open adjustments of a declared control.
    declared_adjust: Option<declared_controls::Adjusting>,
    /// Movie editing for a single game and field history for a locked bench.
    input_roll: top_ui::input_roll::Panel,
    bench_fields: top_ui::input_roll::Fields,
    /// The switches and knobs of the running machine.
    console_panel: top_ui::console_panel::ConsolePanel,
    start_hint: declared_controls::StartHint,
    /// The families that declare their ports and saves.
    families: &'static [(
        top_content::Family,
        &'static dyn top_runtime::family::FamilyRuntime,
    )],
    /// Cached declared key names for one non-running game on the Controls page.
    key_names_cache: std::cell::RefCell<Option<(String, Vec<top_runtime::family::KeyNames>)>>,
    /// The settings window's schema: the session's and the desktop's rows.
    options: DesktopOptions,
    /// The preset in effect (Q88).
    shader: Option<&'static str>,
    /// A preset turned off, and why, until it is chosen again or the shell's
    /// Turn the shader back on (Q88).
    shader_off: Option<(&'static str, String)>,
    /// `VSync` is on in the Video page, but the presenter refused it, so
    /// the timer paces (UX-A9).
    vsync_refused: bool,
    /// The last synchronized picture, acknowledged after the next pump.
    held_present: Option<presentation::HeldPresent>,
    /// Whether the UI has made its first pass, which makes the font atlas.
    laid_out: bool,
    /// The `gl` presenter, which has the window while a preset is in effect.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    gl: Option<gl::GlScreen>,
    /// Preset builds on helper threads, while SDL keeps the window: the one
    /// in effect and any superseded, until each worker ends.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    builds: gl::Builds<gl::Built>,
    config: ConfigFile,
    config_save_after: Option<Duration>,
    bios: crate::bios::Settings,
    tdo_nvram: tdo_nvram::Manager,
    jag_saves: jag_saves::Manager,
    ngcd_card_prep: Option<Receiver<Result<PathBuf, String>>>,
    saved_view: LibraryView,
    folders: Folders,
    location_choice: (Sender<LocationChoice>, Receiver<LocationChoice>),
    pick_location: Option<DataFolder>,
    /// The custom shader preset's file dialog: its answer, and whether to
    /// open it.
    shader_choice: (Sender<FileChoice>, Receiver<FileChoice>),
    pick_shader: bool,
    /// A missing library file the player asked to locate: the picker opens
    /// on the next pass that has the window (UX-A5).
    locate_missing: Option<top_content::Source>,
    /// The missing entry the open game picker replaces once a file is chosen.
    relink_missing: Option<top_content::Source>,
    library: Scanner,
    library_settings: Option<library_view::PendingSettings>,
    library_data: library_data::LibraryData,
    /// The Continue playing shelf's save-thumbnail query (UX-C2).
    continue_playing: recent_saves::ContinuePlaying,
    frame_wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    /// What the first frame does not wait for.
    reads: after_first_frame::Reads<I>,
    /// The folders to scan once the saved library is read. `None`: it is.
    library_waits: Option<Vec<PathBuf>>,
    loading: Option<loading::Load>,
    /// The launch after `loading`: its session is being built.
    starting: Option<starting::Starting>,
    /// A launch that waits for `starting` and `starting_two`.
    queued: Option<starting::Queued>,
    /// `starting` for screen 2.
    starting_two: Option<starting_two::StartingTwo>,
    /// Whether `switch` waits for the session, as most tests want.
    #[cfg(test)]
    start_in_place: bool,
    /// Ceiling for waits on the running game (`hold`, `stop_game`,
    /// `wait_for_screens`, movie stop). `None` waits for the reply with no
    /// limit of its own; tests default to `None` so load cannot trip them.
    #[cfg(test)]
    patience: Option<Duration>,
    /// Hung cores of closed games.
    left: Vec<leaving::Left>,
    /// The file last asked for as a whole, without naming a game inside it.
    /// `switch` takes it; a caller that starts a game some other way clears it.
    opened_whole: Option<PathBuf>,
    load_trace: crate::load_trace::Trace,
    picker_trace: Option<crate::load_trace::Trace>,
    picker_span: Option<crate::load_trace::Span>,
    import: Option<disc::Import>,
    disc_search: Option<disc::search::Search>,
    mdplus_failure: Option<mdplus::Failure>,
    mdplus_prompt: Option<mdplus::Prompt>,
    mdplus_import: Option<mdplus::Import>,
    mdplus_picker: (Sender<mdplus::Choice>, Receiver<mdplus::Choice>),
    mdplus_browse: Option<mdplus::Pick>,
    pro_picker: pro::Picker,
    report_logs: diagnostics::ReportLogs,
    disc_reports: HashMap<top_content::Source, top_ui::game_list::DiscBadge>,
    disc_picker: (Sender<disc::Choice>, Receiver<disc::Choice>),
    /// The Game list page's answer to the last edit.
    folder_note: Option<String>,
    folder_chooser: Sender<FolderChoice>,
    folders_chosen: Receiver<FolderChoice>,
    /// Each game key opened in this session, and its file, so a game's
    /// Cartridge page can read its header.
    known: HashMap<String, top_content::Source>,
    /// The system the library lists a game under, by the key its settings
    /// were opened with.
    listed_systems: HashMap<String, top_ui::game_list::System>,
    /// Mega Drive family games seen in this session, by settings key.
    consoles: HashMap<String, crate::launch::GameConsole>,
    disc_prompt: Option<(
        top_content::Source,
        launch::ngcd::Candidate,
        crate::load_error::Problem,
    )>,
    lynx_geometry_prompt: Option<(
        top_content::Source,
        launch::lynx::GeometryChoice,
        crate::load_error::Problem,
    )>,
    /// The Atari 5200 keypad and calibration screens.
    a5200: a5200::A5200Desk,
    screen_overlay: screen_overlay::ScreenOverlayDesk,
    a5200_scheme_prompt: Option<(
        top_content::Source,
        launch::a5200::SchemeChoice,
        crate::load_error::Problem,
    )>,
    /// An Atari XEGS cartridge waiting for its type.
    a8_type_prompt: Option<(
        top_content::Source,
        launch::a8::TypeChoice,
        crate::load_error::Problem,
    )>,
    nes_board_prompt: Option<(
        top_content::Source,
        launch::nes::BoardChoicePrompt,
        crate::load_error::Problem,
    )>,
    /// A `HuCard` waiting for its bit order, with its game key.
    pce_order_prompt: Option<(top_content::Source, String)>,
    /// An Atari 7800 image waiting for its cartridge layout.
    a7800_board_prompt: Option<(
        top_content::Source,
        launch::a7800::BoardPrompt,
        crate::load_error::Problem,
    )>,
    /// Landscape window size remembered before rotating to portrait `av_info`
    /// (for example Atari Lynx `102×160`), restored when returning to landscape.
    saved_landscape_window: Option<[u32; 2]>,
    /// The Cartridge page of the game whose settings are open, and the
    /// choice it was built for.
    cartridge_sms_board: Option<top_session::SmsBoard>,
    cartridge_page: Option<(String, String, CartridgePage, Option<top_content::Family>)>,
    chooser: Sender<FileChoice>,
    chosen: Receiver<FileChoice>,
    dialog: Option<Dialog>,
    link_prompt: Option<crate::launch::GgInsert>,
    link_picker: Option<(crate::launch::GgInsert, Receiver<FileChoice>)>,
    xband_prompt: Option<xband::Prompt>,
    xband_file_picker: Option<Receiver<FileChoice>>,
    /// The recording being chosen for Game → Open tape.
    tape_picker: Option<Receiver<FileChoice>>,
    recent_xband: HashMap<GameId, top_content::Source>,
    /// The patch being chosen and applied for Tools → Apply patch file.
    patch_file: Option<patch_file::Choice>,
    /// The movie being chosen and read for Tools → Play movie.
    movie_file: Option<movies::Choice>,
    /// The settings key of the game a pack is being chosen for.
    pack_picker: Option<(String, Receiver<FileChoice>)>,
    attach: attached::State,
    /// The patched ROM being written for Tools → Export patched ROM.
    patched_export: Option<patched_rom::Exported>,
    notice: Option<(String, f64)>,
    /// Drawn while no other notice is.
    detached_saves: detached_saves::DetachedSaves,
    screenshot_file: Option<PathBuf>,
    /// The path that the notice offers for the clipboard.
    copy_path: Option<String>,
    vdp_exports: (Sender<VdpExportChoice>, Receiver<VdpExportChoice>),
    jag_export_errors: (Sender<io::Error>, Receiver<io::Error>),
    bram_choices: (Sender<bram::Choice>, Receiver<bram::Choice>),
    pce_save_choices: (Sender<pce_saves::Choice>, Receiver<pce_saves::Choice>),
    card_choices: (Sender<ereader::Choice>, Receiver<ereader::Choice>),
    integer_scaling: bool,
    /// The interface's view (UX-A1). Stored with the presentation
    /// preferences; never read by emulation.
    audience: Audience,
    /// The motion preference resolved against the OS (UX-C0), read once at
    /// start: quiet play's bar appears and leaves at once when reduced.
    motion: top_ui::motion::Motion,
    /// Desktop or living room (UX-D2). The living room draws while no game
    /// is in front.
    presentation: top_ui::living_room::Presentation,
    /// Dates added, favourites and start times (UX-D2).
    library_meta: library_meta::LibraryMeta,
    /// A Continue waiting for its game to run.
    pending_continue: Option<continue_flow::PendingContinue>,
    /// The game the living room last asked to start, for Try again.
    living_room_launch: Option<GameId>,
    /// The window's fullscreen state across the living room (UX-D5).
    tv_window: living_room::TvWindow,
    /// The living room's navigation sounds (UX-D5).
    nav_sounds: nav_sounds::NavSounds,
    audio: audio::DesktopAudio,
    music: music::DesktopMusic,
    soundtrack: soundtrack::Player,
    audio_config: AudioConfig,
    rewind_controller: Option<Control>,
    motors: rumble::Motors,
    input: I,
    gun_presses: gun::PointerState,
    clock: MonotonicClock,
    /// Optional live GDB stub launch parameters (`--gdb [ADDR] [--gdb-read-only]`).
    gdb: Option<crate::GdbLaunch>,
}
fn save_lspc_png(window: &Window, name: &str, bytes: Vec<u8>) -> io::Result<()> {
    save_debug_export(window, name, bytes, "png")
}

fn save_ym2610_vgm(
    window: &Window,
    name: &str,
    bytes: Vec<u8>,
    compressed: bool,
) -> io::Result<()> {
    save_debug_export(window, name, bytes, if compressed { "vgz" } else { "vgm" })
}

fn save_debug_export(window: &Window, name: &str, bytes: Vec<u8>, ext: &str) -> io::Result<()> {
    let suggested = format!("{name}.{ext}");
    top_platform_sdl::choose_export(window, &suggested, ext, move |path| {
        if let Ok(Some(path)) = path {
            let _ = top_runtime::atomic_replace(&path, &bytes);
        }
    })
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// A desktop that has read all it reads at the start.
    #[cfg(test)]
    fn new(
        config: ConfigFile,
        folders: Folders,
        backend: SdlBackend,
        audio: Result<AudioSubsystem, String>,
        input: I,
    ) -> Self {
        let mut app = Self::assemble(config, folders, backend, audio, input);
        app.read_after_first_frame();
        app
    }

    /// A desktop that can draw its first frame. It opens no file of the
    /// player: see [`after_first_frame`].
    #[allow(clippy::too_many_lines)] // Assemble the desktop shell and its host-owned services.
    fn assemble(
        mut config: ConfigFile,
        folders: Folders,
        backend: SdlBackend,
        audio: Result<AudioSubsystem, String>,
        input: I,
    ) -> Self {
        input_profiles::migrate(&mut config.settings);
        let (chooser, chosen) = mpsc::channel();
        let (folder_chooser, folders_chosen) = mpsc::channel();
        let mut shell = Shell::default();
        let saved_view = library_view::load(&config.settings);
        shell.library.view = saved_view;
        shell
            .library
            .set_backdrops(visual::backdrops(&config.settings));
        let audience = library_view::audience(&config.settings);
        let motion = visual::resolve_motion(&config.settings);
        let rewind_controller = config
            .settings
            .options
            .get(playback::REWIND_CONTROLLER)
            .and_then(|value| serde_json::from_str(value).ok())
            .filter(|control| matches!(control, Control::Gamepad(..)));
        let ra_cache_dir = folders.cache(crate::folders::cache::BADGES);
        let mut step = step!(Start, "Load the achievements");
        let achievements = achievements::DesktopAchievements::new(
            &config.settings.retroachievements,
            ra_cache_dir,
        );
        let audio_config = AudioConfig {
            buffer_target: config.settings.audio_buffer_target,
            ..AudioConfig::default()
        };
        let locale = settings_ui::interface_locale(&config.settings.language);
        crate::console::set_language(&config.settings.language);
        step.next("Build the desktop");
        let bios = top_i18n::with_locale(&locale, || {
            crate::bios::Settings::waiting(&config.settings, folders.default_bios())
        });
        let mut options = DesktopOptions::default();
        options.localize_tdo(&locale);
        let mut app = Self {
            database_online: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                config
                    .settings
                    .library_view
                    .get("online_database")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(true),
            )),
            hack_browser: None,
            game: None,
            gb_pair: gb_pair::LinkDesk::default(),
            lynx_link: lynx_link::LinkDesk::default(),
            gba_link: gba_link::LinkDesk::default(),
            compare: None,
            compare_picker: None,
            forming: None,
            gates: compare::Gates::default(),
            cheats: cheats::State::default(),
            achievements,
            libretro: libretro::DesktopLibretro::default(),
            launch_id: 0,
            #[cfg(test)]
            after_hold_sent: None,
            #[cfg(test)]
            before_rejoin_loads: None,
            performance: None,
            recording: None,
            last_present: None,
            recording_underruns: 0,
            paint_started: None,
            frontend_sleep: Duration::ZERO,
            recording_conversion: Duration::ZERO,
            presenter: Presenter::new(backend),
            bridge: {
                let mut bridge = UiBridge::default();
                bridge.set_locale(locale);
                bridge
            },
            shell,
            session: session_flow::SessionFlow::default(),
            mouse_capture_request: None,
            saved_view,
            debugger: Debugger::default(),
            show_debugger: false,
            vdp_viewers: top_ui::vdp::Viewers::default(),
            events: top_ui::events::Viewer::default(),
            settings_window: SettingsWindow::default(),
            #[cfg(test)]
            settings_page_builds: std::cell::Cell::new(0),
            neogeo_manager: top_ui::neogeo_manager::ManagerWindow::default(),
            memory_cards: memory_cards::Cards::default(),
            clocks: game_clock::Clocks::default(),
            neogeo_manager_note: None,
            soundtrack: soundtrack::Player::default(),
            music: music::DesktopMusic::new(
                folders
                    .path(DataFolder::Root, &config.settings)
                    .join("untitled.topsong.autosave"),
            ),
            controls_layout: input::Layout::default(),
            input_profile: None,
            input_profile_port: 0,
            known_pads: std::collections::BTreeMap::new(),
            controls_lit: Vec::new(),
            controls_moved: Vec::new(),
            controls_conflict: None,
            declared_choice: None,
            move_watch: None,
            declared_adjust: None,
            input_roll: top_ui::input_roll::Panel::default(),
            bench_fields: top_ui::input_roll::Fields::default(),
            console_panel: top_ui::console_panel::ConsolePanel::default(),
            start_hint: declared_controls::StartHint::default(),
            families: top_runtime::family::FAMILIES,
            key_names_cache: std::cell::RefCell::new(None),
            options,
            shader: None,
            shader_off: None,
            vsync_refused: false,
            held_present: None,
            laid_out: false,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            gl: None,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            builds: gl::Builds::default(),
            bios,
            tdo_nvram: tdo_nvram::Manager::default(),
            jag_saves: jag_saves::Manager::default(),
            ngcd_card_prep: None,
            config,
            config_save_after: None,
            folders,
            pick_location: None,
            locate_missing: None,
            relink_missing: None,
            location_choice: mpsc::channel(),
            shader_choice: mpsc::channel(),
            pick_shader: false,
            library: Scanner::default(),
            library_settings: None,
            library_data: library_data::LibraryData::default(),
            continue_playing: recent_saves::ContinuePlaying::default(),
            frame_wake: None,
            reads: after_first_frame::Reads::default(),
            library_waits: Some(Vec::new()),
            loading: None,
            starting: None,
            queued: None,
            starting_two: None,
            #[cfg(test)]
            start_in_place: true,
            #[cfg(test)]
            patience: None,
            left: Vec::new(),
            opened_whole: None,
            load_trace: crate::load_trace::Trace::default(),
            picker_trace: None,
            picker_span: None,
            import: None,
            disc_search: None,
            report_logs: diagnostics::ReportLogs::default(),
            disc_reports: HashMap::new(),
            mdplus_failure: None,
            mdplus_prompt: None,
            mdplus_import: None,
            mdplus_picker: mpsc::channel(),
            mdplus_browse: None,
            pro_picker: pro::Picker::default(),
            disc_picker: mpsc::channel(),
            folder_note: None,
            folder_chooser,
            folders_chosen,
            known: HashMap::new(),
            listed_systems: HashMap::new(),
            consoles: HashMap::new(),
            disc_prompt: None,
            lynx_geometry_prompt: None,
            a5200_scheme_prompt: None,
            a8_type_prompt: None,
            a5200: a5200::A5200Desk::default(),
            screen_overlay: screen_overlay::ScreenOverlayDesk::default(),
            nes_board_prompt: None,
            pce_order_prompt: None,
            a7800_board_prompt: None,
            saved_landscape_window: None,
            cartridge_sms_board: None,
            cartridge_page: None,
            chooser,
            chosen,
            dialog: None,
            link_prompt: None,
            link_picker: None,
            xband_prompt: None,
            xband_file_picker: None,
            tape_picker: None,
            recent_xband: HashMap::new(),
            patch_file: None,
            movie_file: None,
            pack_picker: None,
            attach: attached::State::default(),
            patched_export: None,
            notice: None,
            detached_saves: detached_saves::DetachedSaves::default(),
            screenshot_file: None,
            copy_path: None,
            vdp_exports: mpsc::channel(),
            jag_export_errors: mpsc::channel(),
            bram_choices: mpsc::channel(),
            pce_save_choices: mpsc::channel(),
            card_choices: mpsc::channel(),
            integer_scaling: false,
            audience,
            motion,
            presentation: top_ui::living_room::Presentation::default(),
            library_meta: library_meta::LibraryMeta::waiting(),
            pending_continue: None,
            living_room_launch: None,
            tv_window: living_room::TvWindow::default(),
            nav_sounds: nav_sounds::NavSounds::default(),
            audio: audio::DesktopAudio::new(audio),
            audio_config,
            rewind_controller,
            motors: rumble::Motors::default(),
            input,
            gun_presses: gun::PointerState::default(),
            clock: MonotonicClock::default(),
            gdb: None,
        };
        step.next("Open the audio device");
        app.audio
            .configure(audio::Wanted::from_config(&app.config.settings));
        app.library
            .add_built_in(crate::library::built_in::entries());
        app.publish_library();
        drop(step);
        app
    }

    /// Persist a chosen Atari Lynx raw `.lyx` geometry and retry opening the
    /// image cleanly without disturbing any running session until launch succeeds.
    pub(super) fn apply_lynx_geometry_choice(
        &mut self,
        source: &top_content::Source,
        key: &str,
        geometry: top_content::lynx::Geometry,
    ) {
        self.config
            .settings
            .game_options
            .entry(key.to_owned())
            .or_default()
            .insert(
                top_runtime::launch::lynx::LYNX_GEOMETRY_KEY.into(),
                top_runtime::launch::lynx::encode_geometry(geometry),
            );
        self.save_config();
        self.request_open_source(source);
    }

    /// Save the cartridge type the player picked for an Atari 5200 file that
    /// fits two, and open it again.
    pub(super) fn apply_a5200_scheme_choice(
        &mut self,
        source: &top_content::Source,
        key: &str,
        scheme: top_content::a5200::Scheme,
    ) {
        self.config
            .settings
            .game_boards
            .insert(key.to_owned(), launch::a5200::scheme_id(scheme));
        self.invalidate_library_details();
        self.save_config();
        self.request_open_source(source);
    }

    /// Persist a chosen NES / Famicom board for an ambiguous legacy iNES 1.0
    /// image and retry opening cleanly without disturbing any running session.
    pub(super) fn apply_nes_board_choice(
        &mut self,
        source: &top_content::Source,
        key: &str,
        choice: top_runtime::nes::NesBoardChoice,
    ) {
        self.config
            .settings
            .game_boards
            .insert(key.to_owned(), choice.key().into());
        self.save_config();
        self.request_open_source(source);
    }

    /// Save the Atari 7800 cartridge layout the player picked and open the
    /// image again.
    pub(super) fn apply_a7800_board_choice(
        &mut self,
        source: &top_content::Source,
        key: &str,
        choice: &str,
    ) {
        self.config
            .settings
            .game_boards
            .insert(key.to_owned(), choice.to_owned());
        self.save_config();
        self.request_open_source(source);
    }

    /// Save the bit order the player picked for a `HuCard` and open it again.
    pub(super) fn apply_pce_order_choice(
        &mut self,
        source: &top_content::Source,
        key: &str,
        order: &str,
    ) {
        self.config
            .settings
            .game_options
            .entry(key.to_owned())
            .or_default()
            .insert(launch::pce::PCE_ENCODING_KEY.into(), order.into());
        self.save_config();
        self.request_open_source(source);
    }

    /// Follow the displayed orientation of a handheld in windowed mode.
    fn sync_window_orientation(&mut self, window: &Window, fullscreen: bool) {
        if fullscreen {
            return;
        }
        let av_info = self
            .game
            .as_ref()
            .and_then(|game| window_geometry(&game.core.runtime.status()));
        let (width, height) = window.size();
        if let Some(target) =
            target_window_size([width, height], av_info, &mut self.saved_landscape_window)
            && let Err(error) = top_platform_sdl::set_window_size(window, target)
        {
            self.diagnostic(format_args!(
                "Could not rotate desktop window to {}x{}: {error}",
                target[0], target[1]
            ));
        }
    }

    /// Take what the file and folder pickers returned, and incremental library results.
    /// Returns whether anything changed.
    #[allow(clippy::too_many_lines)] // Keep desktop dialog completions and their actions together.
    fn poll_choices(&mut self) -> bool {
        let mut changed = self.poll_config_save(self.clock.now());
        changed |= self.poll_reads();
        changed |= self.poll_load();
        changed |= self.poll_start();
        changed |= self.poll_screen_two();
        changed |= self.poll_queued();
        changed |= self.poll_compare_picker();
        changed |= self.poll_memory_cards();
        changed |= self.poll_clocks();
        while let Ok((id, export, card, choice)) = self.bram_choices.1.try_recv() {
            if let Err(error) = choice.and_then(|path| {
                path.map_or(Ok(()), |path| {
                    if card {
                        self.pcfx_card_choice(id, path)
                    } else {
                        self.bram_choice(id, export, path)
                    }
                })
            }) {
                self.report(error);
            }
            changed = true;
        }
        while let Ok((id, save, export, choice)) = self.pce_save_choices.1.try_recv() {
            if let Err(error) = choice.and_then(|path| {
                path.map_or(Ok(()), |path| self.pce_save_choice(id, save, export, path))
            }) {
                self.report(error);
            }
            changed = true;
        }
        while let Ok((id, choice)) = self.card_choices.1.try_recv() {
            if let Err(error) = choice
                .and_then(|path| path.map_or(Ok(()), |path| self.ereader_card_choice(id, &path)))
            {
                self.report(error);
            }
            changed = true;
        }
        while let Ok((export, choice)) = self.vdp_exports.1.try_recv() {
            if let Err(error) = choice
                .and_then(|path| path.map_or(Ok(()), |path| vdp::write_export(&export, &path)))
            {
                self.report(error);
            }
            changed = true;
        }
        while let Ok(error) = self.jag_export_errors.1.try_recv() {
            self.report(error);
            changed = true;
        }
        if let Ok(choice) = self.chosen.try_recv() {
            if let Err(error) = self.game_picker_choice(choice) {
                self.report(error);
            }
            changed = true;
        }
        if let Ok((location, choice)) = self.location_choice.1.try_recv() {
            match choice {
                Ok(Some(path)) => self.change_location(location, Some(path)),
                Ok(None) => (),
                Err(error) => self.report(error),
            }
            changed = true;
        }
        if let Ok(choice) = self.shader_choice.1.try_recv() {
            match choice {
                Ok(Some(path)) => self.set_shader_file(Some(path)),
                Ok(None) => (),
                Err(error) => self.report(error),
            }
            changed = true;
        }
        if let Ok(choice) = self.folders_chosen.try_recv() {
            match choice {
                Ok(folders) => self.add_folders(folders),
                Err(error) => self.report(error),
            }
            changed = true;
        }
        match self.bios.poll(&mut self.config, self.bridge.locale()) {
            Ok(updated) => changed |= updated,
            Err(error) => {
                self.report(error);
                changed = true;
            }
        }
        if let Some(receiver) = &self.ngcd_card_prep {
            match receiver.try_recv() {
                Ok(Ok(path)) => {
                    self.ngcd_card_prep = None;
                    self.bios.invalidate_ngcd_status();
                    let name = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy();
                    self.notify(
                        format!(
                            "Prepared Neo Geo CD memory card ({name}) for Universe BIOS on CDZ."
                        ),
                        6.,
                    );
                    changed = true;
                }
                Ok(Err(error)) => {
                    self.ngcd_card_prep = None;
                    self.bios.invalidate_ngcd_status();
                    self.report(error);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ngcd_card_prep = None;
                    self.bios.invalidate_ngcd_status();
                    self.report("Neo Geo CD memory card preparation stopped unexpectedly.");
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        if let Some((_, receiver)) = &self.link_picker {
            match receiver.try_recv() {
                Ok(choice) => {
                    let (a, _) = self.link_picker.take().unwrap();
                    if let Err(error) = self.finish_link_picker(&a, choice) {
                        self.report(error);
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.link_picker = None;
                    self.notify(
                        "The cartridge picker for Game Gear B closed unexpectedly.".into(),
                        5.,
                    );
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        changed |= self.poll_disc();
        changed |= self.poll_disc_search();
        changed |= self.poll_mdplus();
        changed |= self.poll_pro_picker();
        changed |= self.poll_xband_file();
        changed |= self.poll_tape_picker();
        changed |= self.poll_music_file();
        changed |= self.poll_libretro();
        changed |= self.poll_hacks();
        changed |= self.poll_patch_file();
        changed |= self.poll_movie_file();
        changed |= self.poll_pack_picker();
        changed |= self.poll_attached();
        changed |= self.poll_patched_export();
        changed |= self.poll_library_data();
        changed |= self.poll_library_details();
        changed |= self.poll_soundtrack();
        changed |= self.poll_continue_playing();
        changed |= self.poll_continue();
        changed |= self.poll_library_media();
        let update = self.library.poll_updates();
        if update.rows {
            self.publish_library();
        }
        if update.finished {
            self.library_scan_finished();
            self.invalidate_library_details();
            self.refresh_xband_picker();
        }
        if update.changed {
            self.publish_library_status();
            changed = true;
        }
        if let Some(error) = update.error {
            self.report(error);
        }
        changed |= self.poll_library_settings();
        let ra_poll = self
            .achievements
            .poll(&mut self.config, self.clock.now().as_secs_f64());
        changed |= ra_poll.changed;
        if ra_poll.save_config {
            self.save_config();
        }
        for line in self.achievements.drain_logs() {
            self.diagnostic(format_args!("{line}"));
        }
        changed
    }
    fn apply_frame(
        &mut self,
        platform: &mut SdlPlatform<impl top_platform_sdl::AccessibilityAdapter>,
        window: &Window,
        frame: &mut UiFrame,
    ) {
        if let Err(error) = platform.apply_frame(window, frame) {
            self.report(error);
        }
        for url in &frame.open_urls {
            if let Err(error) = top_platform_sdl::open_url(&url.url) {
                self.report(error);
            }
        }
    }
    fn report(&mut self, error: impl std::fmt::Display) {
        use std::io::Write as _;
        let message = error.to_string();
        let _ = writeln!(io::stderr().lock(), "topemu: {message}");
        self.diagnostic_as(Level::Error, Area::App, format_args!("Notice: {message}"));
        self.show_notice(message, 6.);
    }

    fn about(&mut self) {
        let mut lines = vec![
            env!("TOP_APP_VERSION").to_owned(),
            top_i18n::t!("dialog-about-name"),
        ];
        if let Some(cd) = self.game.as_ref().and_then(|game| game.cd.as_ref())
            && self.game.as_ref().is_some_and(|game| game.hosted.is_none())
        {
            lines.push(cd.reading.detail.clone());
            // Rewind works on PC-FX, so the line would be false there.
            if !matches!(
                cd.reading.kind,
                top_ui::shell::DiscKind::Fds | top_ui::shell::DiscKind::PcFx { .. }
            ) {
                lines.push(disc::UNAVAILABLE.into());
            }
        }
        if let Some(hosted) = self.game.as_ref().and_then(|game| game.hosted.as_ref()) {
            let mut summary = format!(
                "Hosted libretro core: {} {}",
                hosted.snapshot.info.name, hosted.snapshot.info.version
            );
            if !hosted.system_name.is_empty() {
                summary.push_str(" (");
                summary.push_str(&hosted.system_name);
                summary.push(')');
            }
            lines.push(summary);
            lines.push(hosted.core_path.display().to_string());
        }
        self.dialog = Some(Dialog::plain(&top_i18n::t!("dialog-about-title"), lines));
    }

    fn notify(&mut self, message: String, seconds: f64) {
        self.diagnostic(format_args!("Notice: {message}"));
        self.show_notice(message, seconds);
    }

    fn show_notice(&mut self, message: String, seconds: f64) {
        self.screenshot_file = None;
        self.copy_path = None;
        self.notice = Some((message, self.clock.now().as_secs_f64() + seconds));
    }
    #[allow(clippy::too_many_lines)] // Dispatches shell commands and settings edits.
    fn handle(
        &mut self,
        output: top_ui::shell::ShellOutput,
        settings: Vec<SettingsChange>,
        window: &Window,
    ) -> bool {
        for command in output.commands {
            if command == ShellCommand::Quit && self.music_can_close() {
                return true;
            }
            if let Err(error) = self.command(command, window) {
                self.report(error);
            }
        }
        // Entering or leaving the living room asked for a window state.
        self.apply_window_request(window);
        let shell = if self.ui_owns_input() {
            self.shell.release_playback_keys();
            playback::Holds::default()
        } else {
            playback::Holds {
                rewind: output.rewind_held,
                fast_forward: output.fast_forward_held,
            }
        };
        if self.compare.is_some() {
            if let Err(error) = self.compare_holds(shell, output.compare_rewind) {
                self.report(error);
            }
        } else if let Some(game) = &mut self.game
            && let Err(error) = game.playback.update(
                |buttons| buttons.shell = shell,
                |command| game.core.send(command),
            )
        {
            self.report(error);
        }
        if let Some(command) = output.debug_command {
            match command {
                top_ui::debugger::Command::SavePng { name, bytes } => {
                    if let Err(error) = save_lspc_png(window, &name, bytes) {
                        self.report(error);
                    }
                }
                top_ui::debugger::Command::SaveVgm {
                    name,
                    bytes,
                    compressed,
                } => {
                    if let Err(error) = save_ym2610_vgm(window, &name, bytes, compressed) {
                        self.report(error);
                    }
                }
                top_ui::debugger::Command::SaveJagFiles(files) => {
                    let errors = self.jag_export_errors.0.clone();
                    let save = move |choice: FileChoice| {
                        let result = choice.and_then(|path| {
                            let Some(path) = path else { return Ok(()) };
                            top_runtime::atomic_replace(
                                &path,
                                &top_content::jag_host::encode(&files)?,
                            )
                        });
                        if let Err(error) = result {
                            let _ = errors.send(error);
                        }
                    };
                    if let Err(error) =
                        top_platform_sdl::choose_export(window, "Jaguar.jag.zip", "zip", save)
                    {
                        self.report(error);
                    }
                }
                top_ui::debugger::Command::SaveSnesAudio {
                    name,
                    bytes,
                    format,
                } => {
                    let ext = match format {
                        top_ui::debugger::SnesAudioFormat::Wav => "wav",
                        top_ui::debugger::SnesAudioFormat::Pcm => "pcm",
                        top_ui::debugger::SnesAudioFormat::Spc => "spc",
                    };
                    if let Err(error) = save_debug_export(window, &name, bytes, ext) {
                        self.report(error);
                    }
                }
                other => {
                    if let Err(error) = self.debug(other) {
                        self.report(error);
                    }
                }
            }
        }
        if !settings.is_empty() {
            for change in settings {
                if let Err(error) = self.apply(change) {
                    self.report(error);
                }
            }
            if let Err(error) = self.config.save() {
                self.report(error);
            }
        }
        for action in self.vdp_viewers.take_actions() {
            if let Err(error) = self.vdp_action(action, window) {
                self.report(error);
            }
        }
        let edits = self.settings_window.take_edits();
        if self.settings_edits(edits) {
            self.browse_folders(window);
        }
        if let Err(error) = self.pick_tdo_export(window) {
            self.report(error);
        }
        if let Err(error) = self.pick_jag_save(window) {
            self.report(error);
        }
        if let Err(error) = self.bios.show_picker(window) {
            self.report(error);
        }
        self.show_libretro_pickers(window);
        self.show_pro_picker(window);
        if let Some(source) = self.mdplus_browse.take() {
            let sender = self.mdplus_picker.0.clone();
            if let Err(error) = top_platform_sdl::choose_cue(window, move |result| {
                let _ = sender.send((source, result));
            }) {
                self.report(error);
            }
        }
        if let Some(location) = self.pick_location.take() {
            let sender = self.location_choice.0.clone();
            top_platform_sdl::choose_folder(window, move |choice| {
                let _ = sender.send((location, choice));
            });
        }
        if std::mem::take(&mut self.pick_shader) {
            let sender = self.shader_choice.0.clone();
            if let Err(error) = top_platform_sdl::choose_shader_preset(window, move |choice| {
                let _ = sender.send(choice);
            }) {
                self.report(error);
            }
        }
        self.open_attached_picker(window);
        if let Some(missing) = self.locate_missing.take() {
            self.begin_game_picker();
            self.relink_missing = Some(missing);
            let sender = self.chooser.clone();
            if let Err(error) = choose_rom(window, move |choice| {
                let _ = sender.send(choice);
            }) && let Err(error) = self.game_picker_choice(Err(error))
            {
                self.report(error);
            }
        }
        false
    }

    fn offer_link(&mut self, id: Option<top_ui::game_list::GameId>) {
        use crate::launch::GgInsert;

        self.link_prompt = match id {
            Some(id) => {
                if let Some(source) = self.library.source_of(id) {
                    Some(GgInsert {
                        source: source.clone(),
                        patch: None,
                    })
                } else {
                    self.notify("Could not find that game in the library.".into(), 5.);
                    None
                }
            }
            None => self
                .game
                .as_ref()
                .filter(|game| game.family == top_content::Family::GameGear && !game.linked)
                .and_then(|game| {
                    Some(GgInsert {
                        source: game.locator.file()?.clone(),
                        patch: game
                            .patched
                            .clone()
                            .map(|bytes| (game.title.clone(), bytes)),
                    })
                }),
        };
    }

    fn link_same_cartridge(&mut self) -> io::Result<()> {
        if let Some(a) = self.link_prompt.take() {
            self.link_cartridges(&a, None)?;
        }
        Ok(())
    }

    fn finish_link_picker(
        &mut self,
        a: &crate::launch::GgInsert,
        choice: FileChoice,
    ) -> io::Result<()> {
        match choice {
            Ok(Some(b)) => self.link_cartridges(a, Some(&top_content::Source::file(&b))),
            Ok(None) => Ok(()),
            Err(error) => {
                self.dialog = Some(Dialog::plain(
                    "Link two Game Gears",
                    vec![format!(
                        "Could not choose a cartridge for Game Gear B. {error}"
                    )],
                ));
                Ok(())
            }
        }
    }

    #[allow(clippy::too_many_lines)] // One arm per shell command.
    fn command(&mut self, command: ShellCommand, window: &Window) -> io::Result<()> {
        if self.routes_to_bench(command) {
            return self.bench_shell_command(command);
        }
        if self.routes_to_screen_two(command) {
            return self.screen_two_command(command);
        }
        match command {
            ShellCommand::CompareWithGame => self.choose_compare_game(window)?,
            ShellCommand::Compare(command) => self.compare_command(command, window)?,
            ShellCommand::VolumeUp | ShellCommand::VolumeDown => {
                self.set_master_volume(
                    self.config
                        .settings
                        .master_volume
                        .step(command == ShellCommand::VolumeUp),
                );
            }
            ShellCommand::OpenMusic => self.music.requested = true,
            ShellCommand::OpenQuickMenu
            | ShellCommand::CloseQuickMenu
            | ShellCommand::BackToLibrary
            | ShellCommand::ReturnToGame => {
                self.session_command(command)?;
            }
            ShellCommand::DiscTarget(id, target) => self.set_disc_target(id, target)?,
            ShellCommand::Attach(id, slot, choice) => self.attach(id, slot, choice, window)?,
            ShellCommand::Disc(id, choice) => self.choose_disc(id, choice, window)?,
            ShellCommand::FindHacks(id) => self.find_hacks(id)?,
            ShellCommand::ApplyPatchFile(id) => self.choose_patch_file(id, window)?,
            ShellCommand::ExportPatchedRom => self.export_patched_rom(window)?,
            ShellCommand::InputRoll => self.open_input_roll()?,
            ShellCommand::ToggleMovie => self.toggle_movie()?,
            ShellCommand::RecordMovieFromStart => self.record_movie_from_start()?,
            ShellCommand::PlayMovie => self.choose_movie(window)?,
            ShellCommand::FindLibraryHack(id, index) => self.find_library_hack(id, index)?,
            ShellCommand::PlayVariant(id, index) => self.play_variant(id, index)?,
            ShellCommand::AddPack(id) => self.choose_pack(id, window)?,
            ShellCommand::RemovePack(id, index) => self.remove_pack(id, index)?,
            ShellCommand::RevealLibraryGame(id) => self.reveal_library_game(id)?,
            ShellCommand::Launch(id) => self.launch(id),
            ShellCommand::CancelLaunch => self.cancel_launch(),
            ShellCommand::ResumeFromState { game, slot } => self.resume_from_state(game, slot),
            ShellCommand::ToggleFavourite(id) => self.toggle_favourite(id),
            ShellCommand::RemoveFromRecents(id) => self.remove_xband_recent(id),
            ShellCommand::LinkGameBoys => self.gb_pair.open = true,
            ShellCommand::LinkAtariLynxes => self.lynx_link.open = true,
            ShellCommand::LinkGameBoyAdvances => self.gba_link.open = true,
            ShellCommand::LinkGameGears(id) => self.offer_link(id),
            ShellCommand::GgSameCartridge => self.link_same_cartridge()?,
            ShellCommand::GgCancelLink => self.link_prompt = None,
            ShellCommand::XbandPicker(answer) => self.finish_xband_picker(answer, window)?,
            ShellCommand::GgChooseCartridge => {
                if let Some(a) = self.link_prompt.take() {
                    let (send, receive) = mpsc::channel();
                    choose_rom(window, move |choice| {
                        let _ = send.send(choice);
                    })?;
                    self.link_picker = Some((a, receive));
                }
            }
            ShellCommand::AddLibraryFolder => self.browse_folders(window),
            ShellCommand::SetLanguage(language) => self.set_language(language),
            ShellCommand::RefreshLibrary => self.refresh_library_from_user(),
            ShellCommand::ImportCdBram => self.choose_bram(false, window)?,
            ShellCommand::ExportCdBram => self.choose_bram(true, window)?,
            ShellCommand::ImportPceSave(save) => self.choose_pce_save(save, false, window)?,
            ShellCommand::ExportPceSave(save) => self.choose_pce_save(save, true, window)?,
            ShellCommand::ToggleMemoryCards => self.toggle_memory_cards(),
            ShellCommand::ToggleClock => self.toggle_clock(),
            ShellCommand::Clock(action) => self.change_clock(action)?,
            ShellCommand::ResetMemory(id, index) => self.reset_console_memory(id, index)?,
            ShellCommand::KeepSaves => self.keep_saves()?,
            ShellCommand::MemoryCard(id, action) => self.memory_card(id, action, window)?,
            ShellCommand::ScanEreaderCard => self.choose_ereader_card(window)?,
            ShellCommand::ExportPcfxCard => self.choose_pcfx_card(window)?,
            ShellCommand::OpenMegaLd { japan } => self.request_mld_player(japan),
            ShellCommand::OpenNeoGeoCd => self.request_ngcd(None),
            ShellCommand::OpenTdo => self.request_tdo(),
            ShellCommand::OpenPcfx => self.request_pcfx(),
            ShellCommand::OpenSaturn => self.request_saturn(),
            ShellCommand::OpenXegs { basic } => self.request_xegs(basic),
            ShellCommand::XegsKeyboard(attached) => self.set_xegs_keyboard(attached),
            ShellCommand::OpenGame => {
                self.begin_game_picker();
                let sender = self.chooser.clone();
                if let Err(error) = choose_rom(window, move |choice| {
                    let _ = sender.send(choice);
                }) {
                    self.game_picker_choice(Err(error))?;
                }
            }
            ShellCommand::OpenWithLibretroCore => self.open_with_libretro_core(window)?,
            ShellCommand::OpenTape => {
                let (send, receive) = mpsc::channel();
                top_platform_sdl::choose_wav(window, move |choice| {
                    let _ = send.send(choice);
                })?;
                self.tape_picker = Some(receive);
            }
            ShellCommand::ToggleFullscreen => top_platform_sdl::toggle_fullscreen(window)?,
            ShellCommand::CloseGame => {
                let left = self.leave_compare();
                let closed = self.close();
                self.achievements.unload_game();
                closed?;
                left?;
            }
            ShellCommand::MouseCapture(captured) => {
                self.mouse_capture_request = Some(captured);
            }
            ShellCommand::SetTyping(path) => {
                self.set_typing(path);
            }
            ShellCommand::OpenAchievements => {
                self.achievements.drawer.open = !self.achievements.drawer.open;
            }
            ShellCommand::OpenEvents => self.events.open = !self.events.open,
            ShellCommand::OpenMemoryWindow => {
                if let Some(game) = self
                    .game
                    .as_mut()
                    .filter(|game| game.supports_memory_windows())
                    && !game.core.runtime.status().integrity
                {
                    self.debugger.open_memory_window();
                    game.refresh = true;
                }
            }
            ShellCommand::OpenVdpViewer(viewer) => {
                self.vdp_viewers.open(viewer);
                if let Some(game) = &mut self.game {
                    game.refresh = true;
                }
            }
            ShellCommand::OpenDebugger => self.toggle_debugger()?,
            // A layout preset from the command palette (UX-A6): the
            // workspace opens first when it is closed.
            ShellCommand::DebuggerPreset(preset) => {
                if !self.show_debugger {
                    self.toggle_debugger()?;
                }
                if !self.show_debugger {
                    return Ok(());
                }
                self.settings_window.close();
                self.debugger.apply_preset(preset);
                if let Some(game) = &mut self.game {
                    game.refresh = true;
                }
            }
            ShellCommand::SetIntegerScaling(enabled) => self.integer_scaling = enabled,
            ShellCommand::RetryShader => self.shader_off = None,
            ShellCommand::ToggleScreenOverlay => self.toggle_screen_overlay(),
            ShellCommand::About => self.about(),
            ShellCommand::TogglePerformanceRecording => self.toggle_recording(window)?,
            ShellCommand::RevealScreenshot => self.reveal_screenshot()?,
            ShellCommand::SetAudience(audience) => self.set_audience(audience),
            ShellCommand::EnterLivingRoom => self.enter_living_room(),
            ShellCommand::SwitchToDesktop => self.leave_living_room(),
            ShellCommand::SetLibraryBackdrop(id, choice) => self.set_library_backdrop(id, choice),
            ShellCommand::OpenSettings
            | ShellCommand::OpenGameSettings
            | ShellCommand::OpenLibraryGameSettings(_)
            | ShellCommand::OpenControls
            | ShellCommand::OpenBios
            | ShellCommand::OpenLibretroSettings
            | ShellCommand::SelectSlot(_)
            | ShellCommand::Quit => {}
            _ => self.game_command(command)?,
        }
        Ok(())
    }

    fn stop_jag_capture(&mut self) -> io::Result<()> {
        if let Some(game) = &mut self.game
            && game.view.jag_capture_supported()
        {
            game.core.send(top_runtime::Command::Workspace(
                top_host_api::WorkspaceCommand::StopJagCapture,
            ))?;
        }
        Ok(())
    }

    fn toggle_debugger(&mut self) -> io::Result<()> {
        if !self.show_debugger && self.game.as_ref().is_some_and(Running::lighter_execution) {
            self.show_notice(
                self.bridge.locale().t("execution-debugger-requires-exact"),
                8.0,
            );
            return Ok(());
        }
        if self.game.as_ref().is_some_and(|game| game.linked) {
            return Ok(());
        }
        if self.show_debugger {
            self.stop_jag_capture()?;
        }
        if let Some(game) = &mut self.game {
            if !self.show_debugger && game.family == top_content::Family::Atari7800 {
                game.core.send(top_runtime::Command::Workspace(
                    top_host_api::WorkspaceCommand::A7800OpenDebugger,
                ))?;
            }
            self.debugger
                .set_running(!game.core.runtime.status().paused);
            game.refresh = true;
        }
        self.show_debugger = !self.show_debugger;
        if self.show_debugger {
            self.settings_window.close();
        }
        Ok(())
    }
}

#[cfg(test)]
fn title(path: &Path) -> String {
    top_content::Source::file(path).title()
}

/// The Lynx sends a turned frame. The `WonderSwan` always sends a native
/// scan, so only the window's copy of its dimensions follows the panel.
fn window_geometry(status: &top_runtime::Status) -> Option<top_host_api::AvInfo> {
    let mut info = status.av_info?;
    if status.wswan_panel.is_some() && status.video_rotation == top_gfx::Rotation::R90 {
        std::mem::swap(&mut info.width, &mut info.height);
    }
    Some(info)
}

/// Returns `Some([width, height])` only when the window must flip between
/// landscape and portrait.
pub(super) fn target_window_size(
    current: [u32; 2],
    av_info: Option<top_host_api::AvInfo>,
    saved_landscape: &mut Option<[u32; 2]>,
) -> Option<[u32; 2]> {
    let portrait = av_info.is_some_and(|info| info.height > info.width);
    if portrait {
        if current[0] > current[1] {
            let previous = *saved_landscape.get_or_insert(current);
            let width = previous[1].max(480);
            let height = previous[0].max(640);
            return Some([width, height]);
        }
        None
    } else if let Some(previous) = saved_landscape.take() {
        (previous != current).then_some(previous)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
