// SPDX-License-Identifier: MPL-2.0
use std::io;

use top_gfx::{
    FramePacket, FrameParams, FrameRef, GfxBackend, GfxError, OwnedFrame, Picture, PresentFeedback,
    PresentRequest, ReadTarget, Rect, Rotation, ShaderChain, SourceRef, SurfaceConfig,
    SurfaceEvent, Vsync,
};
use top_runtime::{AudioBand, AudioConfig, Clock, FrameReceiver, Status};
use top_ui::{
    Painter, UiFrame,
    screen_overlay::{Film, Sheet},
    shell::{self, GameVideo, ShellStatus, SpeedBand, SpeedReading},
};

#[derive(Debug)]
pub(crate) enum DrawError {
    Surface(SurfaceEvent),
    Graphics(GfxError),
}

impl From<DrawError> for io::Error {
    fn from(error: DrawError) -> Self {
        match error {
            DrawError::Surface(event) => Self::other(format!("presenter surface: {event:?}")),
            DrawError::Graphics(error) => Self::other(error),
        }
    }
}

use top_runtime::performance::{Callbacks, Hooks, Stage};

#[derive(Clone, Copy)]
pub(crate) struct ShotMarker {
    pub point: Option<[f32; 2]>,
    pub start: bool,
    pub created: std::time::Instant,
}

impl ShotMarker {
    fn primitive(self, clip: Rect, scale: f32) -> top_ui::ClippedPrimitive {
        let age = self.created.elapsed().as_secs_f32() / 0.3;
        if self.start {
            top_ui::gun_start_marker(self.point, clip, scale, age)
        } else {
            top_ui::gun_shot_marker(self.point, clip, scale, age)
        }
    }
}

