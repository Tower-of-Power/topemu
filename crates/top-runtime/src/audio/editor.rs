// SPDX-License-Identifier: MPL-2.0
//! Music editor transport at the canonical 48 kHz stereo boundary.
//!
//! The worker is the sole producer and owns all chip state. Commands are
//! accepted between bounded render steps, including during reset-and-replay.
//! Device code must clear any PCM it has staged when the transport flushes.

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

pub use top_sound_rig::{EventLog, SAMPLE_RATE};
use top_sound_rig::{SoundRig, sample_tick};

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

/// An immutable playback generation and its exclusive end on the sample grid.
/// Include any desired tail in `end`.
pub struct EditorGeneration {
    log: Arc<EventLog>,
    pal: bool,
    end: u64,
}

impl EditorGeneration {
    /// # Errors
    /// The end must fit within the selected clock's tick domain.
    pub fn new(log: Arc<EventLog>, pal: bool, end: u64) -> io::Result<Self> {
        if sample_tick(end, pal) == u64::MAX {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "editor end exceeds the tick domain",
            ));
        }
        Ok(Self { log, pal, end })
    }

    fn rig(&self) -> SoundRig<Arc<EventLog>> {
        SoundRig::new(self.log.clone(), self.pal)
    }

    fn check_cursor(&self, cursor: u64) -> io::Result<()> {
        if cursor > self.end {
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
        let ring = Arc::new(Ring::new(CAPACITY));
        let output = AudioOutput::new(
            ring.clone(),
            NonZeroU32::new(SAMPLE_RATE).unwrap(),
            volume,
            AudioFamily::MegaDrive,
        );
        let (sender, receiver) = mpsc::sync_channel(0);
        let worker_ring = ring.clone();
        let worker = thread::Builder::new()
            .name("editor-audio".into())
            .spawn(move || run(&receiver, &worker_ring, block_frames))?;
        Ok((
            Self {
                ring,
                sender: Some(sender),
                worker: Some(worker),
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

    /// Set whether reaching the exclusive end resets to sample zero. This
    /// affects future rendering. Frames already queued play out in order.
    /// A zero-length generation always stays silent.
    /// # Errors
    /// Returns an error if the worker exited.
    pub fn set_loop(&mut self, enabled: bool) -> io::Result<()> {
        self.request(Command::Loop(enabled))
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
    Seek(u64),
    Stop,
    Loop(bool),
}

struct Playback {
    generation: EditorGeneration,
    rig: SoundRig<Arc<EventLog>>,
    next: u64,
    seek_to: u64,
}

impl Playback {
    fn reset(&mut self, cursor: u64) {
        self.rig = self.generation.rig();
        self.next = 0;
        self.seek_to = cursor;
    }

    fn render(&mut self, count: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.next += count;
        self.rig
            .render_until(sample_tick(self.next, self.generation.pal), emit);
    }

    fn render_step(&mut self, ring: &Ring, looping: bool, block_frames: usize) {
        let end = self.generation.end;
        if self.next < self.seek_to {
            self.render(
                (self.seek_to - self.next).min(block_frames as u64),
                |_, _| {},
            );
            return;
        }
        if self.next == end {
            self.reset(0);
        }
        let count = (end - self.next).min(block_frames as u64);
        if !looping && self.next + count == end {
            ring.set_mode(DRAINING);
        }
        let mut writer = ring.writer();
        self.render(count, |_, pcm| {
            assert!(
                writer.push(pcm),
                "editor block exceeded reserved ring space"
            );
        });
        drop(writer);
        let mode = Ring::mode(ring.gate());
        if (mode == PRIMING && ring.fill() >= PRIME_FRAMES) || (looping && mode == DRAINING) {
            ring.unmute();
        }
    }
}

fn run(receiver: &Receiver<Request>, ring: &Ring, block_frames: usize) {
    let mut playback: Option<Playback> = None;
    let mut looping = false;
    loop {
        let active = playback
            .as_mut()
            .filter(|p| p.next < p.generation.end || (looping && p.generation.end > 0));
        let request = if let Some(p) = active {
            if p.next < p.seek_to || CAPACITY - ring.fill() >= block_frames {
                match receiver.try_recv() {
                    Ok(request) => request,
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => {
                        p.render_step(ring, looping, block_frames);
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
                playback = Some(Playback {
                    rig: generation.rig(),
                    generation,
                    next: 0,
                    seek_to,
                });
                Ok(())
            }
            Command::Seek(cursor) => playback.as_mut().map_or_else(
                || {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "editor playback is stopped",
                    ))
                },
                |p| {
                    p.generation.check_cursor(cursor)?;
                    ring.flush(PRIMING);
                    p.reset(cursor);
                    Ok(())
                },
            ),
            Command::Stop => {
                ring.flush(QUIET);
                playback = None;
                Ok(())
            }
            Command::Loop(enabled) => {
                looping = enabled;
                if !enabled
                    && playback
                        .as_ref()
                        .is_some_and(|p| p.next == p.generation.end)
                {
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
