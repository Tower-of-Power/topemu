// SPDX-License-Identifier: MPL-2.0
use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use top_music::{Song, System, compiler};
use top_runtime::editor_audio::{
    EditorEvents, EditorGeneration, HardwarePreview, first_sample_hz, sample_tick_hz,
};
use top_ui::music::{Action, Music, Play, Position};

use super::{Desktop, FileChoice, Window};

pub(super) struct DesktopMusic {
    scene: Music,
    pub active: bool,
    pub requested: bool,
    picker: Option<(Action, mpsc::Receiver<FileChoice>)>,
    compiled: Option<Schedule>,
    playing: Option<Cut>,
    preview_worker: Option<mpsc::Sender<PreviewRequest>>,
    preview_pending: Option<mpsc::Receiver<io::Result<HardwarePreview>>>,
}

struct Schedule {
    events: EditorEvents,
    end: u64,
    loop_tick: Option<u64>,
    field_ticks: u64,
    rows: Vec<(compiler::Location, usize)>,
}

struct Cut {
    mode: Play,
    order: usize,
    start: u64,
    end: u64,
    restart: u64,
    loop_tick: Option<u64>,
    head: Position,
}

struct PreviewRequest {
    song: Song,
    subsong: usize,
    pal: bool,
    end: u64,
    loop_tick: Option<u64>,
    reply: mpsc::Sender<io::Result<HardwarePreview>>,
}

