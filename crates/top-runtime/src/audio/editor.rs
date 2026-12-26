// SPDX-License-Identifier: MPL-2.0
//! Music editor transport at the canonical 48 kHz stereo boundary.
//!
//! The worker is the sole producer and owns all chip state. Commands are
//! accepted between bounded render steps, including during reset-and-replay.
//! Device code must clear any PCM it has staged when the transport flushes.

mod hardware;

use hardware::HardwarePlayback;
pub use hardware::HardwarePreview;

use std::{
    io,
    num::NonZeroU32,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub use top_sound_rig::a2600::TiaWrite;
use top_sound_rig::a2600::{BOOT_LINES, TiaRig};
use top_sound_rig::a7800::{self, A7800Rig, A7800Write};
use top_sound_rig::gb::GbRig;
pub use top_sound_rig::gb::{GbVariant, GbWrite};
use top_sound_rig::lynx::LynxRig;
pub use top_sound_rig::lynx::{Board as LynxAudioBoard, LynxWrite};
use top_sound_rig::neogeo::NeoGeoRig;
pub use top_sound_rig::neogeo::{Board as NeoGeoAudioBoard, NeoGeoWrite};
use top_sound_rig::ngcd::NgcdRig;
pub use top_sound_rig::ngcd::NgcdWrite;
use top_sound_rig::ngp::{NgpRig, NgpWrite};
pub use top_sound_rig::sms::{Board as SmsAudioBoard, SmsWrite};
use top_sound_rig::{BoardRig, SoundRig, sms::SmsRig};
pub use top_sound_rig::{EventLog, SAMPLE_RATE};
pub use top_sound_rig::{sample_tick, ticks_per_second};

use super::{
    AudioFamily, AudioOutput, MasterVolume,
    ring::{DRAINING, PRIMING, QUIET, Ring},
};

const BLOCK_FRAMES: usize = 256;
// SDL may request several blocks in a single callback, especially with
// device-rate conversion. Prime before the first pull of a new cut.
const PRIME_FRAMES: usize = 16 * BLOCK_FRAMES;
const CAPACITY: usize = 2 * PRIME_FRAMES;
const REFILL_WAIT: Duration = Duration::from_millis(2);

/// Shared immutable strobes and their board clock.
#[derive(Clone)]
pub enum EditorEvents {
    Md(Arc<EventLog>, bool, top_sound_rig::MdExpansion),
    Sms(Arc<EventLog<SmsWrite>>, SmsAudioBoard),
    Ngcd(Arc<EventLog<NgcdWrite>>, Arc<[u8]>),
    NeoGeo(
        Arc<EventLog<NeoGeoWrite>>,
        NeoGeoAudioBoard,
        Arc<[u8]>,
        Option<Arc<[u8]>>,
    ),
    /// Atari 2600 TIA writes and whether the console is PAL.
    Tia(Arc<EventLog<TiaWrite>>, bool),
    A7800(Arc<EventLog<A7800Write>>, bool),
    /// Neo Geo Pocket T6W28 and DAC writes.
    Ngp(Arc<EventLog<NgpWrite>>),
    /// Atari Lynx Mikey audio writes and board model (Lynx I mono / Lynx II stereo).
    Lynx(Arc<EventLog<LynxWrite>>, LynxAudioBoard),
    /// Game Boy / Game Boy Color APU register writes and silicon revision.
    Gb(Arc<EventLog<GbWrite>>, GbVariant),
}

impl EditorEvents {
    #[must_use]
    pub const fn tick_hz(&self) -> u64 {
        match self {
            Self::Md(_, pal, _) => ticks_per_second(*pal),
            Self::Sms(_, board) => board.ticks_per_second(),
            Self::Ngcd(_, _) => top_sound_rig::ngcd::TICKS_PER_SECOND,
            Self::NeoGeo(_, board, _, _) => board.ticks_per_second(),
            Self::Tia(_, pal) => top_sound_rig::a2600::ticks_per_second(*pal),
            Self::A7800(_, pal) => a7800::timebase(*pal).ticks_per_second(),
            Self::Ngp(_) => top_sound_rig::ngp::TICKS_PER_SECOND,
            Self::Lynx(_, board) => board.ticks_per_second(),
            Self::Gb(_, _) => top_sound_rig::gb::TICKS_PER_SECOND,
        }
    }

    fn rig(&self) -> EditorRig {
        match self {
            Self::Md(log, pal, expansion) => BoardRig::Md(Box::new(SoundRig::with_expansion(
                log.clone(),
                *pal,
                *expansion,
            ))),
            Self::Sms(log, board) => BoardRig::Sms(Box::new(SmsRig::new(log.clone(), *board))),
            Self::Ngcd(log, pcm) => BoardRig::Ngcd(Box::new(NgcdRig::new(log.clone(), pcm))),
            Self::NeoGeo(log, board, va, vb) => BoardRig::NeoGeo(Box::new(NeoGeoRig::new(
                log.clone(),
                *board,
                va,
                vb.as_deref(),
            ))),
            Self::Tia(log, pal) => {
                BoardRig::A2600(Box::new(TiaRig::with_boot(log.clone(), *pal, BOOT_LINES)))
            }
            Self::A7800(log, pal) => BoardRig::A7800(Box::new(A7800Rig::new(log.clone(), *pal))),
            Self::Ngp(log) => BoardRig::Ngp(Box::new(NgpRig::new(log.clone()))),
            Self::Lynx(log, board) => BoardRig::Lynx(Box::new(LynxRig::new(log.clone(), *board))),
            Self::Gb(log, variant) => BoardRig::Gb(Box::new(GbRig::new(log.clone(), *variant))),
        }
    }
}

type EditorRig = BoardRig<
    Arc<EventLog>,
    Arc<EventLog<SmsWrite>>,
    Arc<EventLog<NgcdWrite>>,
    Arc<EventLog<TiaWrite>>,
    Arc<EventLog<NgpWrite>>,
    Arc<EventLog<NeoGeoWrite>>,
    Arc<EventLog<LynxWrite>>,
    Arc<EventLog<GbWrite>>,
    Arc<EventLog<A7800Write>>,
>;

/// An immutable playback generation and its exclusive end on the sample grid.
/// Include any desired tail in `end`.
pub struct EditorGeneration {
    events: EditorEvents,
    end_tick: u64,
    loop_tick: Option<u64>,
    restart: u64,
}

impl EditorGeneration {
    /// # Errors
    /// The end must fit within the selected clock's tick domain.
    pub fn new(log: Arc<EventLog>, pal: bool, end: u64) -> io::Result<Self> {
        let tick = sample_tick(end, pal);
        if tick == u64::MAX {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "editor end exceeds the tick domain",
            ));
        }
        Self::from_ticks(log, pal, tick, None)
    }

    /// Use the same half-open source windows as the offline renderer.
    /// # Errors
    /// The loop must start before the end.
    pub fn from_ticks(
        log: Arc<EventLog>,
        pal: bool,
        end_tick: u64,
        loop_tick: Option<u64>,
    ) -> io::Result<Self> {
        Self::from_events(
            EditorEvents::Md(log, pal, top_sound_rig::MdExpansion::None),
            end_tick,
            loop_tick,
        )
    }

    /// Build a generation on the clock of the supplied event log.
    ///
    /// # Errors
    /// The loop must start before the end.
    pub fn from_events(
        events: EditorEvents,
        end_tick: u64,
        loop_tick: Option<u64>,
    ) -> io::Result<Self> {
        if loop_tick.is_some_and(|start| start >= end_tick) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty editor loop",
            ));
        }
        Ok(Self {
            events,
            end_tick,
            loop_tick,
            restart: 0,
        })
    }

    /// Restart a pattern cut with the same power-on replay context.
    /// # Errors
    /// Returns an error if the cursor is outside this generation.
    pub fn with_restart(mut self, cursor: u64) -> io::Result<Self> {
        self.check_cursor(cursor)?;
        self.restart = cursor;
        Ok(self)
    }

    fn end(&self) -> u64 {
        first_sample_hz(self.end_tick, self.events.tick_hz())
    }

    fn tick(&self, sample: u64) -> u64 {
        sample_tick_hz(sample, self.events.tick_hz())
    }

    fn check_cursor(&self, cursor: u64) -> io::Result<()> {
        if cursor > self.end() {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "editor cursor exceeds the generation end",
            ))
        } else {
            Ok(())
        }
    }
}