/// Select a half of the composite without copying its rows. The core's
/// pitch still spans both seats and the renderer reads only the visible width.
fn gg_view(mut frame: FrameRef<'_>, view: top_ui::shell::GgView) -> FrameRef<'_> {
    use top_ui::shell::GgView;
    if view == GgView::SideBySide
        || [frame.width, frame.height] != [320, 144]
        || frame.format != top_host_api::PixelFormat::Xrgb8888
    {
        return frame;
    }
    frame.width /= 2;
    frame.aspect.numerator /= 2;
    if view == GgView::BOnly {
        frame.pixels = &frame.pixels[(frame.width * 4) as usize..];
    }
    frame
}

/// Presentation-only 304-px horizontal crop for Neo Geo AES/MVS frames
/// (ADR-0005: trims 8 px per side without touching the core raster or timing).
/// `aspect` is preserved at 4:3 (arcade CRT display aspect ratio).
fn neogeo_view(mut frame: FrameRef<'_>, crop_304: bool) -> FrameRef<'_> {
    if !crop_304
        || frame.width != 320
        || !matches!(frame.height, 224 | 256)
        || frame.format != top_host_api::PixelFormat::Xrgb8888
    {
        return frame;
    }
    frame.pixels = &frame.pixels[(8 * 4)..];
    frame.width = 304;
    frame
}

/// The shape `view` has on screen once turned. On its side, its width and
/// height change places. `lines` is its height for integer scaling.
fn turned_video(view: FrameRef<'_>, rotation: Rotation, lines: u32) -> GameVideo {
    if !matches!(rotation, Rotation::R90 | Rotation::R270) {
        return GameVideo {
            aspect: view.aspect,
            native_height: lines,
        };
    }
    GameVideo {
        aspect: top_host_api::Ratio {
            numerator: view.aspect.denominator.get(),
            denominator: std::num::NonZeroU64::new(view.aspect.numerator)
                .unwrap_or(std::num::NonZeroU64::MIN),
        },
        native_height: view.width,
    }
}

/// Keep a mailbox packet's picture in `picture`, recycling the one it
/// replaces. Returns whether the picture changed, and the packet's ticket.
fn keep_packet(
    picture: &mut Picture,
    frames: &mut FrameReceiver,
    packet: Option<(FramePacket, Option<u64>)>,
) -> (bool, Option<u64>) {
    match packet {
        Some((FramePacket::Software(frame), ticket)) => {
            if let Some(previous) = picture.set(Some(frame)) {
                frames.recycle(previous);
            }
            (true, ticket)
        }
        Some((FramePacket::Blank, ticket)) => {
            let previous = picture.set(None);
            let changed = previous.is_some();
            if let Some(frame) = previous {
                frames.recycle(frame);
            }
            (changed, ticket)
        }
        Some((_, ticket)) => (false, ticket),
        None => (false, None),
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent presentation switches.
pub(crate) struct Presenter<B> {
    pub load_trace: crate::load_trace::Trace,
    pub defer_load_finish: bool,
    pub profiling: Option<Callbacks>,
    pub timing_enabled: bool,
    pub timing: top_gfx::PresentTiming,
    /// Backend return time and whether this swap included the game picture.
    pub swap: Option<(std::time::Duration, bool)>,
    pub field_timing: Option<top_runtime::performance::FieldTiming>,
    /// The input behind the picture about to be drawn for the first time.
    pub field_input: Option<top_runtime::performance::latency::FieldInput>,

    pub backend: B,
    pub painter: Painter,
    pub picture: Picture,
    pub dither_geometry: Option<top_host_api::GunGeometry>,
    /// For a picture that another presenter keeps, as for the geometry.
    pub dither_row_step: Option<u32>,
    pub dither_system: Option<top_content::Family>,
    pub dither: top_gfx::dither::Mode,
    pub interlace: top_gfx::deinterlace::Interlace,
    pub mars_view: top_host_api::S32xView,
    pub gg_view: top_ui::shell::GgView,
    pub neogeo_crop_304: bool,
    /// Active source frame rotation reported by the session (hosted libretro cores).
    pub video_rotation: Rotation,
    /// Active source frame rotation for the compare view's second screen.
    pub compare_rotation: Rotation,
    /// Presentation-only palette preview. Capture paths always redraw `picture`.
    pub preview: Picture,
    pub external_preview: bool,
    pub crosshair: Option<([f32; 2], Rect)>,
    pub shot_marker: Option<(ShotMarker, Rect)>,
    /// The compare view is open: both pictures draw plain, with no preset
    /// and no dithering, from its first pass (issue #291).
    pub compare_active: bool,
    /// The compare view's second picture, drawn plain into `compare_rect`.
    pub compare: Picture,
    pub compare_rect: Option<Rect>,
    /// The player's sheets over the picture and over the compare view's
    /// second one (ADR-0074). Captures never read them.
    pub sheets: [Option<Sheet>; 2],
    films: [Film; 2],
    #[cfg(test)]
    clean_ui: Option<(Vec<top_ui::ClippedPrimitive>, f32, Option<Rect>)>,
    size: [u32; 2],
    pub shader: Option<Box<dyn ShaderChain>>,
    /// The refresh rate the display announces, while the picture is locked
    /// to it. `None` on the timer: the cadence below is forgotten.
    pub refresh_rate: Option<top_gfx::Ratio>,
    /// The cadence of synchronized presentations, validated from the times
    /// they came back on the runtime's clock (issue 1011).
    refresh: top_gfx::RefreshPredictor,
    /// Whether a validated estimate is sent to the runtime as the next
    /// vblank, which turns its frame delay on. Off: no platform's phase
    /// between a return and the display is measured yet
    /// (`top_gfx::refresh`), so every pass keeps the fallback it had.
    pub vblank_estimates: bool,
}

impl<B: GfxBackend> Presenter<B> {
    pub fn new(backend: B) -> Self {
        top_runtime::thread_priority::interactive();
        Self {
            backend,
            load_trace: crate::load_trace::Trace::default(),
            defer_load_finish: false,
            profiling: None,
            timing_enabled: false,
            timing: top_gfx::PresentTiming::default(),
            swap: None,
            field_timing: None,
            field_input: None,
            painter: Painter::default(),
            picture: Picture::default(),
            dither_geometry: None,
            dither_row_step: None,
            dither_system: None,
            dither: top_gfx::dither::Mode::Off,
            interlace: top_gfx::deinterlace::Interlace::Single,
            mars_view: top_host_api::S32xView::default(),
            gg_view: top_ui::shell::GgView::default(),
            neogeo_crop_304: false,
            video_rotation: Rotation::R0,
            compare_rotation: Rotation::R0,
            preview: Picture::default(),
            external_preview: false,
            crosshair: None,
            shot_marker: None,
            compare_active: false,
            compare: Picture::default(),
            compare_rect: None,
            sheets: [None, None],
            films: Default::default(),
            #[cfg(test)]
            clean_ui: None,
            size: [0; 2],
            shader: None,
            refresh_rate: None,
            refresh: top_gfx::RefreshPredictor::default(),
            vblank_estimates: false,
        }
    }

    /// The compare view shows the native fields of both games.
    pub const fn interlace_shown(&self) -> top_gfx::deinterlace::Interlace {
        if self.compare_active {
            top_gfx::deinterlace::Interlace::Single
        } else {
            self.interlace
        }
    }

    pub fn take(&mut self, frames: &mut FrameReceiver) -> (bool, Option<u64>) {
        self.take_timed(frames, None)
    }

    pub fn take_timed(
        &mut self,
        frames: &mut FrameReceiver,
        clock: Option<&dyn Clock>,
    ) -> (bool, Option<u64>) {
        let packet = frames.take_timed(clock);
        if let Some((frame, _)) = &packet {
            self.field_timing = frames
                .timing
                .take()
                .filter(|_| matches!(frame, FramePacket::Software(_)));
            self.field_input = frames.input.take();
        }
        keep_packet(&mut self.picture, frames, packet)
    }

    /// Take the compare view's newest second picture. Its session runs on
    /// the timer, so no packet carries a ticket to acknowledge.
    pub fn take_compare(&mut self, frames: &mut FrameReceiver) -> bool {
        let packet = frames.take_for_present();
        keep_packet(&mut self.compare, frames, packet).0
    }

    pub fn compare_video(&self) -> Option<GameVideo> {
        self.compare.as_ref().map(|picture| {
            turned_video(
                picture.as_frame(),
                self.compare_rotation,
                picture.integer_lines(),
            )
        })
    }

    pub fn game_video(&self) -> Option<GameVideo> {
        self.picture.as_ref().map(|picture| {
            let view = neogeo_view(
                gg_view(picture.as_frame(), self.gg_view),
                self.neogeo_crop_304,
            );
            turned_video(view, self.video_rotation, picture.integer_lines())
        })
    }

    fn dither_settings(&self, source: FrameRef<'_>) -> top_gfx::dither::Dither {
        let mut settings = top_gfx::dither::Dither::displayed(
            if self.preview.is_some() || self.external_preview || self.compare_active {
                top_gfx::dither::Mode::Off
            } else {
                self.dither
            },
            source.width,
            self.dither_geometry
                .or_else(|| self.picture.as_ref().and_then(|p| p.gun_geometry)),
            (self.dither_system == Some(top_content::Family::S32x)).then_some(self.mars_view),
        );
        if [source.width, source.height] == [320, 144]
            && self.gg_view == top_ui::shell::GgView::SideBySide
        {
            settings.panes = 2;
        }
        settings.row_step = self
            .dither_row_step
            .or_else(|| self.picture.as_ref().map(OwnedFrame::row_step))
            .unwrap_or(1);
        settings
    }

    /// Draw the picture, or `source` in its place, then the UI. The
    /// desktop's `gl` presenter draws the SDL presenter's picture (Q88).
    pub fn draw(
        &mut self,
        size: [u32; 2],
        rect: Option<Rect>,
        ui: UiFrame,
        vsync: Vsync,
        clock: Option<&dyn Clock>,
        source: Option<FrameRef<'_>>,
    ) -> Result<PresentFeedback, DrawError> {
        self.backend.set_timing_enabled(self.timing_enabled);
        let start = self.timing_enabled.then(std::time::Instant::now);
        let picture = self.profiling.map(|h| h.scope(Stage::Presentation));
        if size != self.size {
            let _surface = self.load_trace.step("surface_resize_configure");
            self.backend
                .configure_surface(&SurfaceConfig { size })
                .map_err(DrawError::Graphics)?;
            self.size = size;
        }
        let game_frame = !self.external_preview
            && self.preview.is_none()
            && (source.is_some() || self.picture.is_some())
            && rect.is_some();
        let begin_span = self
            .load_trace
            .step_once(if game_frame && self.defer_load_finish {
                "interim_video_begin_frame"
            } else if game_frame {
                "video_begin_frame"
            } else {
                "loading_ui_begin_frame"
            });
        let mut frame = self.backend.begin_frame().map_err(DrawError::Surface)?;
        drop(begin_span);
        // A caller's own pixels have no identity, so they are always read.
        let stored = source.is_none().then(|| {
            if self.preview.is_some() {
                &self.preview
            } else {
                &self.picture
            }
        });
        let source = source.or_else(|| stored?.as_ref().map(OwnedFrame::as_frame));
        let covered = rect.filter(|_| game_frame);
        if let Some((source, dst)) = source.zip(rect) {
            let _source = self
                .load_trace
                .step_once(if game_frame && self.defer_load_finish {
                    "interim_video_texture_upload_and_draw"
                } else if game_frame {
                    "video_texture_upload_and_draw"
                } else {
                    "preview_texture_upload_and_draw"
                });
            let source = neogeo_view(gg_view(source, self.gg_view), self.neogeo_crop_304);
            let content = stored.and_then(|picture| picture.content(source));
            let dither = self.dither_settings(source);
            // Compare draws both pictures plain: the same path on both sides,
            // and a preset's history belongs to one source (issue #291).
            let shader = if self.compare_active {
                None
            } else {
                self.shader.as_deref_mut()
            };
            self.backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(source),
                    dst,
                    shader,
                    &FrameParams {
                        rotation: self.video_rotation,
                        dither,
                        content,
                    },
                )
                .map_err(DrawError::Graphics)?;
        }
        self.draw_sheet(&mut frame, 0, covered)?;
        self.draw_compare(&mut frame)?;
        drop(picture);
        #[cfg(test)]
        {
            self.clean_ui = (self.crosshair.is_some()
                || self.shot_marker.is_some()
                || self.preview.is_some()
                || self.external_preview)
                .then(|| (ui.meshes.clone(), ui.pixels_per_point, rect));
        }
        let encode = start.map(|t| t.elapsed()).unwrap_or_default();
        let painter_start = self.timing_enabled.then(std::time::Instant::now);
        let painter_span = self
            .load_trace
            .step_once(if game_frame && self.defer_load_finish {
                "interim_ui_texture_upload_and_draw"
            } else if game_frame {
                "ui_texture_upload_and_draw"
            } else {
                "loading_ui_texture_upload_and_draw"
            });
        self.paint_ui(&mut frame, ui)?;
        drop(painter_span);
        let encode = encode
            + painter_start
                .map(|start| start.elapsed())
                .unwrap_or_default();
        self.present_frame(frame, vsync, clock, encode, game_frame)
    }

    /// The compare view's second picture, plain (issue #291).
    fn draw_compare(&mut self, frame: &mut top_gfx::FrameCtx) -> Result<(), DrawError> {
        let Some((second, dst)) = self.compare.as_ref().zip(self.compare_rect) else {
            return self.draw_sheet(frame, 1, None);
        };
        let source = second.as_frame();
        self.backend
            .draw_source(
                frame,
                SourceRef::Software(source),
                dst,
                None,
                &FrameParams {
                    rotation: self.compare_rotation,
                    content: self.compare.content(source),
                    dither: top_gfx::dither::Dither::displayed(
                        top_gfx::dither::Mode::Off,
                        source.width,
                        second.gun_geometry,
                        None,
                    ),
                },
            )
            .map_err(DrawError::Graphics)?;
        self.draw_sheet(frame, 1, Some(dst))
    }

    /// The player's sheet over the picture drawn at `picture` (ADR-0074).
    fn draw_sheet(
        &mut self,
        frame: &mut top_gfx::FrameCtx,
        side: usize,
        picture: Option<Rect>,
    ) -> Result<(), DrawError> {
        self.films[side]
            .paint(
                &mut self.backend,
                frame,
                picture.zip(self.sheets[side].as_ref()),
            )
            .map_err(DrawError::Graphics)
    }

    fn present_frame(
        &mut self,
        frame: top_gfx::FrameCtx,
        vsync: Vsync,
        clock: Option<&dyn Clock>,
        encode: std::time::Duration,
        game_frame: bool,
    ) -> Result<PresentFeedback, DrawError> {
        let end = self.timing_enabled.then(std::time::Instant::now);
        let _present = self.profiling.map(|h| {
            h.scope(if vsync == Vsync::On {
                Stage::Idle
            } else {
                Stage::Presentation
            })
        });
        let present_span = self
            .load_trace
            .step_once(if game_frame && self.defer_load_finish {
                "interim_present_submit_and_wait"
            } else if game_frame {
                "present_submit_and_wait"
            } else {
                "loading_ui_present"
            });
        let submitted_ns = clock.and_then(|clock| clock.now().as_nanos().try_into().ok());
        let presented = self.backend.end_frame(frame, PresentRequest { vsync });
        let returned = clock.map(Clock::now);
        let returned_ns = returned.and_then(|at| u64::try_from(at.as_nanos()).ok());
        // A cadence is kept only across synchronized presentations that
        // came back, each with a time, a rate and a swap plan. Anything
        // else (the timer, a lost surface, a backend that cannot say, no
        // clock) forgets it.
        match (
            presented.is_ok() && vsync == Vsync::On,
            returned_ns,
            self.refresh_rate,
            self.backend.synced_present(),
        ) {
            (true, Some(returned_ns), Some(rate), Some(plan)) => {
                self.refresh.returned(returned_ns, rate, plan);
            }
            _ => self.refresh.reset(),
        }
        let mut feedback = presented.map_err(DrawError::Surface)?;
        self.swap = returned.map(|at| (at, game_frame));
        if self.vblank_estimates {
            feedback.next_vblank_ns = self.vblank_estimate();
        }
        drop(present_span);
        if game_frame {
            self.load_trace.presented(self.defer_load_finish);
        }
        self.timing = self
            .backend
            .present_timing()
            .unwrap_or(top_gfx::PresentTiming {
                drawable: None,
                encode: std::time::Duration::ZERO,
                submit: end.map(|t| t.elapsed()).unwrap_or_default(),
            });
        self.timing.encode += encode;
        feedback.submitted_ns = submitted_ns;
        Ok(feedback)
    }

    /// The validated estimate of when the next field must be submitted, on
    /// the runtime's clock. `None` on the timer and until the cadence of
    /// synchronized presentations is proven (`top_gfx::refresh`).
    pub fn vblank_estimate(&self) -> Option<u64> {
        self.refresh.next_boundary_ns()
    }

    fn paint_ui(&mut self, frame: &mut top_gfx::FrameCtx, ui: UiFrame) -> Result<(), DrawError> {
        self.painter
            .paint(
                &mut self.backend,
                frame,
                ui.pixels_per_point,
                ui.textures,
                &ui.meshes,
                |message| crate::diagnostic_log::stderr!("topemu: {message}"),
            )
            .map_err(DrawError::Graphics)?;
        if let Some((point, clip)) = self.crosshair {
            self.painter
                .paint(
                    &mut self.backend,
                    frame,
                    ui.pixels_per_point,
                    top_ui::TexturesDelta::default(),
                    &[top_ui::gun_crosshair(point, clip, ui.pixels_per_point)],
                    |message| crate::diagnostic_log::stderr!("topemu: {message}"),
                )
                .map_err(DrawError::Graphics)?;
        }
        if let Some((marker, clip)) = self.shot_marker {
            self.painter
                .paint(
                    &mut self.backend,
                    frame,
                    ui.pixels_per_point,
                    top_ui::TexturesDelta::default(),
                    &[marker.primitive(clip, ui.pixels_per_point)],
                    |message| crate::diagnostic_log::stderr!("topemu: {message}"),
                )
                .map_err(DrawError::Graphics)?;
        }
        Ok(())
    }

    fn composed_rgb(&mut self) -> io::Result<Vec<u8>> {
        let [width, height] = self.size;
        let mut rgba = vec![0; width as usize * height as usize * 4];
        self.backend
            .read_back(ReadTarget::Composed, &mut rgba)
            .map_err(io::Error::other)?;
        let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
        for pixel in rgba.as_chunks::<4>().0 {
            rgb.extend_from_slice(&pixel[..3]);
        }
        Ok(rgb)
    }

    /// Redraw the composed window without the presentation-only gun overlays.
    /// A GL presenter borrows the SDL presenter's source picture here too.
    #[cfg(test)]
    pub fn clean_crosshair(&mut self, source: Option<FrameRef<'_>>) -> io::Result<()> {
        let Some((meshes, scale, rect)) = &self.clean_ui else {
            return Ok(());
        };
        let mut frame = self
            .backend
            .begin_frame()
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        let source = source.or_else(|| self.picture.as_ref().map(OwnedFrame::as_frame));
        if let Some((source, rect)) = source.zip(*rect) {
            let dither = self.dither_settings(source);
            self.backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(source),
                    rect,
                    self.shader.as_deref_mut(),
                    &FrameParams {
                        rotation: self.video_rotation,
                        dither,
                        content: None,
                    },
                )
                .map_err(io::Error::other)?;
        }
        self.painter
            .paint(
                &mut self.backend,
                &mut frame,
                *scale,
                top_ui::TexturesDelta::default(),
                meshes,
                |_| {},
            )
            .map_err(io::Error::other)?;
        self.backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        Ok(())
    }

    /// Encode the latest core picture at its native size, without UI or shaders.
    pub fn capture_png(&self) -> io::Result<Vec<u8>> {
        let picture = self
            .picture
            .as_ref()
            .ok_or_else(|| io::Error::other("no core video frame to capture"))?;
        Self::encode_picture(picture, self.gg_view, self.video_rotation)
    }

    pub(crate) fn encode_picture(
        picture: &OwnedFrame,
        view: top_ui::shell::GgView,
        rotation: Rotation,
    ) -> io::Result<Vec<u8>> {
        let (size, rgb) = Self::native_rgb(picture, view, rotation)?;
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, size[0], size[1]);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&rgb)?;
        writer.finish()?;
        Ok(bytes)
    }

    /// The core picture at its native size, as packed RGB rows.
    pub(crate) fn native_rgb(
        picture: &OwnedFrame,
        view: top_ui::shell::GgView,
        rotation: Rotation,
    ) -> io::Result<([u32; 2], Vec<u8>)> {
        let mut source = gg_view(picture.as_frame(), view);
        let mut size = [source.width, source.height];
        if let Some(geometry) = picture.gun_geometry {
            // MD's mixed dot clocks can require a fine presentation grid.
            // Sample its active rectangle at the session's native beam size.
            let [x, y, width, height] = geometry.active;
            let bytes_per_pixel = match source.format {
                top_host_api::PixelFormat::Xrgb8888 => 4,
                _ => 2,
            };
            let offset = y as usize * source.pitch as usize + x as usize * bytes_per_pixel;
            source.pixels = &source.pixels[offset..];
            source.width = width;
            source.height = height;
            let [width, height] = geometry.beam.map(u32::from);
            size = [width, height * picture.row_step()];
        }
        if matches!(rotation, Rotation::R90 | Rotation::R270) {
            size.swap(0, 1);
        }
        let mut backend = top_gfx::reference::Reference::default();
        backend
            .configure_surface(&SurfaceConfig { size })
            .map_err(io::Error::other)?;
        let mut frame = backend
            .begin_frame()
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        backend
            .draw_source(
                &mut frame,
                SourceRef::Software(source),
                Rect {
                    x: 0,
                    y: 0,
                    width: size[0],
                    height: size[1],
                },
                None,
                &FrameParams {
                    rotation,
                    ..FrameParams::default()
                },
            )
            .map_err(io::Error::other)?;
        backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        let mut rgba = vec![0; size[0] as usize * size[1] as usize * 4];
        backend
            .read_back(ReadTarget::Composed, &mut rgba)
            .map_err(io::Error::other)?;
        let rgb: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| p[..3].iter().copied())
            .collect();
        Ok((size, rgb))
    }

    #[cfg(test)]
    pub fn screenshot_png(&mut self) -> io::Result<Vec<u8>> {
        let pixels = self.composed_rgb()?;
        let [width, height] = self.size;
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
        Ok(bytes)
    }

    pub fn screenshot(&mut self) -> io::Result<Vec<u8>> {
        let rgb = self.composed_rgb()?;
        let [width, height] = self.size;
        let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
        ppm.extend_from_slice(&rgb);
        Ok(ppm)
    }
}