impl Schedule {
    fn new(song: &Song, subsong: usize) -> Result<Self, compiler::Error> {
        let profile = song.render_profile;
        let field_ticks = profile.field_ticks();
        let options = compiler::Options::default();
        if song.target == System::Md {
            let compiled = compiler::compile(song, subsong, options)?;
            Ok(Self {
                events: EditorEvents::Md(
                    Arc::new(compiled.events),
                    profile.is_pal(),
                    song.expansion.audio(),
                ),
                end: compiled.driver.end_time(),
                loop_tick: compiled
                    .driver
                    .loop_tick()
                    .map(|field| field as u64 * field_ticks),
                field_ticks,
                rows: compiled.rows,
            })
        } else if song.target == System::Ngcd {
            let compiled = compiler::ngcd::compile(song, subsong, options)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::Ngcd(Arc::new(compiled.events), Arc::from(compiled.pcm)),
                field_ticks,
                rows: compiled.rows,
            })
        } else if song.target == System::NeoGeo {
            let compiled = compiler::neogeo::compile(song, subsong, options)?;
            let end = compiled.end_time();
            let loop_tick = compiled.loop_time();
            let vb = (!compiled.vb.is_empty()).then(|| Arc::from(compiled.vb));
            Ok(Self {
                end,
                loop_tick,
                events: EditorEvents::NeoGeo(
                    Arc::new(compiled.events),
                    compiled.board,
                    Arc::from(compiled.va),
                    vb,
                ),
                field_ticks,
                rows: compiled.rows,
            })
        } else if matches!(song.target, System::A2600 | System::A7800) {
            Self::atari(song, subsong, options)
        } else if song.target == System::Ngp {
            let compiled = compiler::ngp::compile(song, subsong, options)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::Ngp(Arc::new(compiled.events)),
                field_ticks,
                rows: compiled.rows,
            })
        } else if song.target == System::Lynx {
            let compiled = compiler::lynx::compile(song, subsong, options)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::Lynx(Arc::new(compiled.events), compiled.board),
                field_ticks,
                rows: compiled.rows,
            })
        } else if song.target == System::Gb {
            let compiled = compiler::gb::compile(song, subsong, options)?;
            let variant = profile.gb_variant().ok_or(compiler::Error::Target)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::Gb(Arc::new(compiled.events), variant),
                field_ticks,
                rows: compiled.rows,
            })
        } else {
            let compiled = compiler::sms::compile(song, subsong, options)?;
            let board = profile.sms_board().ok_or(compiler::Error::Target)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::Sms(Arc::new(compiled.events), board),
                field_ticks,
                rows: compiled.rows,
            })
        }
    }

    fn atari(
        song: &Song,
        subsong: usize,
        options: compiler::Options,
    ) -> Result<Self, compiler::Error> {
        let profile = song.render_profile;
        let field_ticks = profile.field_ticks();
        if song.target == System::A2600 {
            let compiled = compiler::tia::compile(song, subsong, options)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::Tia(Arc::new(compiled.events), profile.is_pal()),
                field_ticks,
                rows: compiled.rows,
            })
        } else {
            let compiled = compiler::a7800::compile(song, subsong, options)?;
            Ok(Self {
                end: compiled.end_time(),
                loop_tick: compiled.loop_time(),
                events: EditorEvents::A7800(Arc::new(compiled.events), profile.is_pal()),
                field_ticks,
                rows: compiled.rows,
            })
        }
    }

    fn first_sample(&self, tick: u64) -> u64 {
        first_sample_hz(tick, self.events.tick_hz())
    }

    fn sample_tick(&self, sample: u64) -> u64 {
        sample_tick_hz(sample, self.events.tick_hz())
    }

    fn cut(&self, mode: Play, at: Position) -> io::Result<Cut> {
        let mut start = 0;
        let mut end = self.end;
        let mut restart = 0;
        let mut loop_tick = self.loop_tick;
        if mode != Play::Song {
            let index = self
                .rows
                .iter()
                .position(|(row, _)| {
                    row.order == at.order && (mode == Play::Pattern || row.row == at.row)
                })
                .ok_or_else(|| {
                    io::Error::other("The playback sequence does not reach that position")
                })?;
            start = self.first_sample(self.rows[index].1 as u64 * self.field_ticks);
            if mode == Play::Pattern {
                restart = start;
                end = self.rows[index + 1..]
                    .iter()
                    .find(|(row, _)| row.order != at.order)
                    .map_or(self.end, |(_, field)| *field as u64 * self.field_ticks);
                let start_tick = self.rows[index].1 as u64 * self.field_ticks;
                loop_tick = self
                    .loop_tick
                    .filter(|tick| (start_tick..end).contains(tick));
            }
        }
        Ok(Cut {
            mode,
            order: at.order,
            start,
            end,
            restart,
            loop_tick,
            head: at,
        })
    }

    fn position(&self, cut: &Cut, delivered: u64) -> Position {
        let sample = cut.start + delivered;
        let end = self.first_sample(cut.end);
        let tick = if sample < end {
            self.sample_tick(sample)
        } else if let Some(start) = cut.loop_tick {
            start + (self.sample_tick(sample) - cut.end) % (cut.end - start)
        } else if end > cut.restart {
            self.sample_tick(cut.restart + (sample - end) % (end - cut.restart))
        } else {
            cut.end.saturating_sub(1)
        };
        let index = self
            .rows
            .partition_point(|(_, field)| *field as u64 * self.field_ticks <= tick);
        let at = self.rows[index.saturating_sub(1)].0;
        Position {
            subsong: at.subsong,
            order: at.order,
            row: at.row,
            channel: cut.head.channel,
        }
    }
}

impl DesktopMusic {
    pub(super) fn new(backup: PathBuf) -> Self {
        Self {
            scene: Music::new(backup),
            active: false,
            requested: false,
            picker: None,
            compiled: None,
            playing: None,
            preview_worker: None,
            preview_pending: None,
        }
    }