/// Controls a single-use playback endpoint. Dropping the controller joins the
/// worker and invalidates queued audio, even while the device is stalled.
pub struct EditorAudio {
    ring: Arc<Ring>,
    sender: Option<SyncSender<Request>>,
    worker: Option<JoinHandle<()>>,
    errors: Receiver<io::Error>,
}

impl EditorAudio {
    /// Spawn a stopped transport. The output expects requests at 48 kHz.
    /// # Errors
    /// Returns an error if the worker cannot be spawned.
    pub fn spawn(volume: MasterVolume) -> io::Result<(Self, AudioOutput)> {
        Self::spawn_with_block_size(volume, BLOCK_FRAMES)
    }

    fn spawn_with_block_size(
        volume: MasterVolume,
        block_frames: usize,
    ) -> io::Result<(Self, AudioOutput)> {
        debug_assert!((1..=CAPACITY).contains(&block_frames));
        let ring = Arc::new(Ring::new(CAPACITY));
        let output = AudioOutput::new(
            ring.clone(),
            NonZeroU32::new(SAMPLE_RATE).unwrap(),
            volume,
            AudioFamily::MegaDrive,
        );
        let (sender, receiver) = mpsc::sync_channel(0);
        let (report, errors) = mpsc::channel();
        let worker_ring = ring.clone();
        let worker = thread::Builder::new()
            .name("editor-audio".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || run(&receiver, &report, &worker_ring, block_frames))?;
        Ok((
            Self {
                ring,
                sender: Some(sender),
                worker: Some(worker),
                errors,
            },
            output,
        ))
    }