fn movie_reading(movie: top_runtime::movie::MovieStatus) -> shell::MovieReading {
    use top_runtime::movie::{MovieMode, Outcome};
    shell::MovieReading {
        mode: match movie.mode {
            MovieMode::Editing => shell::MovieMode::Editing,
            MovieMode::Recording => shell::MovieMode::Recording,
            MovieMode::Playing => shell::MovieMode::Playing,
            MovieMode::Ended => shell::MovieMode::Ended,
        },
        turn: movie.turn,
        end: movie.end,
        rerecords: movie.rerecords,
        tainted: movie.tainted,
        unchecked: movie.unchecked,
        diverged: matches!(movie.outcome, Some(Outcome::Diverged { .. })),
    }
}

/// How the machine's own sound does, whoever hears it.
pub(crate) fn shell_audio(status: &Status) -> shell::AudioState {
    shell::AudioState {
        band: match status.audio.band {
            AudioBand::Dynamic | AudioBand::Muted => shell::AudioBand::Dynamic,
            AudioBand::PitchChanging => shell::AudioBand::PitchChanging,
            AudioBand::Recovering => shell::AudioBand::Recovering,
            AudioBand::SpeedingUp => shell::AudioBand::SpeedingUp,
        },
        muted: status.paused || !status.audio.primed || status.audio.band == AudioBand::Muted,
    }
}