    pub(super) fn show(&mut self, ui: &mut top_ui::Ui, octave: i8) {
        self.scene
            .show(ui, Instant::now(), octave, self.picker.is_some());
        if self.playing.is_some() {
            ui.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn compile(&mut self) {
        let result = Schedule::new(self.scene.song(), self.scene.cursor().subsong);
        self.scene.set_diagnostic(result.as_ref().err());
        self.compiled = result.ok();
    }
}

impl<I: top_runtime::input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn open_music(&mut self) {
        if self.music.active {
            return;
        }
        // The editor takes the audio: the soundtrack pauses and refuses to
        // start while the editor is open (UX-C4).
        self.soundtrack.yield_audio();
        let error = self.enter_editor_audio().err();
        self.music.active = true;
        self.music.scene.check_unsaved_recovery();
        self.music.compile();
        if let Some(error) = error {
            self.music
                .scene
                .status(format!("Audio unavailable. {error}"));
        }
    }

    pub(super) fn flush_music_shutdown(&mut self) -> io::Result<()> {
        if self.music.active {
            self.music.scene.autosave(Instant::now(), true)?;
        }
        Ok(())
    }

    pub(super) fn music_can_close(&mut self) -> bool {
        !self.music.active || self.music.scene.confirm_exit(Instant::now())
    }

    pub(super) fn close_music_scene(&mut self) {
        if self.music.active {
            self.music.scene.stopped_playback();
            self.music.active = false;
            self.music.picker = None;
            self.music.preview_pending = None;
            self.music.playing = None;
        }
    }

    pub(super) fn update_music_head(&mut self) {
        if let Some(pending) = &self.music.preview_pending {
            let result = match pending.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(io::Error::other("The hardware preview worker exited"))
                }
            };
            self.music.preview_pending = None;
            let looping = self.music.scene.looping();
            if let Err(error) = result.and_then(|preview| {
                let audio = self.enter_editor_audio()?;
                audio.set_loop(looping)?;
                audio.play_hardware(preview)
            }) {
                let _ = self.stop_music();
                self.music.scene.status(error.to_string());
                return;
            }
        }
        let Some(audio) = self.editor_audio() else {
            return;
        };
        let delivered = audio.frames_delivered();
        if let Some(error) = audio.take_error() {
            self.music.playing = None;
            self.music.scene.stopped_playback();
            self.music.scene.status(error.to_string());
            return;
        }
        let drained = audio.drained();
        if drained {
            self.music.playing = None;
        }
        let at = self
            .music
            .playing
            .as_mut()
            .zip(self.music.compiled.as_ref())
            .map(|(cut, schedule)| {
                cut.head = schedule.position(cut, delivered);
                cut.head
            });
        self.music.scene.set_playhead(at);
    }

    pub(super) fn handle_music(&mut self, window: &Window) {
        if !self.music.active {
            return;
        }
        for action in self.music.scene.take_actions() {
            if let Err(error) = self.music_action(action, window) {
                self.music.scene.status(error.to_string());
            }
        }
    }

    fn music_action(&mut self, action: Action, window: &Window) -> io::Result<()> {
        match action {
            Action::Close => {
                if !self.music_can_close() {
                    return Ok(());
                }
                self.close_music_scene();
                self.leave_editor_audio()?;
            }
            Action::Open | Action::SaveAs | Action::ImportWav(_) => {
                let (send, receive) = mpsc::channel();
                let wake = self.frame_wake.clone();
                let finished = move |choice| {
                    let _ = send.send(choice);
                    if let Some(wake) = wake {
                        wake();
                    }
                };
                match action {
                    Action::SaveAs => top_platform_sdl::choose_export(
                        window,
                        self.music.scene.suggested_name(),
                        "topsong",
                        finished,
                    )?,
                    Action::ImportWav(_) => top_platform_sdl::choose_wav(window, finished)?,
                    _ => top_platform_sdl::choose_song(window, finished)?,
                }
                self.music.picker = Some((action, receive));
            }
            Action::Play(mode) => self.play_music(mode, self.music.scene.cursor(), None)?,
            Action::Stop => self.stop_music()?,
            Action::Loop(enabled) => {
                if self.music.playing.is_some()
                    && let Some(audio) = self.editor_audio()
                {
                    audio.set_loop(enabled)?;
                }
            }
            Action::HardwarePreview => {
                if let Some(cut) = self.music.playing.take()
                    && let Err(error) = self.play_music(cut.mode, cut.head, Some(cut.order))
                {
                    self.stop_music()?;
                    return Err(error);
                }
            }
            Action::Changed => {
                let playing = self.music.playing.take();
                self.music.compile();
                if let Some(cut) = playing {
                    if self.music.compiled.is_none() {
                        self.stop_music()?;
                    } else if let Err(error) = self.play_music(cut.mode, cut.head, Some(cut.order))
                    {
                        self.stop_music()?;
                        return Err(error);
                    }
                }
            }
            Action::ReleaseAudition => {
                if let Some(audio) = self.editor_audio() {
                    audio.release_audition()?;
                }
            }
            Action::Audition(note, channel, instrument) => {
                if let Some(song) = self.music.scene.audition(note, channel, instrument) {
                    let schedule = Schedule::new(&song, 0).map_err(io::Error::other)?;
                    let generation =
                        EditorGeneration::from_events(schedule.events, schedule.end, None)?;
                    let volume = self.config.settings.master_volume;
                    self.enter_editor_audio()?.audition(generation, volume)?;
                }
            }
        }
        Ok(())
    }

    fn stop_music(&mut self) -> io::Result<()> {
        self.music.preview_pending = None;
        self.music.playing = None;
        self.music.scene.stopped_playback();
        if let Some(audio) = self.editor_audio() {
            audio.stop()?;
        }
        Ok(())
    }

    fn play_music(
        &mut self,
        mode: Play,
        at: Position,
        resume_order: Option<usize>,
    ) -> io::Result<()> {
        let Some(schedule) = &self.music.compiled else {
            return Ok(());
        };
        let hardware = self.music.scene.hardware_preview();
        let mut cut = schedule.cut(
            if hardware { Play::Song } else { mode },
            Position {
                order: resume_order.unwrap_or(at.order),
                ..at
            },
        )?;
        cut.mode = mode;
        if !hardware && resume_order.is_some() {
            cut.start = schedule
                .cut(Play::Cursor, at)
                .map_or(cut.start, |cursor| cursor.start)
                .min(schedule.first_sample(cut.end).saturating_sub(1));
        }
        self.music.preview_pending = None;
        if hardware {
            let (reply, receive) = mpsc::channel();
            let request = PreviewRequest {
                song: self.music.scene.song().clone(),
                subsong: at.subsong,
                pal: self.music.scene.song().render_profile.is_pal(),
                end: cut.end,
                loop_tick: cut.loop_tick,
                reply,
            };
            if self.music.preview_worker.is_none() {
                let (send, requests) = mpsc::channel();
                let wake = self.frame_wake.clone();
                std::thread::Builder::new()
                    .name("music-preview".into())
                    .stack_size(8 * 1024 * 1024)
                    .spawn(move || {
                        while let Ok(first) = requests.recv() {
                            let request: PreviewRequest =
                                requests.try_iter().last().unwrap_or(first);
                            let result =
                                top_music::rom::export(&request.song, request.subsong, None)
                                    .map_err(io::Error::other)
                                    .and_then(|rom| {
                                        HardwarePreview::new(
                                            rom,
                                            request.pal,
                                            request.end,
                                            request.loop_tick,
                                        )
                                    });
                            if request.reply.send(result).is_ok()
                                && let Some(wake) = &wake
                            {
                                wake();
                            }
                        }
                    })?;
                self.music.preview_worker = Some(send);
            }
            if self
                .music
                .preview_worker
                .as_ref()
                .is_some_and(|worker| worker.send(request).is_err())
            {
                self.music.preview_worker = None;
                return Err(io::Error::other("The hardware preview worker exited"));
            }
            self.music.preview_pending = Some(receive);
        } else {
            let looping = self.music.scene.looping();
            let generation =
                EditorGeneration::from_events(schedule.events.clone(), cut.end, cut.loop_tick)?
                    .with_restart(cut.restart)?;
            let audio = self.enter_editor_audio()?;
            audio.set_loop(looping)?;
            audio.play(generation, cut.start)?;
        }
        self.music.playing = Some(cut);
        if resume_order.is_none() {
            self.music.scene.started_playback(at);
        }
        Ok(())
    }

    pub(super) fn poll_music_file(&mut self) -> bool {
        let Some((action, picker)) = &self.music.picker else {
            return false;
        };
        let action = *action;
        let result = match picker.try_recv() {
            Ok(choice) => choice,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other(
                "The music file picker closed unexpectedly",
            )),
        };
        self.music.picker = None;
        match result {
            Ok(Some(path)) => match action {
                Action::SaveAs => self.music.scene.save_as(path),
                Action::ImportWav(id) => {
                    if let Err(error) = self.music.scene.import_wav(&path, id, Instant::now()) {
                        self.music
                            .scene
                            .status(format!("Could not import WAV. {error}"));
                    }
                }
                _ => self.music.scene.open(path, Instant::now()),
            },
            Ok(None) => {}
            Err(error) => self.music.scene.status(error.to_string()),
        }
        true
    }
}

