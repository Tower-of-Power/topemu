// SPDX-License-Identifier: MPL-2.0
use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use top_music::{RenderProfile, Song, compiler};
use top_runtime::editor_audio::{EditorGeneration, EventLog, first_sample, sample_tick};
use top_ui::music::{Action, Music, Play, Position};

use super::{Desktop, FileChoice, Window};

pub(super) struct DesktopMusic {
    scene: Music,
    pub active: bool,
    picker: Option<(bool, mpsc::Receiver<FileChoice>)>,
    compiled: Option<Schedule>,
    playing: Option<Cut>,
}

struct Schedule {
    events: Arc<EventLog>,
    pal: bool,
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

impl Schedule {
    fn new(song: &Song, subsong: usize) -> Result<Self, compiler::Error> {
        let compiled = compiler::compile(song, subsong, compiler::Options::default())?;
        let field_ticks = song.render_profile.field_mclk() * 3;
        Ok(Self {
            events: Arc::new(compiled.events),
            pal: song.render_profile == RenderProfile::Pal,
            end: compiled.driver.end_time(),
            loop_tick: compiled
                .driver
                .loop_tick()
                .map(|field| field as u64 * field_ticks),
            field_ticks,
            rows: compiled.rows,
        })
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
            start = first_sample(self.rows[index].1 as u64 * self.field_ticks, self.pal);
            if mode == Play::Pattern {
                restart = start;
                end = self.rows[index + 1..]
                    .iter()
                    .find(|(row, _)| row.order != at.order)
                    .map_or(self.end, |(_, field)| *field as u64 * self.field_ticks);
                loop_tick = None;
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
        let end = first_sample(cut.end, self.pal);
        let tick = if sample < end {
            sample_tick(sample, self.pal)
        } else if let Some(start) = cut.loop_tick {
            start + (sample_tick(sample, self.pal) - cut.end) % (cut.end - start)
        } else if end > cut.restart {
            sample_tick(cut.restart + (sample - end) % (end - cut.restart), self.pal)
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
            picker: None,
            compiled: None,
            playing: None,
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

    pub(super) fn close_music_scene(&mut self) {
        if self.music.active {
            self.music.scene.autosave(Instant::now(), true);
            self.music.scene.set_playhead(None);
            self.music.active = false;
            self.music.picker = None;
            self.music.playing = None;
        }
    }

    pub(super) fn update_music_head(&mut self) {
        let Some(audio) = self.editor_audio() else {
            return;
        };
        let delivered = audio.frames_delivered();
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
            Action::Library => {
                self.close_music_scene();
                self.shell.background_game = self.game.is_some();
                self.leave_editor_audio()?;
            }
            Action::Open | Action::SaveAs => {
                let (send, receive) = mpsc::channel();
                let wake = self.frame_wake.clone();
                let finished = move |choice| {
                    let _ = send.send(choice);
                    if let Some(wake) = wake {
                        wake();
                    }
                };
                let save = action == Action::SaveAs;
                if save {
                    top_platform_sdl::choose_export(
                        window,
                        self.music.scene.suggested_name(),
                        "topsong",
                        finished,
                    )?;
                } else {
                    top_platform_sdl::choose_song(window, finished)?;
                }
                self.music.picker = Some((save, receive));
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
                    let generation = EditorGeneration::from_ticks(
                        schedule.events,
                        schedule.pal,
                        schedule.end,
                        None,
                    )?;
                    let volume = self.config.settings.master_volume;
                    self.enter_editor_audio()?.audition(generation, volume)?;
                }
            }
        }
        Ok(())
    }

    fn stop_music(&mut self) -> io::Result<()> {
        self.music.playing = None;
        self.music.scene.set_playhead(None);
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
        let mut cut = schedule.cut(
            mode,
            Position {
                order: resume_order.unwrap_or(at.order),
                ..at
            },
        )?;
        if resume_order.is_some() {
            cut.start = schedule
                .cut(Play::Cursor, at)
                .map_or(cut.start, |cursor| cursor.start)
                .min(first_sample(cut.end, schedule.pal).saturating_sub(1));
        }
        let generation = EditorGeneration::from_ticks(
            schedule.events.clone(),
            schedule.pal,
            cut.end,
            cut.loop_tick,
        )?
        .with_restart(cut.restart)?;
        let looping = self.music.scene.looping();
        let audio = self.enter_editor_audio()?;
        audio.set_loop(looping)?;
        audio.play(generation, cut.start)?;
        self.music.playing = Some(cut);
        Ok(())
    }

    pub(super) fn poll_music_file(&mut self) -> bool {
        let Some((save, picker)) = &self.music.picker else {
            return false;
        };
        let save = *save;
        let result = match picker.try_recv() {
            Ok(choice) => choice,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other(
                "The music file picker closed unexpectedly",
            )),
        };
        self.music.picker = None;
        match result {
            Ok(Some(path)) if save => self.music.scene.save_as(path),
            Ok(Some(path)) => self.music.scene.open(path, Instant::now()),
            Ok(None) => {}
            Err(error) => self.music.scene.status(error.to_string()),
        }
        true
    }
}