#[allow(clippy::cast_precision_loss)] // A display reading rounded to tenths of a second.
pub(crate) fn shell_status<'a>(
    status: &Status,
    audio: AudioConfig,
    backend: &'a str,
    fired_hacks: &'a [(&'a str, &'a str)],
) -> ShellStatus<'a> {
    let band = if status.speed >= audio.dynamic_threshold {
        SpeedBand::Full
    } else {
        SpeedBand::Slow
    };
    ShellStatus {
        wswan_panel: status.wswan_panel,
        mars_view: None,
        sms_vdp: false,
        keypad: false,
        console_panel: false,
        start_buttons: None,
        start_keys: None,
        stick_calibration: false,
        loose_cartridge: false,
        no_disc: false,
        patched_rom: false,
        record_movie: None,
        record_movie_start: None,
        can_play_movie: false,
        movie: status.movie.map(movie_reading),
        can_link_handhelds: false,
        can_link_gg: false,
        linked_gg: None,
        cd: None,
        mdplus: None,
        pce_saves: [false; 3],
        ereader: false,
        memory_cards: false,
        clock: false,
        saves_detached: false,
        recording_seconds: None,
        speed: (!status.paused).then_some(SpeedReading {
            ratio: status.speed,
            band,
        }),
        video_backend: Some(backend),
        video_fallback: false,
        audio: Some(shell_audio(status)),
        save_failures: status.save_failures,
        integrity: status.integrity,
        events_open: false,
        audio_enhanced: status.audio_enhanced,
        rewind_fields: status.rewind_fields,
        rewind_seconds: status.rewind_seconds(),
        rewind_memory_limited: status.rewind_memory_limited,
        rewinding: status.rewinding,
        rejoining: false,
        waiting: false,
        fast_forward: status
            .fast_forward
            .map(top_runtime::FastForwardSpeed::multiplier),
        debugger_armed: status.debugger_armed,
        fired_hacks,
        achievements: None,
        hosted_core: None,
        board: None,
        shader_off: None,
    }
}

#[cfg(test)]
mod refresh_tests {
    use super::*;
    use std::num::NonZeroU64;
    use top_gfx::reference::Reference;