    /// Start or replace playback at `cursor`. Drops pending frames from the
    /// previous cut. Reset-and-replay runs on the worker after acceptance.
    /// # Errors
    /// Returns an error for an invalid cursor or an exited worker.
    pub fn play(&mut self, generation: EditorGeneration, cursor: u64) -> io::Result<()> {
        generation.check_cursor(cursor)?;
        self.request(Command::Play(generation, cursor))
    }

    /// Play a cartridge from song start in the headless Mega Drive.
    ///
    /// # Errors
    /// Returns an error if the worker exited.
    pub fn play_hardware(&mut self, generation: HardwarePreview) -> io::Result<()> {
        self.request(Command::Hardware(generation))
    }

    /// Take an asynchronous playback failure, if any.
    #[must_use]
    pub fn take_error(&self) -> Option<io::Error> {
        self.errors.try_recv().ok()
    }

    /// Flush and reset-and-replay the current generation at `cursor`.
    /// # Errors
    /// Returns an error if stopped, the cursor is invalid, or the worker exited.
    pub fn seek(&mut self, cursor: u64) -> io::Result<()> {
        self.request(Command::Seek(cursor))
    }

    /// Stop playback and discard all queued frames.
    /// # Errors
    /// Returns an error if the worker exited.
    pub fn stop(&mut self) -> io::Result<()> {
        self.request(Command::Stop)
    }

    /// Set whether reaching the exclusive end repeats the loop window. This
    /// affects future rendering. Frames already queued play out in order.
    /// A zero-length generation always stays silent.
    /// # Errors
    /// Returns an error if the worker exited.
    pub fn set_loop(&mut self, enabled: bool) -> io::Result<()> {
        self.request(Command::Loop(enabled))
    }

    /// Canonical frames delivered since the last start or seek.
    #[must_use]
    pub fn frames_delivered(&self) -> u64 {
        self.ring.frames_delivered()
    }

