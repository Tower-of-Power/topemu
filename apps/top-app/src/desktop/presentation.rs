// SPDX-License-Identifier: MPL-2.0
use std::{io, path::PathBuf, time::Duration};
use top_activity::{Area, Level};
use top_gfx::hdr::{AutoHdrMode, DEFAULT_PAPER_WHITE_NITS, HdrOutputSpace, HdrSettings};
use top_gfx::{BackendCaps, GfxBackend, Loss, PresentFeedback, Rect, Vsync};
use top_gfx_sdl::HdrStatus;
use top_host_api::Ratio;
use top_i18n::t;
use top_platform_sdl::{Window, display_refresh, recover_renderer};
use top_runtime::{PacingMode, input, vsync_interval};
use top_ui::{UiEvent, UiFrame, game_list::GameId};

use super::Desktop;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::gl;
use crate::{presenter::DrawError, shading};

/// A presented picture whose core has not been told yet.
///
/// The core latches the next field as soon as it gets the acknowledgement,
/// and a synchronized swap can block for most of a field. Input that arrives
/// during the swap waits in SDL's queue, so the event loop pumps it first and
/// acknowledges after ([`Desktop::release_present`]).
pub(super) struct HeldPresent {
    game: GameId,
    ticket: u64,
    feedback: PresentFeedback,
}