    /// Issue 1011: a presenter that cannot say how it used the display
    /// keeps the fallback. No estimate is made, and none reaches the
    /// runtime even when estimates are turned on.
    #[test]
    fn a_backend_without_a_swap_plan_sends_no_vblank_estimate() {
        let mut presenter = Presenter::new(Reference::default());
        presenter.vblank_estimates = true;
        presenter.refresh_rate = Some(top_gfx::Ratio {
            numerator: 60,
            denominator: NonZeroU64::MIN,
        });
        let mut bridge = top_ui::UiBridge::default();
        let input = top_ui::UiInput {
            size: [64, 64],
            scale: 1.,
            time: 0.,
            focused: true,
        };
        for _ in 0..2 * top_gfx::refresh::WINDOW {
            let frame = bridge.run(input, [], |ui| {
                ui.label("Test");
            });
            let feedback = presenter
                .draw([64, 64], None, frame, Vsync::Off, None, None)
                .unwrap();
            assert_eq!(feedback.next_vblank_ns, None);
            assert_eq!(presenter.vblank_estimate(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_band_uses_configured_threshold_without_audio_hysteresis() {
        let config = AudioConfig {
            dynamic_threshold: 0.96,
            ..AudioConfig::default()
        };
        for (speed, expected) in [
            (0.96, SpeedBand::Full),
            (0.82, SpeedBand::Slow),
            (0.50, SpeedBand::Slow),
        ] {
            let model = shell_status(
                &Status {
                    speed,
                    ..Status::default()
                },
                config,
                "Reference",
                &[],
            );
            assert_eq!(model.speed.unwrap().band, expected);
            assert!(matches!(
                model.audio.unwrap().band,
                shell::AudioBand::Dynamic
            ));
        }
    }

    #[test]
    fn slow_playback_is_audible_on_the_status_bar() {
        let config = AudioConfig::default();
        for speed in [0.80, 0.50] {
            let status = Status {
                speed,
                audio: top_runtime::AudioStatus {
                    band: AudioBand::PitchChanging,
                    primed: true,
                    ..top_runtime::AudioStatus::default()
                },
                ..Status::default()
            };
            let model = shell_status(&status, config, "Reference", &[]);
            assert_eq!(model.speed.unwrap().band, SpeedBand::Slow);
            let audio = model.audio.unwrap();
            assert_eq!(audio.band, shell::AudioBand::PitchChanging);
            assert!(!audio.muted);
        }
    }
}

#[cfg(test)]
mod turned_video_tests {
    use super::*;
    use std::num::NonZeroU64;

    const PIXELS: [u8; 8 * 2 * 4] = [0; 8 * 2 * 4];

    fn view(numerator: u64) -> FrameRef<'static> {
        FrameRef {
            pixels: &PIXELS,
            width: 8,
            height: 2,
            pitch: 32,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator,
                denominator: NonZeroU64::new(3).unwrap(),
            },
            field: None,
        }
    }

    fn shape(video: GameVideo) -> (u64, u64, u32) {
        let aspect = video.aspect;
        (
            aspect.numerator,
            aspect.denominator.get(),
            video.native_height,
        )
    }

    #[test]
    fn a_picture_on_its_side_swaps_width_and_height() {
        for (rotation, numerator, expected) in [
            (Rotation::R0, 4, (4, 3, 5)),
            (Rotation::R90, 4, (3, 4, 8)),
            (Rotation::R180, 4, (4, 3, 5)),
            (Rotation::R270, 4, (3, 4, 8)),
            // No ratio can be turned over from zero: the divisor becomes 1.
            (Rotation::R0, 0, (0, 3, 5)),
            (Rotation::R90, 0, (3, 1, 8)),
            (Rotation::R180, 0, (0, 3, 5)),
            (Rotation::R270, 0, (3, 1, 8)),
        ] {
            let video = turned_video(view(numerator), rotation, 5);
            assert_eq!(shape(video), expected, "{rotation:?}, {numerator}/3");
        }
    }

    #[test]
    fn each_compare_screen_has_the_shape_of_its_own_rotation() {
        let mut presenter = Presenter::new(top_gfx::reference::Reference::default());
        presenter.picture.set(Some(view(4).into()));
        presenter.compare.set(Some(view(4).into()));
        let (flat, side) = ((4, 3, 2), (3, 4, 8));
        for (one, two, expected) in [
            (Rotation::R0, Rotation::R90, [flat, side]),
            (Rotation::R270, Rotation::R0, [side, flat]),
        ] {
            presenter.video_rotation = one;
            presenter.compare_rotation = two;
            let videos = [presenter.game_video(), presenter.compare_video()];
            assert_eq!(videos.map(|video| shape(video.unwrap())), expected);
        }
    }
}

#[cfg(test)]
mod gun_overlay_tests {
    use super::*;
    use std::num::NonZeroU64;
    use top_gfx::reference::Reference;

    #[test]
    fn crosshair_is_presented_but_clean_capture_matches_the_picture() {
        let mut presenter = Presenter::new(Reference::default());
        let pixels = vec![0x44; 64 * 64 * 4];
        presenter.picture.set(Some(
            FrameRef {
                pixels: &pixels,
                width: 64,
                height: 64,
                pitch: 256,
                format: top_host_api::PixelFormat::Xrgb8888,
                aspect: top_host_api::Ratio {
                    numerator: 1,
                    denominator: NonZeroU64::MIN,
                },
                field: None,
            }
            .into(),
        ));
        let mut bridge = top_ui::UiBridge::default();
        let input = top_ui::UiInput {
            size: [64, 64],
            scale: 1.,
            time: 0.,
            focused: true,
        };
        let rect = Rect {
            x: 0,
            y: 0,
            width: 64,
            height: 64,
        };
        for _ in 0..2 {
            let frame = bridge.run(input, [], |ui| {
                ui.label("Test");
            });
            presenter
                .draw([64, 64], Some(rect), frame, Vsync::Off, None, None)
                .unwrap();
        }
        let baseline = presenter.screenshot_png().unwrap();
        for (point, start) in [
            (Some([40., 40.]), false),
            (None, false),
            (Some([40., 40.]), true),
            (None, true),
        ] {
            // Marker alone must use clean capture even with crosshair off.
            presenter.shot_marker = Some((
                ShotMarker {
                    point,
                    start,
                    created: std::time::Instant::now(),
                },
                rect,
            ));
            let frame = bridge.run(input, [], |ui| {
                ui.label("Test");
            });
            presenter
                .draw([64, 64], Some(rect), frame, Vsync::Off, None, None)
                .unwrap();
            assert_ne!(presenter.screenshot_png().unwrap(), baseline);
            presenter.clean_crosshair(None).unwrap();
            assert_eq!(presenter.screenshot_png().unwrap(), baseline);
        }
        presenter.shot_marker = None;
        presenter.crosshair = Some(([40., 40.], rect));
        let frame = bridge.run(input, [], |ui| {
            ui.label("Test");
        });
        presenter
            .draw([64, 64], Some(rect), frame, Vsync::Off, None, None)
            .unwrap();
        assert_ne!(presenter.screenshot_png().unwrap(), baseline);
        presenter.clean_crosshair(None).unwrap();
        assert_eq!(presenter.screenshot_png().unwrap(), baseline);
        assert_eq!(
            presenter.picture.as_ref().unwrap().as_frame().pixels,
            &pixels
        );
    }
}

#[cfg(test)]
mod palette_preview_tests {
    use super::*;
    use top_gfx::reference::Reference;
    #[test]
    fn screenshots_redraw_the_core_frame_for_local_and_borrowed_previews() {
        for borrowed in [false, true] {
            let mut presenter = Presenter::new(Reference::default());
            let bytes = 0x0011_2244_u32.to_ne_bytes();
            let core = FrameRef {
                pixels: &bytes,
                width: 1,
                height: 1,
                pitch: 4,
                format: top_host_api::PixelFormat::Xrgb8888,
                aspect: top_host_api::Ratio {
                    numerator: 1,
                    denominator: std::num::NonZeroU64::MIN,
                },
                field: None,
            };
            presenter.picture.set(Some(core.into()));
            let mut bridge = top_ui::UiBridge::default();
            let input = top_ui::UiInput {
                size: [64, 64],
                scale: 1.,
                time: 0.,
                focused: true,
            };
            let rect = Some(Rect {
                x: 0,
                y: 0,
                width: 64,
                height: 64,
            });
            let ui = bridge.run(input, [], |_| {});
            presenter
                .draw(input.size, rect, ui, Vsync::Off, None, None)
                .unwrap();
            let baseline = presenter.screenshot_png().unwrap();
            let preview_bytes = 0x00ff_8844_u32.to_ne_bytes();
            let preview = FrameRef {
                pixels: &preview_bytes,
                ..core
            };
            if borrowed {
                presenter.external_preview = true;
            } else {
                presenter.preview.set(Some(preview.into()));
            }
            let ui = bridge.run(input, [], |_| {});
            presenter
                .draw(
                    input.size,
                    rect,
                    ui,
                    Vsync::Off,
                    None,
                    borrowed.then_some(preview),
                )
                .unwrap();
            assert_ne!(presenter.screenshot_png().unwrap(), baseline);
            presenter.clean_crosshair(borrowed.then_some(core)).unwrap();
            assert_eq!(presenter.screenshot_png().unwrap(), baseline);
            assert_eq!(
                presenter.picture.as_ref().unwrap().as_frame().pixels,
                &bytes
            );
        }
    }
}

#[cfg(test)]
mod native_capture_tests {
    use super::*;
    use std::{io::Cursor, num::NonZeroU64};
    use top_gfx::reference::Reference;
    use top_host_api::{PixelFormat, Ratio};

    #[test]
    fn capture_resolves_md_fine_grid_to_native_beam_and_ignores_preview() {
        let mut presenter = Presenter::new(Reference::default());
        let pixels: Vec<u8> = (0..3)
            .flat_map(|y| {
                (0..1288).flat_map(move |x| {
                    let word: u32 = if y == 1 && (4..1284).contains(&x) {
                        0x00ff_0000
                    } else {
                        0x0000_00ff
                    };
                    word.to_ne_bytes()
                })
            })
            .collect();
        let mut picture: OwnedFrame = FrameRef {
            pixels: &pixels,
            width: 1288,
            height: 3,
            pitch: 1288 * 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: NonZeroU64::new(3).unwrap(),
            },
            field: None,
        }
        .into();
        presenter.preview.set(Some(picture.as_frame().into()));
        picture.gun_geometry = Some(top_host_api::GunGeometry {
            source: [1288, 3],
            active: [4, 1, 1280, 1],
            beam: [320, 1],
        });
        presenter.picture.set(Some(picture));
        let bytes = presenter.capture_png().unwrap();
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (320, 1));
        assert!(decoded.as_chunks::<3>().0.iter().all(|p| *p == [255, 0, 0]));
    }