    /// Whether this cut has finished rendering and drained its queue.
    #[must_use]
    pub fn drained(&self) -> bool {
        Ring::mode(self.ring.gate()) == DRAINING && self.ring.observed_fill() == 0
    }

    /// Change device gain and mute independently of the canonical frames.
    pub fn set_master_volume(&self, volume: MasterVolume) {
        self.ring.volume.store(volume.packed(), Relaxed);
    }

    fn request(&mut self, command: Command) -> io::Result<()> {
        let disconnected =
            || io::Error::new(io::ErrorKind::BrokenPipe, "editor audio worker exited");
        let (ack, reply) = mpsc::sync_channel(0);
        self.sender
            .as_ref()
            .ok_or_else(disconnected)?
            .send(Request { command, ack })
            .map_err(|_| disconnected())?;
        reply.recv().map_err(|_| disconnected())?
    }
}

impl Drop for EditorAudio {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.ring.flush(QUIET);
    }
}

struct Request {
    command: Command,
    ack: SyncSender<io::Result<()>>,
}

enum Command {
    Play(EditorGeneration, u64),
    Hardware(HardwarePreview),
    Seek(u64),
    Stop,
    Loop(bool),
}

/// First canonical sample at or after a reference tick.
#[must_use]
pub fn first_sample(tick: u64, pal: bool) -> u64 {
    first_sample_hz(tick, ticks_per_second(pal))
}

/// First canonical sample at or after a board-local tick.
///
/// # Panics
/// Panics if the reference clock rate is zero.
#[must_use]
pub fn first_sample_hz(tick: u64, hz: u64) -> u64 {
    u64::try_from((u128::from(tick) * u128::from(SAMPLE_RATE)).div_ceil(u128::from(hz)))
        .unwrap_or(u64::MAX)
}

/// Board-local tick of a canonical sample.
#[must_use]
pub fn sample_tick_hz(index: u64, hz: u64) -> u64 {
    u64::try_from(u128::from(index) * u128::from(hz) / u128::from(SAMPLE_RATE)).unwrap_or(u64::MAX)
}

struct RigPlayback {
    generation: EditorGeneration,
    rig: EditorRig,
    source_tick: u64,
    output_tick: u64,
    seek_to: u64,
}

impl RigPlayback {
    fn reset(&mut self, cursor: u64) {
        self.rig = self.generation.events.rig();
        self.source_tick = 0;
        self.output_tick = 0;
        self.seek_to = self.generation.end_tick.min(self.generation.tick(cursor));
    }

    fn render(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.rig.replay_window(self.source_tick..end, emit);
        self.output_tick += end - self.source_tick;
        self.source_tick = end;
    }

    fn block_end(&self, block_frames: usize) -> u64 {
        let next = first_sample_hz(self.output_tick, self.generation.events.tick_hz());
        self.source_tick
            .saturating_add(self.generation.tick(next + block_frames as u64) - self.output_tick)
            .min(self.generation.end_tick)
    }

    fn active(&self, looping: bool) -> bool {
        self.source_tick < self.generation.end_tick
            || (looping && self.generation.end() > self.generation.restart)
    }

    fn render_step(&mut self, ring: &Ring, looping: bool, block_frames: usize) {
        if self.source_tick == self.generation.end_tick {
            if let Some(start) = self.generation.loop_tick {
                self.source_tick = start;
                self.seek_to = start;
            } else {
                self.reset(self.generation.restart);
            }
        }
        let end = self.block_end(block_frames);
        if self.source_tick < self.seek_to {
            self.render(end.min(self.seek_to), |_, _| {});
            return;
        }
        let mut writer = ring.writer();
        self.render(end, |_, pcm| {
            assert!(
                writer.push(pcm),
                "editor block exceeded reserved ring space"
            );
        });
        drop(writer);
        if !looping && end == self.generation.end_tick {
            ring.set_mode(DRAINING);
        } else if matches!(Ring::mode(ring.gate()), PRIMING | DRAINING)
            && ring.fill() >= PRIME_FRAMES
        {
            ring.unmute();
        }
    }
}