type ToolPlatform = top_platform_sdl::SdlPlatform<top_platform_sdl::DesktopAccessibility>;

/// Native, independently resizable editor. Drop the renderer before its window.
pub(super) struct EditorWindow {
    presenter: super::Presenter<super::SdlBackend>,
    window: Window,
    platform: ToolPlatform,
    bridge: top_ui::UiBridge,
    redraw: Instant,
}

impl EditorWindow {
    pub(super) fn new(
        sdl: &top_platform_sdl::Sdl,
        main: &Window,
        platform: &top_platform_sdl::SdlPlatform<impl top_platform_sdl::AccessibilityAdapter>,
    ) -> io::Result<Self> {
        let window = super::create_window(main.subsystem(), "TopEmu Music", [1152, 720], false)?;
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        let window = super::window_icon::set(window);
        let mut backend = super::SdlBackend::default();
        backend.attach_window(super::create_canvas(&window, None)?);
        let bridge = top_ui::UiBridge::default();
        bridge.set_font_fallbacks(super::fonts::system_cjk());
        Ok(Self {
            presenter: super::Presenter::new(backend),
            window,
            platform: platform.tool_platform(sdl)?,
            bridge,
            redraw: Instant::now(),
        })
    }

    pub(super) fn target(&mut self) -> (&Window, &top_ui::UiBridge, &mut ToolPlatform) {
        (&self.window, &self.bridge, &mut self.platform)
    }