impl super::Running {
    pub(super) fn hdr_key(&self) -> Option<&str> {
        (!self.no_disc && !self.hosted.as_ref().is_some_and(|core| core.no_game))
            .then_some(self.key.as_str())
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    fn reset_viewer_textures(&mut self) {
        self.vdp_viewers.reset_device();
        if let Some(browser) = &mut self.hack_browser {
            browser.view.reset_device();
        }
    }

    /// Follow the preset in effect for the running game on its system, or
    /// the legacy global one with no game (#1223: the one resolver the
    /// settings window reads too). The event loop moves the window between
    /// presenters (Q88).
    pub(super) fn refresh_shader(&mut self) {
        let game = self.game.as_ref().map(|game| game.key.as_str());
        let family = self
            .game
            .as_ref()
            .filter(|game| !game.ngcd && game.hosted.is_none())
            .map(|game| {
                if game.has_mars_video() {
                    top_content::Family::S32x
                } else {
                    game.family
                }
            });
        self.presenter.dither_system = family;
        self.presenter.dither = if self
            .game
            .as_ref()
            .is_some_and(|game| game.ngcd || game.hosted.is_some())
        {
            top_gfx::dither::Mode::Off
        } else {
            shading::dither_chosen(&self.config.settings, game, family)
        };
        let system = self
            .game
            .as_ref()
            .filter(|game| game.hosted.is_none())
            .map(super::settings_ui::running_system);
        let choice = shading::chosen(&self.config.settings, game, system);
        self.presenter.interlace = shading::interlace_chosen(&self.config.settings, game, system);
        if choice != self.shader {
            self.shader = choice;
            self.shader_off = None;
        }
    }

    /// Release the HDR claim before the first GL context is built. Resume
    /// the saved preference once both the preset and its workers let go.
    /// Poll before pacing, even when a paused game has no new source frame.
    pub(super) fn sync_display(&mut self, window: &Window) -> io::Result<bool> {
        let mut redraw = false;
        if self.shader_needs_sdr() {
            redraw = self.sync_hdr(window, HdrSettings::default())?;
        }
        self.sync_presenter(window);
        if !self.shader_needs_sdr() {
            redraw |= self.sync_hdr(window, self.display_hdr())?;
        }
        Ok(redraw)
    }

    fn sync_hdr(&mut self, window: &Window, settings: HdrSettings) -> io::Result<bool> {
        match self.presenter.backend.sync_hdr(settings) {
            Ok(redraw) => Ok(redraw),
            Err(error) => {
                // Negotiation failures normally restore the SDR canvas in
                // the backend. Only a failed restoration reaches the shell.
                self.diagnostic_as(
                    Level::Warn,
                    Area::Video,
                    format_args!("SDL display recovery after HDR change: {error:?}"),
                );
                self.set_refresh(None)?;
                recover_renderer(
                    window,
                    &mut self.presenter.backend,
                    top_platform_sdl::RenderEvent::DeviceLost,
                    None,
                )?;
                Ok(true)
            }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn wanted_shader(&self) -> Option<&'static str> {
        // Keep the game preset warm behind the library unless it would
        // prevent the window from returning to the user's HDR default.
        let preset =
            if self.session.in_library() && self.config.settings.auto_hdr != AutoHdrMode::Off {
                shading::chosen(&self.config.settings, None, None)
            } else {
                self.shader
            };
        let off = self.shader_off.as_ref().map(|(preset, _)| *preset);
        preset.filter(|name| Some(*name) != off)
    }

    fn shader_needs_sdr(&self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.gl_active() || self.builds.retains_context() || self.wanted_shader().is_some()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        false
    }

    /// Give the window to the `gl` presenter while a preset is in effect and
    /// has not been turned off, and back to SDL otherwise. A preset builds on
    /// a helper thread while SDL keeps the window; this only starts the
    /// build, collects it, and hands the window over. It never waits.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn sync_presenter(&mut self, window: &Window) {
        self.presenter.defer_load_finish = false;
        // The first pass makes the font atlas that a new presenter is sent.
        if !self.laid_out {
            return;
        }
        self.builds.reap();
        let want = self.wanted_shader();
        if let Some(preset) = self.builds.current() {
            if want != Some(preset) {
                // Kept until its worker ends; what it builds is dropped then.
                self.builds.supersede();
                self.clear_compile_notice();
            } else if let Some(result) = self.builds.poll() {
                self.clear_compile_notice();
                self.adopt(window, preset, result);
                return;
            } else {
                self.presenter.defer_load_finish = true;
                return;
            }
        }
        let stale = self.gl.as_ref().is_some_and(|screen| screen.stale);
        if !stale && want == self.gl.as_ref().map(|screen| screen.preset) {
            return;
        }
        let retire = self.load_trace.step("gpu_previous_presenter_retire");
        let retired = self.gl.take().is_some();
        drop(retire);
        if retired {
            self.restore_sdl(window);
        }
        let Some(name) = want else { return };
        let file = self.config.settings.shader_file.clone();
        if name == shading::CUSTOM && file.is_none() {
            self.turn_off(name, t!("settings-video-shader-file-missing"));
            return;
        }
        let (width, height) = window.size_in_pixels();
        match gl::compile_traced(
            window,
            name,
            file,
            [width, height],
            self.load_trace.clone(),
        ) {
            Ok(compile) => {
                self.presenter.defer_load_finish = true;
                self.builds.start(compile);
                self.notify(format!("Compiling the {name} shader…"), 3600.);
            }
            Err(error) => self.turn_off(
                name,
                format!("The {name} shader needs OpenGL on the window, which this video driver cannot give: {error}. The picture is drawn plain."),
            ),
        }
    }

    /// Hand the window to a preset built on the helper thread.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn adopt(&mut self, window: &Window, preset: &'static str, built: Result<gl::Built, String>) {
        let built = match built {
            Ok(built) => built,
            Err(error) => {
                self.turn_off(
                    preset,
                    format!("The {preset} shader could not be built: {error}. The picture is drawn plain."),
                );
                return;
            }
        };
        let _adopt = self.load_trace.step("gpu_presenter_adopt");
        // The window has one owner: the SDL canvas goes first.
        self.presenter.backend.retire_surface();
        match gl::GlScreen::adopt(window, preset, built) {
            Ok(mut screen) => {
                if let Err(error) = self.set_refresh(None) {
                    self.report(error);
                }
                self.bridge.reset_device(&mut screen.presenter.painter);
                self.shell.reset_device();
                self.reset_viewer_textures();
                if let Some(failure) = screen.build_failure() {
                    let message = format!(
                        "The {preset} shader failed, so the picture is drawn plain: {failure}"
                    );
                    self.report(message);
                }
                self.gl = Some(screen);
            }
            Err(error) => {
                self.restore_sdl(window);
                self.turn_off(
                    preset,
                    format!("The {preset} shader could not take the window: {error}. The picture is drawn plain."),
                );
            }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn clear_compile_notice(&mut self) {
        if self
            .notice
            .as_ref()
            .is_some_and(|(message, _)| message.starts_with("Compiling the "))
        {
            self.notice = None;
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn sync_presenter(&mut self, _: &Window) {
        let off = self.shader_off.as_ref().map(|(preset, _)| *preset);
        if let Some(name) = self.shader.filter(|name| off != Some(*name)) {
            self.turn_off(
                name,
                format!("The {name} shader needs OpenGL, which this build does not have. The picture is drawn plain."),
            );
        }
    }

    /// Turn the preset off and say why, in a notice and in the status bar.
    fn turn_off(&mut self, preset: &'static str, reason: String) {
        self.report(&reason);
        self.shader_off = Some((preset, reason));
    }

    /// Wait at most `limit` for every shader build to end. Whether they did.
    pub(super) fn finish_shader_builds(&mut self, limit: Duration) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return self.builds.finish(limit);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = limit;
            true
        }
    }

    /// Quit found the shader builds unsettled: never drop them.
    pub(super) fn keep_shader_builds(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.builds.keep_until_exit();
    }

    pub(super) const fn gl_active(&self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return self.gl.is_some();
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        false
    }

    /// Give the window back to the SDL presenter, as after a lost device
    /// (Q39): a new canvas, and every texture sent again.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn restore_sdl(&mut self, window: &Window) {
        let _restore = self.load_trace.step("gpu_sdl_renderer_restore");
        if let Err(error) = self.set_refresh(None) {
            self.report(error);
        }
        self.presenter.backend.invalidate(Loss::Device);
        let result = recover_renderer(
            window,
            &mut self.presenter.backend,
            top_platform_sdl::RenderEvent::DeviceLost,
            None,
        );
        self.diagnostic_as(
            Level::Warn,
            Area::Video,
            format_args!("SDL renderer fallback after OpenGL stopped: {result:?}"),
        );
        if let Err(error) = result {
            self.report(error);
        }
        self.bridge.reset_device(&mut self.presenter.painter);
        self.shell.reset_device();
        self.reset_viewer_textures();
    }

    /// Content cadence for the OpenGL presenter.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn field_period(&self) -> Duration {
        content_period(
            self.game
                .as_ref()
                .and_then(|game| game.core.runtime.status().content_rate),
        )
    }