    #[test]
    fn capture_preserves_native_pixels_and_pitch_without_presentation() {
        let mut presenter = Presenter::new(Reference::default());
        assert!(presenter.capture_png().is_err());
        for (format, words) in [
            (
                PixelFormat::Xrgb8888,
                vec![
                    0x00ff_0000_u32.to_ne_bytes().to_vec(),
                    0x0000_ff00_u32.to_ne_bytes().to_vec(),
                ],
            ),
            (
                PixelFormat::Rgb565,
                vec![
                    0xf800_u16.to_ne_bytes().to_vec(),
                    0x07e0_u16.to_ne_bytes().to_vec(),
                ],
            ),
            (
                PixelFormat::Rgb1555,
                vec![
                    0x7c00_u16.to_ne_bytes().to_vec(),
                    0x03e0_u16.to_ne_bytes().to_vec(),
                ],
            ),
        ] {
            let pitch = words[0].len() + 4;
            let mut pixels = Vec::new();
            for word in words {
                pixels.extend(word);
                pixels.extend([0xff; 4]); // Padding must not become pixels.
            }
            let frame = FrameRef {
                pixels: &pixels,
                width: 1,
                height: 2,
                pitch: u32::try_from(pitch).unwrap(),
                format,
                aspect: Ratio {
                    numerator: 4,
                    denominator: NonZeroU64::new(3).unwrap(),
                },
                field: None,
            };
            presenter.picture.set(Some(frame.into()));
            let bytes = presenter.capture_png().unwrap();
            let layout = frame.into();
            let end = 4 + pixels.len();
            let mut raster = vec![0x88; 4];
            raster.extend(pixels);
            raster.extend([0x99; 4]);
            presenter
                .picture
                .set(Some(OwnedFrame::from_raster(raster, 4..end, layout)));
            assert_eq!(presenter.capture_png().unwrap(), bytes);
            let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
            let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut decoded).unwrap();
            assert_eq!((info.width, info.height), (1, 2));
            assert_eq!(&decoded[..info.buffer_size()], &[255, 0, 0, 0, 255, 0]);
        }
    }
}

#[cfg(test)]
mod load_trace_tests {
    use super::*;
    #[test]
    fn latency_samples_the_swap_boundaries_and_marks_ui_only_redraws() {
        use std::{cell::Cell, time::Duration};
        struct Steps(Cell<u64>);
        impl Clock for Steps {
            fn now(&self) -> Duration {
                let step = self.0.get() + 1;
                self.0.set(step);
                Duration::from_millis(step)
            }
            fn wait_until(&self, _: Duration) {
                unreachable!()
            }
        }
        let clock = Steps(Cell::new(0));
        let mut presenter = Presenter::new(top_gfx::reference::Reference::default());
        let mut bridge = top_ui::UiBridge::default();
        let input = top_ui::UiInput {
            size: [32, 32],
            scale: 1.,
            time: 0.,
            focused: true,
        };
        let frame = FrameRef {
            pixels: &[255; 16],
            width: 2,
            height: 2,
            pitch: 8,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 1,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        };
        let rect = Some(Rect {
            x: 0,
            y: 0,
            width: 32,
            height: 32,
        });
        for (index, source) in [Some(frame), None].into_iter().enumerate() {
            let ui = bridge.run(input, [], |_| {});
            let feedback = presenter
                .draw([32, 32], rect, ui, Vsync::Off, Some(&clock), source)
                .unwrap();
            let start = 1 + 2 * u64::try_from(index).unwrap();
            assert_eq!(feedback.submitted_ns, Some(start * 1_000_000));
            assert_eq!(
                presenter.swap.take(),
                Some((Duration::from_millis(start + 1), source.is_some()))
            );
        }
    }

    #[test]
    fn trace_finishes_only_after_a_game_frame_is_successfully_presented() {
        let trace = crate::load_trace::Trace::for_test();
        let mut presenter = Presenter::new(top_gfx::reference::Reference::default());
        presenter.load_trace = trace.clone();
        let mut bridge = top_ui::UiBridge::default();
        let input = top_ui::UiInput {
            size: [32, 32],
            scale: 1.,
            time: 0.,
            focused: true,
        };
        let ui = bridge.run(input, [], |_| {});
        presenter
            .draw([32, 32], None, ui, Vsync::Off, None, None)
            .unwrap();
        assert!(trace.step("still_waiting_after_ui_only_present").is_some());
        let pixels = [0; 16];
        let source = FrameRef {
            pixels: &pixels,
            width: 2,
            height: 2,
            pitch: 8,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 1,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        };
        let rect = Some(Rect {
            x: 0,
            y: 0,
            width: 32,
            height: 32,
        });
        presenter.preview.set(Some(source.into()));
        let ui = bridge.run(input, [], |_| {});
        presenter
            .draw([32, 32], rect, ui, Vsync::Off, None, None)
            .unwrap();
        assert!(trace.step("still_waiting_after_preview").is_some());
        presenter.preview.set(None);
        let ui = bridge.run(input, [], |_| {});
        assert!(
            presenter
                .draw([0, 0], rect, ui, Vsync::Off, None, Some(source))
                .is_err()
        );
        assert!(trace.step("still_waiting_after_failed_present").is_some());
        presenter.defer_load_finish = true;
        let ui = bridge.run(input, [], |_| {});
        presenter
            .draw([32, 32], rect, ui, Vsync::Off, None, Some(source))
            .unwrap();
        assert!(trace.step("waiting_for_shader_adoption").is_some());
        presenter.defer_load_finish = false;
        let ui = bridge.run(input, [], |_| {});
        presenter
            .draw([32, 32], rect, ui, Vsync::Off, None, Some(source))
            .unwrap();
        assert!(trace.step("no_later_frame_work").is_none());
    }
}