    pub(super) fn raise(&mut self) {
        if self.window.is_minimized() {
            self.window.restore();
        }
        self.window.raise();
    }

    pub(super) fn frame(
        &mut self,
        app: &mut Desktop,
        events: top_platform_sdl::PumpEvents,
    ) -> io::Result<()> {
        use top_runtime::Clock as _;
        if events.quit {
            app.music_action(Action::Close, &self.window)?;
            if !app.music.active {
                return Ok(());
            }
            self.raise();
        }
        for error in events.errors {
            app.music.scene.status(error.to_string());
        }
        for event in events.render {
            super::recover_renderer(&self.window, &mut self.presenter.backend, event, None)?;
        }
        let now = Instant::now();
        if events.ui.is_empty() && now < self.redraw && !events.quit {
            return Ok(());
        }
        self.redraw = now + Duration::from_millis(16);
        app.update_music_head();
        let input = super::ui_input(&self.window, app.clock.now().as_secs_f64());
        if self.window.is_minimized() || input.size.contains(&0) {
            return Ok(());
        }
        let octave = events
            .ui
            .iter()
            .filter_map(|event| match event {
                top_ui::UiEvent::MusicOctave(delta) => Some(*delta),
                _ => None,
            })
            .fold(0_i8, i8::saturating_add);
        // The editor window speaks the main window's language.
        self.bridge.set_locale(app.bridge.locale().clone());
        let mut frame = self
            .bridge
            .run(input, events.ui, |ui| app.music.show(ui, octave));
        // Keep polling asynchronous file/preview results even when egui is idle.
        if app.music.playing.is_none() && app.music.preview_pending.is_none() {
            self.redraw = now
                + frame
                    .repaint_after
                    .clamp(Duration::from_millis(16), Duration::from_millis(100));
        }
        self.platform.apply_frame(&self.window, &mut frame)?;
        self.presenter
            .draw(input.size, None, frame, super::Vsync::Off, None, None)
            .map_err(|error| io::Error::other(format!("Music window: {error:?}")))?;
        app.handle_music(&self.window);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use top_music::{
        DacInstrument, Effect, Expansion, FmInstrument, GbInstrument, Id, Instrument,
        LynxInstrument, Note, Operator, PsgInstrument, RenderProfile, Row, Sample, Subsong,
        TiaInstrument, format,
    };

    #[test]
    fn song_pattern_and_cursor_cuts_keep_loop_points_inside_their_windows() {
        let song = format::read_song(include_str!(
            "../../../../crates/top-music/tests/fixtures/groove.topsong"
        ))
        .unwrap();
        let schedule = Schedule::new(&song, 0).unwrap();
        let loop_tick = schedule.loop_tick.unwrap();
        let at = Position {
            order: 1,
            row: 1,
            ..Position::default()
        };
        let song_cut = schedule.cut(Play::Song, at).unwrap();
        let cursor = schedule.cut(Play::Cursor, at).unwrap();
        assert_eq!(song_cut.loop_tick, Some(loop_tick));
        assert_eq!(cursor.loop_tick, Some(loop_tick));
        assert!(cursor.start > song_cut.start);
        for order in 0..2 {
            let pattern = schedule
                .cut(Play::Pattern, Position { order, ..at })
                .unwrap();
            let start_tick = schedule
                .rows
                .iter()
                .find(|(row, _)| row.order == order)
                .unwrap()
                .1 as u64
                * schedule.field_ticks;
            assert_eq!(
                pattern.loop_tick,
                (start_tick..pattern.end)
                    .contains(&loop_tick)
                    .then_some(loop_tick)
            );
            assert_eq!(pattern.restart, pattern.start);
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn neo_geo_cd_schedule_and_cuts_work_for_a_looping_song() {
        let operator = Operator {
            detune: 0,
            multiplier: 1,
            tl: 12,
            rate_scale: 0,
            attack: 31,
            am: false,
            decay: 4,
            sustain_rate: 0,
            sustain_level: 2,
            release: 8,
            ssg_eg: 0,
        };
        let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..13)
            .map(|_| BTreeMap::from([(Id(0), vec![Row::default(); 4])]))
            .collect();
        let mut set = |ch: usize, at: usize, value: Row| {
            patterns[ch].get_mut(&Id(0)).expect("pattern")[at] = value;
        };
        set(
            0,
            0,
            Row {
                note: Note::Pitch(60),
                instrument: Some(Id(0)),
                volume: Some(40),
                effects: vec![None],
            },
        );
        set(
            0,
            1,
            Row {
                note: Note::Off,
                ..Row::default()
            },
        );
        set(
            0,
            3,
            Row {
                effects: vec![Some(Effect {
                    command: 0xB,
                    value: 0,
                })],
                ..Row::default()
            },
        );
        set(
            4,
            0,
            Row {
                note: Note::Pitch(60),
                instrument: Some(Id(1)),
                volume: Some(6),
                effects: vec![None],
            },
        );
        set(
            7,
            0,
            Row {
                note: Note::Pitch(48),
                instrument: Some(Id(2)),
                volume: Some(10),
                effects: vec![None],
            },
        );
        let song = Song {
            version: top_music::SCHEMA,
            engine: top_music::ENGINE,
            render_profile: RenderProfile::NgcdV1,
            target: System::Ngcd,
            expansion: Expansion::None,
            pwm_rate: None,
            instruments: BTreeMap::from([
                (
                    Id(0),
                    Instrument::Fm(FmInstrument {
                        algorithm: 7,
                        feedback: 0,
                        ams: 0,
                        fms: 0,
                        operators: [operator; 4],
                        macros: BTreeMap::new(),
                    }),
                ),
                (
                    Id(1),
                    Instrument::Psg(PsgInstrument {
                        volume: 12,
                        macros: BTreeMap::new(),
                    }),
                ),
                (
                    Id(2),
                    Instrument::AdpcmA(DacInstrument {
                        sample: Id(0),
                        root_note: 48,
                    }),
                ),
            ]),
            samples: BTreeMap::from([(
                Id(0),
                Sample {
                    rate: 8000,
                    pcm: (0..64u32)
                        .map(|i| u8::try_from((i * 37 + 11) & 0xff).expect("byte"))
                        .collect(),
                    loop_bounds: None,
                },
            )]),
            subsongs: vec![Subsong {
                speed: 4,
                grooves: BTreeMap::new(),
                orders: vec![vec![Id(0); 13]],
                patterns,
            }],
            ext: BTreeMap::new().into_iter().collect(),
        };
        let schedule = Schedule::new(&song, 0).unwrap();
        let loop_tick = schedule.loop_tick.expect("looping NGCD schedule");
        assert!(matches!(&schedule.events, EditorEvents::Ngcd(_, _)));
        assert_eq!(schedule.events.tick_hz(), song.render_profile.tick_hz());
        assert_eq!(song.render_profile.tick_hz(), 7_105_392_000);
        let at = Position {
            order: 0,
            row: 1,
            ..Position::default()
        };
        let song_cut = schedule.cut(Play::Song, at).unwrap();
        assert_eq!(song_cut.loop_tick, Some(loop_tick));
        let cursor = schedule.cut(Play::Cursor, at).unwrap();
        assert_eq!(cursor.loop_tick, Some(loop_tick));
        assert!(cursor.start > song_cut.start);
    }

    #[test]
    fn neogeo_schedule_runs_on_mvs_clock_with_adpcm_b() {
        let song = top_music::format::read_song(include_str!(
            "../../../../crates/top-music/tests/fixtures/neogeo.topsong"
        ))
        .unwrap();
        let schedule = Schedule::new(&song, 0).unwrap();
        assert!(matches!(
            &schedule.events,
            EditorEvents::NeoGeo(_, _, _, Some(_))
        ));
        assert_eq!(schedule.events.tick_hz(), song.render_profile.tick_hz());
        assert_eq!(song.render_profile.tick_hz(), 1_536_000_000);
    }
    #[test]
    fn a2600_schedule_runs_on_the_console_clock_and_loops() {
        let note = Row {
            note: Note::Pitch(57),
            instrument: Some(Id(0)),
            volume: None,
            effects: vec![None],
        };
        let jump = Row {
            note: Note::Off,
            instrument: None,
            volume: None,
            effects: vec![Some(Effect {
                command: 0xb,
                value: 0,
            })],
        };
        let song = Song {
            version: top_music::SCHEMA,
            engine: top_music::ENGINE,
            render_profile: RenderProfile::A2600Pal,
            target: System::A2600,
            expansion: Expansion::None,
            pwm_rate: None,
            instruments: BTreeMap::from([(
                Id(0),
                Instrument::Tia(TiaInstrument {
                    waveform: 12,
                    volume: 12,
                    macros: BTreeMap::new(),
                }),
            )]),
            samples: BTreeMap::new(),
            subsongs: vec![Subsong {
                speed: 2,
                grooves: BTreeMap::new(),
                orders: vec![vec![Id(0); 2]],
                patterns: vec![
                    BTreeMap::from([(Id(0), vec![note, jump])]),
                    BTreeMap::from([(Id(0), vec![Row::default(); 2])]),
                ],
            }],
            ext: BTreeMap::new().into_iter().collect(),
        };
        let schedule = Schedule::new(&song, 0).unwrap();
        assert!(matches!(&schedule.events, EditorEvents::Tia(_, true)));
        assert_eq!(schedule.events.tick_hz(), 159_610_272);
        assert!(schedule.loop_tick.is_some());
    }

    #[test]
    fn atari_7800_schedule_uses_the_maria_field_and_region_clock() {
        let mut song = format::read_song(include_str!(
            "../../../../crates/top-music/tests/fixtures/a7800.topsong"
        ))
        .unwrap();
        for profile in [RenderProfile::A7800Ntsc, RenderProfile::A7800Pal] {
            song.render_profile = profile;
            let schedule = Schedule::new(&song, 0).unwrap();
            assert!(matches!(
                &schedule.events,
                EditorEvents::A7800(_, pal) if *pal == profile.is_pal()
            ));
            assert_eq!(schedule.events.tick_hz(), profile.tick_hz());
            assert_eq!(schedule.end, 6 * profile.field_ticks());
            assert_eq!(schedule.loop_tick, None);
        }
    }

    #[test]
    fn ngp_schedule_runs_on_the_pocket_clock_and_loops() {
        let note = Row {
            note: Note::Pitch(57),
            instrument: Some(Id(0)),
            volume: None,
            effects: vec![None],
        };
        let jump = Row {
            note: Note::Off,
            instrument: None,
            volume: None,
            effects: vec![Some(Effect {
                command: 0xb,
                value: 0,
            })],
        };
        let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..6)
            .map(|_| BTreeMap::from([(Id(0), vec![Row::default(); 2])]))
            .collect();
        patterns[0].insert(Id(0), vec![note, jump]);
        let song = Song {
            version: top_music::SCHEMA,
            engine: top_music::ENGINE,
            render_profile: RenderProfile::NgpV1,
            target: System::Ngp,
            expansion: Expansion::None,
            pwm_rate: None,
            instruments: BTreeMap::from([(
                Id(0),
                Instrument::Psg(PsgInstrument {
                    volume: 14,
                    macros: BTreeMap::new(),
                }),
            )]),
            samples: BTreeMap::new(),
            subsongs: vec![Subsong {
                speed: 2,
                grooves: BTreeMap::new(),
                orders: vec![vec![Id(0); 6]],
                patterns,
            }],
            ext: BTreeMap::new().into_iter().collect(),
        };
        let schedule = Schedule::new(&song, 0).unwrap();
        assert!(matches!(&schedule.events, EditorEvents::Ngp(_)));
        assert_eq!(schedule.events.tick_hz(), 12_288_000);
        assert!(schedule.loop_tick.is_some());
    }

    #[test]
    fn lynx_schedule_runs_on_the_mikey_clock_and_loops() {
        let note = Row {
            note: Note::Pitch(57),
            instrument: Some(Id(0)),
            volume: None,
            effects: vec![None],
        };
        let jump = Row {
            note: Note::Off,
            instrument: None,
            volume: None,
            effects: vec![Some(Effect {
                command: 0xb,
                value: 0,
            })],
        };
        let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..4)
            .map(|_| BTreeMap::from([(Id(0), vec![Row::default(); 2])]))
            .collect();
        patterns[0].insert(Id(0), vec![note, jump]);
        let song = Song {
            version: top_music::SCHEMA,
            engine: top_music::ENGINE,
            render_profile: RenderProfile::Lynx2V1,
            target: System::Lynx,
            expansion: Expansion::None,
            pwm_rate: None,
            instruments: BTreeMap::from([(
                Id(0),
                Instrument::Lynx(LynxInstrument {
                    feedback: 0x001,
                    shift_init: 0x000,
                    integrate: false,
                    volume: 96,
                    pan: 0xff,
                    macros: BTreeMap::new(),
                }),
            )]),
            samples: BTreeMap::new(),
            subsongs: vec![Subsong {
                speed: 2,
                grooves: BTreeMap::new(),
                orders: vec![vec![Id(0); 4]],
                patterns,
            }],
            ext: BTreeMap::new().into_iter().collect(),
        };
        let schedule = Schedule::new(&song, 0).unwrap();
        assert!(matches!(&schedule.events, EditorEvents::Lynx(_, _)));
        assert_eq!(schedule.events.tick_hz(), 16_000_000);
        assert!(schedule.loop_tick.is_some());
    }