    /// Draw with the `gl` presenter, which has the window. Whether the next
    /// pass must repaint.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn draw_gl(
        &mut self,
        window: &Window,
        size: [u32; 2],
        rect: Option<Rect>,
        frame: UiFrame,
        vsync: Vsync,
        ticket: Option<u64>,
    ) -> bool {
        let field = self.field_period();
        let Some(screen) = &mut self.gl else {
            return false;
        };
        screen.vsync = vsync;
        let source = self
            .presenter
            .preview
            .as_ref()
            .or(self.presenter.picture.as_ref())
            .map(top_gfx::OwnedFrame::as_frame);
        screen.presenter.load_trace = self.presenter.load_trace.clone();
        // The rate the runtime was told, so only while the lock is granted.
        screen.presenter.refresh_rate = self.game.as_ref().and_then(|game| game.display_rate);
        screen.presenter.gg_view = self.presenter.gg_view;
        screen.presenter.neogeo_crop_304 = self.presenter.neogeo_crop_304;
        screen.presenter.dither = self.presenter.dither;
        screen.presenter.dither_system = self.presenter.dither_system;
        screen.presenter.dither_geometry =
            self.presenter.picture.as_ref().and_then(|p| p.gun_geometry);
        screen.presenter.dither_row_step = self
            .presenter
            .picture
            .as_ref()
            .map(top_gfx::OwnedFrame::row_step);
        screen.presenter.mars_view = self.presenter.mars_view;
        screen.presenter.video_rotation = self.presenter.video_rotation;
        screen.presenter.compare_rotation = self.presenter.compare_rotation;
        screen.presenter.external_preview = self.presenter.preview.is_some();
        screen.presenter.crosshair = self.presenter.crosshair;
        screen.presenter.shot_marker = self.presenter.shot_marker;
        screen.presenter.profiling = self.presenter.profiling;
        screen.presenter.timing_enabled = self.performance.is_some() || self.recording.is_some();
        screen.presenter.compare_active = self.presenter.compare_active;
        screen.presenter.compare_rect = self.presenter.compare_rect;
        screen.presenter.sheets.clone_from(&self.presenter.sheets);
        std::mem::swap(&mut screen.presenter.compare, &mut self.presenter.compare);
        let drawn = screen.draw(size, rect, frame, Some(&self.clock), source, field);
        std::mem::swap(&mut screen.presenter.compare, &mut self.presenter.compare);
        screen.presenter.profiling = None;
        match drawn {
            gl::Drawn::Retry => {
                // Release the field ticket without reporting a presentation.
                self.hold_present(ticket, PresentFeedback::default());
                false
            }
            gl::Drawn::Shown { feedback, notice } => {
                self.presenter.timing = screen.presenter.timing;
                self.presenter.swap = screen.presenter.swap.take();
                let estimate = screen.presenter.vblank_estimate();
                if let Some(notice) = notice {
                    self.report(notice);
                }
                self.hold_present(ticket, feedback);
                self.record_presented(feedback.submitted_ns, estimate);
                false
            }
            gl::Drawn::Stop(message) => {
                // Plain from here on, until it is chosen again or turned
                // back on from View.
                let preset = screen.preset;
                self.gl = None;
                self.restore_sdl(window);
                self.turn_off(preset, message);
                true
            }
        }
    }
    pub(super) fn draw(
        &mut self,
        window: &Window,
        size: [u32; 2],
        rect: Option<Rect>,
        frame: UiFrame,
        vsync: Vsync,
        ticket: Option<u64>,
    ) -> io::Result<bool> {
        self.present_screen_overlays();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.gl.is_some() {
            return Ok(self.draw_gl(window, size, rect, frame, vsync, ticket));
        }
        // A library can retain a running session. A debugger preview can
        // even use draw_source in the same rectangle as the game.
        let games = if self.game.is_some() && !self.session.in_library() {
            [
                rect.filter(|_| self.presenter.preview.is_none()),
                self.presenter.compare_rect,
            ]
        } else {
            [None; 2]
        };
        self.presenter.backend.set_hdr_game_viewports(games);
        self.presenter.timing_enabled = self.performance.is_some() || self.recording.is_some();
        // The rate the runtime was told, so only while the lock is granted.
        self.presenter.refresh_rate = self.game.as_ref().and_then(|game| game.display_rate);
        match self
            .presenter
            .draw(size, rect, frame, vsync, Some(&self.clock), None)
        {
            Ok(feedback) => {
                self.hold_present(ticket, feedback);
                self.record_presented(feedback.submitted_ns, self.presenter.vblank_estimate());
                Ok(false)
            }
            Err(DrawError::Surface(error)) => {
                self.diagnostic_as(
                    Level::Warn,
                    Area::Video,
                    format_args!("SDL renderer surface stopped: {error:?}"),
                );
                let _recovery = self.load_trace.step("gpu_device_recovery");
                // A failed begin may have discarded egui's texture deltas.
                // Recreate the canvas and requeue the atlas and slot preview.
                self.set_refresh(None)?;
                self.presenter.backend.invalidate(Loss::Device);
                let recovered = recover_renderer(
                    window,
                    &mut self.presenter.backend,
                    top_platform_sdl::RenderEvent::DeviceLost,
                    None,
                );
                self.diagnostic_as(
                    Level::Warn,
                    Area::Video,
                    format_args!("SDL renderer recovery: {recovered:?}"),
                );
                recovered?;
                self.bridge.reset_device(&mut self.presenter.painter);
                self.shell.reset_device();
                self.reset_viewer_textures();
                Ok(true)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Keep the acknowledgement of a picture that reached the window until
    /// the next event pump. A picture without a ticket is not waited for.
    pub(super) fn hold_present(&mut self, ticket: Option<u64>, feedback: PresentFeedback) {
        if let Some((game, ticket)) = self.game.as_ref().zip(ticket) {
            self.held_present = Some(HeldPresent {
                game: game.id,
                ticket,
                feedback,
            });
        }
    }

    /// The core waits for [`Self::release_present`], so the event loop must
    /// not sleep.
    pub(super) const fn holds_present(&self) -> bool {
        self.held_present.is_some()
    }

    /// Acknowledge the last picture, now that the controls pumped since its
    /// swap are published. The event loop calls this once per pass, right
    /// after its pump and before anything can skip the rest of the pass.
    ///
    /// The acknowledgement is dropped with the game it belongs to. One that
    /// the core no longer waits for (pause, load, a pacing change) is ignored
    /// there by its ticket.
    ///
    /// `events` are the pump's. A light gun's aim is published by the layout,
    /// which comes too late for this field, so it follows the pointer here.
    pub(super) fn release_present(&mut self, events: &[UiEvent]) {
        let Some(held) = self.held_present.take() else {
            return;
        };
        if let Some(game) = self.game.as_ref().filter(|game| game.id == held.game) {
            if let Some(aim) = self.gun_presses.moved(events)
                && !self.ui_owns_input()
            {
                self.input.set_gun(Some(aim));
            }
            // This fails only when the core thread has ended, for example on
            // a damaged state load sent after the swap. It waits for nothing
            // then, and its own event reports it.
            let _ = game.core.runtime.presented(held.ticket, held.feedback);
        }
    }

    pub(super) fn vsync_state(&self) -> (bool, bool) {
        self.game.as_ref().map_or((false, false), |game| {
            let status = game.core.runtime.status();
            let synced = game.display_rate.is_some() && status.pacing == PacingMode::Vsync;
            (synced, synced && !status.paused)
        })
    }

    pub(super) fn select_pacing(&mut self, window: &Window, drawable: bool) -> io::Result<()> {
        if self.compare.is_some() {
            // Two content rates cannot both lock to the display, so the
            // timer paces.
            return self.set_refresh(None);
        }
        // The Video page's VSync toggle (UX-A9): off, the timer paces, as
        // with no game. It applies at the next pass, without a restart.
        let wanted = self.config.settings.vsync;
        let candidate = self
            .game
            .as_ref()
            .filter(|_| drawable && wanted)
            .and_then(|game| {
                let content = game.core.runtime.status().content_rate?;
                let display = display_refresh(window)?;
                // SDL reports fixed refresh and has no VRR presentation capability.
                let interval = vsync_interval(self.window_caps(), display, content, false)?;
                Some((display, interval))
            });
        let supported =
            self.prepare_window_vsync(candidate.map_or(0, |(_, interval)| interval.get()));
        self.vsync_refused = candidate.is_some() && !supported;
        self.set_refresh(candidate.filter(|_| supported).map(|(display, _)| display))
    }

    /// What the presenter that has the window can do.
    fn window_caps(&self) -> BackendCaps {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(screen) = &self.gl {
            return screen.presenter.backend.caps();
        }
        self.presenter.backend.caps()
    }

    /// Ask the presenter that has the window to hold each picture for
    /// `interval` refreshes, zero for none. Whether it can.
    fn prepare_window_vsync(&mut self, interval: u32) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(screen) = &mut self.gl {
            return screen.presenter.backend.prepare_vsync(interval);
        }
        self.presenter.backend.prepare_vsync(interval)
    }

    /// Turn `VSync` on or off from the Video page: saved, and applied by
    /// [`Self::select_pacing`] on the next pass while the game runs.
    pub(super) fn set_vsync(&mut self, enabled: bool) {
        if self.config.settings.vsync != enabled {
            self.config.settings.vsync = enabled;
            if !enabled {
                self.vsync_refused = false;
            }
            self.save_config();
        }
    }

    /// Choose or clear the file of the custom preset: saved, and drawn at
    /// once when the preset is in effect. Choosing the same file again reads
    /// it again.
    pub(super) fn set_shader_file(&mut self, file: Option<PathBuf>) {
        self.config.settings.shader_file = file;
        self.save_config();
        if matches!(self.shader_off, Some((shading::CUSTOM, _))) {
            self.shader_off = None;
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            if self.builds.current() == Some(shading::CUSTOM) {
                self.builds.supersede();
                self.clear_compile_notice();
            }
            if let Some(screen) = &mut self.gl {
                screen.stale |= screen.preset == shading::CUSTOM;
            }
        }
    }

    /// Why the custom preset is not drawn, while it is the one in effect.
    fn shader_file_error(&self) -> Option<String> {
        if let Some((shading::CUSTOM, reason)) = &self.shader_off {
            return Some(reason.clone());
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(screen) = &self.gl
            && screen.preset == shading::CUSTOM
        {
            return screen.build_failure().map(str::to_owned);
        }
        None
    }

    /// The quick menu still shows the game. Back to library keeps its
    /// session alive but gives the window back to the global preferences.
    fn display_hdr_game(&self) -> Option<&str> {
        self.game
            .as_ref()
            .filter(|_| !self.session.in_library())
            .and_then(super::Running::hdr_key)
    }

    pub(super) fn display_hdr(&self) -> HdrSettings {
        self.config
            .settings
            .hdr_settings_for(self.display_hdr_game())
    }

    pub(super) fn hdr_output_note(&self) -> Option<String> {
        hdr_note(
            self.display_hdr(),
            self.shader_needs_sdr(),
            self.presenter.backend.hdr_status(),
        )
    }

    /// Keep the requested settings visible alongside the negotiated output.
    pub(super) fn video_page(&self) -> top_ui::settings::VideoPage {
        use top_runtime::config::{AUTO_HDR, HDR_PAPER_WHITE, HDR_PEAK};
        let config = &self.config.settings;
        let target = self.settings_window.game().filter(|key| {
            !self
                .game
                .as_ref()
                .is_some_and(|game| game.key == *key && game.hdr_key().is_none())
        });
        let game_hdr = target.map(|key| {
            let saved = config.game_options.get(key);
            let overridden = |field: &str| saved.is_some_and(|options| options.contains_key(field));
            top_ui::settings::GameHdr {
                settings: config.hdr_settings_for(Some(key)),
                mode_overridden: overridden(AUTO_HDR),
                paper_white_overridden: overridden(HDR_PAPER_WHITE),
                peak_overridden: overridden(HDR_PEAK),
            }
        });
        // The custom preset has its own error line on this page.
        let shader_off = self
            .shader_off
            .as_ref()
            .map(|(preset, _)| *preset)
            .filter(|preset| *preset != shading::CUSTOM);
        top_ui::settings::VideoPage {
            renderer: renderer_label(
                self.gl_active(),
                shader_off,
                self.presenter.backend.renderer_name(),
            ),
            vsync: self.config.settings.vsync,
            vsync_note: vsync_note(
                self.config.settings.vsync,
                self.compare.is_some(),
                self.vsync_refused,
            ),
            hdr: config.hdr_settings(),
            game_hdr,
            hdr_note: if target.is_none() || target == self.display_hdr_game() {
                self.hdr_output_note()
            } else {
                None
            },
            shader_file: Some(top_ui::settings::ShaderFilePage {
                path: self
                    .config
                    .settings
                    .shader_file
                    .as_ref()
                    .map(|path| path.display().to_string()),
                error: self.shader_file_error(),
            }),
        }
    }

    pub(super) fn set_refresh(&mut self, display: Option<Ratio>) -> io::Result<()> {
        if let Some(game) = &mut self.game
            && game.display_rate != display
        {
            game.core.runtime.set_vsync(display)?;
            game.display_rate = display;
        }
        Ok(())
    }
}

pub(super) fn hdr_note(settings: HdrSettings, shader: bool, status: HdrStatus) -> Option<String> {
    if settings.mode == AutoHdrMode::Off {
        return None;
    }
    if shader {
        return Some(t!("option-auto-hdr-shader"));
    }
    let white = settings
        .paper_white_nits
        .map_or(DEFAULT_PAPER_WHITE_NITS, f32::from);
    let limited = settings
        .peak_nits
        .is_some_and(|nits| f32::from(nits) <= white);
    let headroom = (f64::from(status.headroom) * 100.0).round() / 100.0;
    Some(match status.output {
        HdrOutputSpace::Sdr if limited => t!("option-auto-hdr-limit"),
        HdrOutputSpace::Sdr => t!("option-auto-hdr-sdr"),
        HdrOutputSpace::ExtendedLinear => t!("option-auto-hdr-linear", headroom = headroom),
        HdrOutputSpace::Hdr10Pq => t!("option-auto-hdr-pq", headroom = headroom),
    })
}

/// What draws the picture, for the Video page: the `gl` presenter while a
/// shader preset is on, SDL's renderer otherwise, and SDL as a fallback
/// when a preset was turned off because OpenGL failed. `sdl` is SDL's
/// renderer name, when it has a surface.
pub(super) fn renderer_label(
    gl_active: bool,
    shader_off: Option<&str>,
    sdl: Option<&str>,
) -> String {
    let renderer = sdl.unwrap_or("SDL").to_owned();
    if gl_active {
        t!("settings-video-renderer-gl")
    } else if let Some(preset) = shader_off {
        t!(
            "settings-video-renderer-fallback",
            renderer = renderer,
            preset = preset.to_owned()
        )
    } else {
        t!("settings-video-renderer-sdl", renderer = renderer)
    }
}

/// Why `VSync` is not locking the picture, if it is on but cannot.
pub(super) fn vsync_note(enabled: bool, timer_paced: bool, refused: bool) -> Option<String> {
    if !enabled {
        None
    } else if timer_paced {
        Some(t!("settings-video-vsync-timer"))
    } else if refused {
        Some(t!("settings-video-vsync-unsupported"))
    } else {
        None
    }
}

pub(super) fn content_period(rate: Option<Ratio>) -> Duration {
    rate.and_then(|rate| {
        let nanos =
            u128::from(rate.denominator.get()) * 1_000_000_000 / u128::from(rate.numerator).max(1);
        u64::try_from(nanos).ok().map(Duration::from_nanos)
    })
    .unwrap_or(Duration::from_micros(16_683))
}