#[cfg(test)]
mod dither_tests {
    use super::*;
    use top_gfx::dither::{Dither, Filter, Mode};
    use top_gfx::reference::Reference;

    fn pattern_color(x: u32, y: u32) -> u32 {
        let white = if y < 64 {
            x.is_multiple_of(2)
        } else if y < 128 {
            (x + y).is_multiple_of(2)
        } else {
            x >= 160 || x == y || x == 30 || y == 170 && (30..130).contains(&x)
        };
        if ((152..164).contains(&y) && (40..46).contains(&x))
            || ((180..192).contains(&y) && (60..68).contains(&x))
        {
            if (x + y).is_multiple_of(2) {
                0x00e0_d040_u32
            } else {
                0x0010_4080
            }
        } else if (144..200).contains(&y) && (32..80).contains(&x) {
            0x0044_5566
        } else if white {
            0x00e0_d040
        } else {
            0x0010_4080
        }
    }

    #[test]
    fn dither_display_changes_while_canonical_capture_stays_identical() {
        let width = 320;
        let height = 224;
        let pixels: Vec<_> = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| pattern_color(x, y).to_ne_bytes()))
            .collect();
        let source = FrameRef {
            pixels: &pixels,
            width,
            height,
            pitch: width * 4,
            format: top_gfx::PixelFormat::Xrgb8888,
            aspect: top_gfx::Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        let mut presenter = Presenter::new(Reference::default());
        presenter.picture.set(Some(OwnedFrame::from(source)));
        let capture = presenter.capture_png().unwrap();
        let dump = std::env::var_os("TOP_DITHER_DUMP").map(std::path::PathBuf::from);
        if let Some(dir) = &dump {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut screenshots = Vec::new();
        let mut bridge = top_ui::UiBridge::default();
        for (name, mode) in [
            ("off", Mode::Off),
            ("blend", Mode::Blend),
            ("smart", Mode::Smart),
        ] {
            presenter.dither = mode;
            presenter
                .draw(
                    [width, height],
                    Some(Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    }),
                    bridge.run(
                        top_ui::UiInput {
                            size: [width, height],
                            scale: 1.,
                            time: 0.,
                            focused: true,
                        },
                        [],
                        |_| {},
                    ),
                    Vsync::Off,
                    None,
                    None,
                )
                .unwrap();
            assert_eq!(presenter.capture_png().unwrap(), capture);
            let screenshot = presenter.screenshot_png().unwrap();
            if let Some(dir) = &dump {
                std::fs::write(dir.join(format!("synthetic-{name}.png")), &screenshot).unwrap();
            }
            screenshots.push(screenshot);
        }
        assert_eq!(screenshots[0], capture);
        assert_ne!(screenshots[1], capture);
        assert_ne!(screenshots[2], capture);
        // The CPU helper does not mutate the source either.
        let before = pixels.clone();
        Filter::default()
            .apply(
                source,
                Dither {
                    mode: Mode::Smart,
                    panes: 1,
                    ..top_gfx::dither::Dither::default()
                },
            )
            .unwrap();
        assert_eq!(pixels, before);
    }
}

#[cfg(test)]
mod dither_view_switch_tests {
    use super::*;
    use top_gfx::{
        dither::{Dither, Filter, Mode},
        reference::Reference,
    };
    use top_host_api::{GunGeometry, PixelFormat, Ratio, S32xView};

    #[test]
    fn switching_to_three_panes_keeps_the_old_frame_drawable() {
        let geometry = GunGeometry {
            source: [12, 8],
            active: [0, 0, 12, 8],
            beam: [12, 8],
        };
        let mut bridge = top_ui::UiBridge::default();
        for mode in [Mode::Blend, Mode::Smart] {
            for previous in [S32xView::Composite, S32xView::SideBySide] {
                let mut presenter = Presenter::new(Reference::default());
                presenter.dither_system = Some(top_content::Family::S32x);
                presenter.dither = mode;
                for panes in [u32::try_from(previous.panes()).unwrap(), 3] {
                    let width = 12 * panes;
                    let pixels: Vec<_> = (0..8)
                        .flat_map(|y| {
                            (0..width).flat_map(move |x| {
                                (if (x + y) % 2 == 0 {
                                    0x0020_3080_u32
                                } else {
                                    0x00a0_e020
                                })
                                .to_ne_bytes()
                            })
                        })
                        .collect();
                    let source = FrameRef {
                        pixels: &pixels,
                        width,
                        height: 8,
                        pitch: width * 4,
                        format: PixelFormat::Xrgb8888,
                        aspect: Ratio {
                            numerator: 4,
                            denominator: std::num::NonZeroU64::new(3).unwrap(),
                        },
                        field: None,
                    };
                    let mut picture = OwnedFrame::from(source);
                    picture.gun_geometry = Some(geometry);
                    presenter.picture.set(Some(picture));
                    presenter.mars_view = S32xView::SideBySideComposite; // Requested before its frame arrives.
                    let settings = presenter.dither_settings(source);
                    assert_eq!(settings.panes, panes);
                    let mut filter = Filter::default();
                    let expected = filter
                        .apply(source, settings.for_cpu(source.width, source.height))
                        .unwrap();
                    presenter
                        .draw(
                            [width, 8],
                            Some(Rect {
                                x: 0,
                                y: 0,
                                width,
                                height: 8,
                            }),
                            bridge.run(
                                top_ui::UiInput {
                                    size: [width, 8],
                                    scale: 1.,
                                    time: 0.,
                                    focused: true,
                                },
                                [],
                                |_| {},
                            ),
                            Vsync::Off,
                            None,
                            None,
                        )
                        .unwrap();
                    let expected_rgb: Vec<_> = expected
                        .pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| {
                            let [b, g, r, _] = u32::from_ne_bytes(*p).to_le_bytes();
                            [r, g, b]
                        })
                        .collect();
                    assert_eq!(presenter.composed_rgb().unwrap(), expected_rgb);
                }
                presenter.dither_geometry = Some(GunGeometry {
                    source: [7, 8],
                    ..geometry
                });
                let source = presenter.picture.as_ref().unwrap().as_frame();
                assert_eq!(presenter.dither_settings(source), Dither::default());
            }
        }
    }
}