    #[test]
    fn gb_schedule_runs_on_the_gb_clock_and_loops() {
        let note = Row {
            note: Note::Pitch(57),
            instrument: Some(Id(0)),
            volume: None,
            effects: vec![None],
        };
        let jump = Row {
            note: Note::Off,
            instrument: None,
            volume: None,
            effects: vec![Some(Effect {
                command: 0xb,
                value: 0,
            })],
        };
        let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..4)
            .map(|_| BTreeMap::from([(Id(0), vec![Row::default(); 2])]))
            .collect();
        patterns[0].insert(Id(0), vec![note, jump]);
        let song = Song {
            version: top_music::SCHEMA,
            engine: top_music::ENGINE,
            render_profile: RenderProfile::GbDmg,
            target: System::Gb,
            expansion: Expansion::None,
            pwm_rate: None,
            instruments: BTreeMap::from([(
                Id(0),
                Instrument::Gb(GbInstrument {
                    duty: 2,
                    volume: 14,
                    env_pace: 0,
                    env_up: false,
                    length: None,
                    sweep: 0,
                    noise_short: false,
                    wave: None,
                    macros: BTreeMap::new(),
                }),
            )]),
            samples: BTreeMap::new(),
            subsongs: vec![Subsong {
                speed: 2,
                grooves: BTreeMap::new(),
                orders: vec![vec![Id(0); 4]],
                patterns,
            }],
            ext: BTreeMap::new().into_iter().collect(),
        };
        let schedule = Schedule::new(&song, 0).unwrap();
        assert!(matches!(&schedule.events, EditorEvents::Gb(_, _)));
        assert_eq!(schedule.events.tick_hz(), 16_777_216);
        assert!(schedule.loop_tick.is_some());
    }
}