enum Playback {
    Rig(Box<RigPlayback>),
    Hardware(Box<HardwarePlayback>),
}

impl Playback {
    fn active(&self, looping: bool) -> bool {
        match self {
            Self::Rig(playback) => playback.active(looping),
            Self::Hardware(playback) => looping || !playback.at_end(),
        }
    }

    fn seek(&mut self, cursor: u64, ring: &Ring, looping: bool) -> io::Result<()> {
        match self {
            Self::Rig(playback) => {
                playback.generation.check_cursor(cursor)?;
                ring.flush(PRIMING);
                playback.reset(cursor);
                if playback.seek_to == playback.generation.end_tick && !looping {
                    ring.set_mode(DRAINING);
                }
                Ok(())
            }
            Self::Hardware(playback) if cursor == 0 => {
                playback.restart()?;
                ring.flush(PRIMING);
                Ok(())
            }
            Self::Hardware(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "hardware preview starts from the beginning of the song",
            )),
        }
    }

    fn render_step(&mut self, ring: &Ring, looping: bool, block_frames: usize) -> io::Result<()> {
        match self {
            Self::Rig(playback) => playback.render_step(ring, looping, block_frames),
            Self::Hardware(playback) => {
                let mut writer = ring.writer();
                playback.render(block_frames, |pcm| {
                    assert!(
                        writer.push(pcm),
                        "hardware block exceeded reserved ring space"
                    );
                })?;
                drop(writer);
                if !looping && playback.at_end() {
                    ring.set_mode(DRAINING);
                } else if Ring::mode(ring.gate()) == PRIMING && ring.fill() >= PRIME_FRAMES {
                    ring.unmute();
                }
            }
        }
        Ok(())
    }
}

fn run(
    receiver: &Receiver<Request>,
    errors: &mpsc::Sender<io::Error>,
    ring: &Ring,
    block_frames: usize,
) {
    let mut playback: Option<Playback> = None;
    let mut looping = false;
    loop {
        let active = playback.as_mut().filter(|p| p.active(looping));
        let request = if let Some(p) = active {
            if CAPACITY - ring.fill() >= block_frames {
                match receiver.try_recv() {
                    Ok(request) => request,
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => {
                        if let Err(error) = p.render_step(ring, looping, block_frames) {
                            playback = None;
                            ring.flush(QUIET);
                            let _ = errors.send(error);
                        }
                        continue;
                    }
                }
            } else {
                match receiver.recv_timeout(REFILL_WAIT) {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => continue,
                }
            }
        } else {
            let Ok(request) = receiver.recv() else { break };
            request
        };
        let result = match request.command {
            Command::Play(generation, seek_to) => {
                ring.flush(PRIMING);
                let seek_to = generation.end_tick.min(generation.tick(seek_to));
                if seek_to == generation.end_tick && !looping {
                    ring.set_mode(DRAINING);
                }
                playback = Some(Playback::Rig(Box::new(RigPlayback {
                    rig: generation.events.rig(),
                    generation,
                    source_tick: 0,
                    output_tick: 0,
                    seek_to,
                })));
                Ok(())
            }
            Command::Hardware(HardwarePreview(preview)) => {
                ring.flush(PRIMING);
                playback = Some(Playback::Hardware(preview));
                Ok(())
            }
            Command::Seek(cursor) => playback.as_mut().map_or_else(
                || {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "editor playback is stopped",
                    ))
                },
                |playback| playback.seek(cursor, ring, looping),
            ),
            Command::Stop => {
                ring.flush(QUIET);
                playback = None;
                Ok(())
            }
            Command::Loop(enabled) => {
                if enabled && ring.observed_fill() == 0 && Ring::mode(ring.gate()) == DRAINING {
                    ring.set_mode(PRIMING);
                }
                looping = enabled;
                if !enabled && playback.as_ref().is_some_and(|p| !p.active(false)) {
                    ring.set_mode(DRAINING);
                }
                Ok(())
            }
        };
        let _ = request.ack.send(result);
    }
}

#[cfg(test)]
mod tests;