/// What reaches the renderer while pictures repeat and change. The same
/// steps run on the reference rasteriser, which reads the source on every
/// draw, so a picture that stays when it should change differs from it.
#[cfg(test)]
mod upload_tests {
    use super::*;
    use top_gfx::{Loss, dither::Mode, reference::Reference};
    use top_gfx_sdl::SdlBackend;
    use top_ui::shell::GgView;

    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// The same pictures again, as a UI-only repaint does.
        Repeat,
        Field(u32, u32),
        Blank,
        Preview(Option<u32>),
        Compare(Option<u32>),
        View(GgView),
        Crop(bool),
        Turn(Rotation),
        Dither(Mode),
        Resize([u32; 2]),
    }

    fn picture(seed: u32, height: u32) -> OwnedFrame {
        let pixels: Vec<u8> = (0..320 * height)
            .flat_map(|i| {
                ((i.wrapping_mul(2_654_435_761) ^ (seed << 12)) & 0x00ff_ffff).to_ne_bytes()
            })
            .collect();
        FrameRef {
            pixels: &pixels,
            width: 320,
            height,
            pitch: 320 * 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        }
        .into()
    }

    #[test]
    fn neogeo_crop_preserves_both_pal_borders_and_the_source_pitch() {
        let source = picture(9, 256);
        let frame = source.as_frame();
        let full = neogeo_view(frame, false);
        assert_eq!((full.width, full.height), (320, 256));
        let cropped = neogeo_view(frame, true);
        assert_eq!(
            (cropped.width, cropped.height, cropped.pitch),
            (304, 256, 1280)
        );
        for y in [0, 255] {
            let start = y * 1280;
            assert_eq!(
                &cropped.pixels[start..start + 304 * 4],
                &frame.pixels[start + 32..start + 312 * 4]
            );
        }
    }

    struct Screen<B> {
        presenter: Presenter<B>,
        bridge: top_ui::UiBridge,
        size: [u32; 2],
    }

    impl<B: GfxBackend> Screen<B> {
        fn new(backend: B) -> Self {
            Self {
                presenter: Presenter::new(backend),
                bridge: top_ui::UiBridge::default(),
                size: [640, 224],
            }
        }

        fn step(&mut self, step: Step) -> Vec<u8> {
            let presenter = &mut self.presenter;
            match step {
                Step::Repeat => {}
                Step::Field(seed, height) => {
                    presenter.picture.set(Some(picture(seed, height)));
                }
                Step::Blank => {
                    presenter.picture.set(None);
                }
                Step::Preview(seed) => {
                    presenter.preview.set(seed.map(|seed| picture(seed, 144)));
                }
                Step::Compare(seed) => {
                    presenter.compare.set(seed.map(|seed| picture(seed, 144)));
                    presenter.compare_active = seed.is_some();
                    presenter.compare_rect = seed.map(|_| Rect {
                        x: 320,
                        y: 0,
                        width: 320,
                        height: 144,
                    });
                }
                Step::View(view) => presenter.gg_view = view,
                Step::Crop(crop) => presenter.neogeo_crop_304 = crop,
                Step::Turn(rotation) => presenter.video_rotation = rotation,
                Step::Dither(mode) => presenter.dither = mode,
                Step::Resize(size) => self.size = size,
            }
            // Whole-number scales only: there SDL picks the reference's texel.
            let height = presenter
                .picture
                .as_ref()
                .map_or(144, |picture| picture.as_frame().height);
            let width = if matches!(height, 224 | 256) && presenter.neogeo_crop_304 {
                304
            } else {
                320
            };
            let ui = self.bridge.run(
                top_ui::UiInput {
                    size: self.size,
                    scale: 1.,
                    time: 0.,
                    focused: true,
                },
                [],
                |_| {},
            );
            let rect = Rect {
                x: 0,
                y: 0,
                width,
                height,
            };
            presenter
                .draw(self.size, Some(rect), ui, Vsync::Off, None, None)
                .unwrap();
            presenter.composed_rgb().unwrap()
        }
    }

    #[test]
    fn only_a_change_of_what_is_shown_uploads_and_no_old_picture_stays() {
        let mut sdl = Screen::new(SdlBackend::default());
        let mut reference = Screen::new(Reference::default());
        for (index, (step, uploads)) in [
            (Step::Field(1, 144), 1),
            (Step::Repeat, 0),
            (Step::Field(2, 144), 1),
            (Step::Repeat, 0),
            // Halves of one composite: equal in size, not in pixels.
            (Step::View(GgView::AOnly), 1),
            (Step::Repeat, 0),
            (Step::View(GgView::BOnly), 1),
            (Step::View(GgView::SideBySide), 1),
            (Step::Turn(Rotation::R180), 1),
            (Step::Repeat, 0),
            (Step::Turn(Rotation::R0), 1),
            (Step::Dither(Mode::Blend), 1),
            (Step::Repeat, 0),
            (Step::Dither(Mode::Off), 1),
            // A palette preview comes, changes and goes.
            (Step::Preview(Some(3)), 1),
            (Step::Repeat, 0),
            (Step::Preview(Some(4)), 1),
            (Step::Preview(None), 1),
            // The compare view adds a picture and keeps both.
            (Step::Compare(Some(5)), 1),
            (Step::Repeat, 0),
            (Step::Compare(Some(6)), 1),
            (Step::Field(7, 144), 1),
            (Step::Repeat, 0),
            (Step::Compare(None), 0),
            (Step::Blank, 0),
            (Step::Field(8, 224), 1),
            (Step::Crop(true), 1),
            (Step::Repeat, 0),
            (Step::Crop(false), 1),
            // The surface in memory is a new renderer after a resize.
            (Step::Resize([660, 240]), 1),
            (Step::Repeat, 0),
            (Step::Resize([660, 256]), 1),
            (Step::Field(9, 256), 1),
            (Step::Crop(true), 1),
            (Step::Repeat, 0),
            (Step::Crop(false), 1),
        ]
        .into_iter()
        .enumerate()
        {
            let before = sdl.presenter.backend.source_uploads();
            let shown = sdl.step(step);
            assert!(shown == reference.step(step), "step {index}: {step:?}");
            assert_eq!(
                sdl.presenter.backend.source_uploads() - before,
                uploads,
                "step {index}: {step:?}"
            );
        }
        let expected = reference.step(Step::Repeat);
        sdl.presenter.backend.invalidate(Loss::Surface);
        let size = sdl.size;
        sdl.presenter
            .backend
            .configure_surface(&SurfaceConfig { size })
            .unwrap();
        assert!(sdl.step(Step::Repeat) == expected, "after a lost surface");
    }

    /// Each side of a split screen has its own sheet, over its own picture.
    /// The native capture never has one, and without one nothing is left.
    #[test]
    fn a_sheet_covers_its_own_picture_and_no_capture() {
        use top_ui::{Color32, ColorImage, screen_overlay::Look};

        let mut screen = Screen::new(Reference::default());
        screen.step(Step::Field(1, 144));
        let plain = screen.step(Step::Compare(Some(2)));
        let capture = screen.presenter.capture_png().unwrap();
        let sheet = |color| {
            Some(Sheet {
                image: ColorImage::filled([2, 2], color).into(),
                look: Look {
                    room: 0,
                    ..Look::default()
                },
            })
        };
        let red = Color32::from_rgb(255, 0, 0);
        let blue = Color32::from_rgb(0, 0, 255);
        for sheets in [
            [sheet(red), None],
            [None, sheet(blue)],
            [sheet(red), sheet(blue)],
        ] {
            // With no light in the room a sheet only filters the picture.
            let kept = [sheets[0].as_ref().map(|_| 0), sheets[1].as_ref().map(|_| 2)];
            screen.presenter.sheets = sheets;
            let shown = screen.step(Step::Repeat);
            for (index, (shown, plain)) in shown.iter().zip(&plain).enumerate() {
                let (x, y) = (index / 3 % 640, index / 3 / 640);
                let side = usize::from(x >= 320);
                let filtered = y < 144 && kept[side].is_some_and(|channel| channel != index % 3);
                assert_eq!(*shown, if filtered { 0 } else { *plain }, "{x}, {y}");
            }
            assert_eq!(screen.presenter.capture_png().unwrap(), capture);
        }
        // The debugger's preview is not the picture of the game.
        let [first, _] = std::mem::take(&mut screen.presenter.sheets);
        let preview = screen.step(Step::Preview(Some(3)));
        screen.presenter.sheets = [first, None];
        assert!(screen.step(Step::Repeat) == preview, "over a preview");
        screen.presenter.sheets = [None, None];
        assert!(screen.step(Step::Preview(None)) == plain, "without a sheet");
    }
}
