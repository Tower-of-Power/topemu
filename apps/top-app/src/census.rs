// SPDX-License-Identifier: MPL-2.0
//! `topemu --census`: what one emulated field costs the host, measured the
//! same way for every system the desktop can launch.
//!
//! The game goes through the desktop's own launch path and the ordinary
//! runtime driver, in timer-paced Play with software video and a null sound
//! device. No window opens. A clock that never waits makes the core thread run
//! flat out. The driver asks that clock to wait once per field, so the clock
//! is also the meter: it reads the counters of the core thread there. A sample
//! holds everything the driver does for a field, such as the picture copy, the
//! audio submission and the rewind capture, and none of the waiting. The
//! driver also reads the time at fixed places of a field, which cut the sample
//! into parts. The rewind capture is the difference between two runs.
//!
//! See `docs/tools/system-census.md` for the columns.
use std::{
    ffi::OsString,
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use top_gfx::FramePacket;
use top_mcp::LoadRequest;
use top_runtime::{
    Clock, Command, CommandError, Event, PlaybackConfig, Reply, RuntimeOptions, Status,
    input::{Button, Control, ControlChange, Input, Layout, ScriptedInput, default_bindings},
    performance::{STAGES, Stage},
};

use crate::{GameRuntime, launch::Staged, mcp::Host};

const USAGE: &str = "Expected --census MEDIA [--warmup N] [--fields N] [--system NAME] \
[--input FILE] [--stages] [--config PATH] [--bios-dir DIR].";
/// Of the host, for one field. Only ends the wait for a machine that hangs.
const PATIENCE: Duration = Duration::from_secs(60);
/// `RetroPad` bit order.
const BUTTONS: [Button; 12] = [
    Button::B,
    Button::Y,
    Button::Select,
    Button::Start,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::A,
    Button::X,
    Button::L,
    Button::R,
];

struct Options {
    media: PathBuf,
    system: Option<String>,
    /// Fields from power-on that are run and not counted.
    warmup: usize,
    /// Fields counted after them.
    fields: usize,
    input: Vec<PadChange>,
    stages: bool,
}

/// The whole state of one pad from a field on, as in a `--headless` script.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct PadChange {
    field: u64,
    port: u8,
    buttons: u16,
}

impl Options {
    /// The census options, and the ones that belong to the launch host.
    fn parse(media: &OsString, args: &[OsString]) -> io::Result<(Self, Vec<OsString>)> {
        let mut options = Self {
            media: media.into(),
            system: None,
            warmup: 600,
            fields: 1200,
            input: Vec::new(),
            stages: false,
        };
        let mut host = Vec::new();
        let mut args = args.iter();
        while let Some(key) = args.next() {
            if key == "--stages" {
                options.stages = true;
                continue;
            }
            let value = args.next().ok_or_else(|| io::Error::other(USAGE))?;
            let count = || {
                value
                    .to_str()
                    .and_then(|text| text.parse().ok())
                    .ok_or_else(|| io::Error::other(USAGE))
            };
            match key.to_str() {
                Some("--fields") => options.fields = count()?,
                Some("--warmup") => options.warmup = count()?,
                Some("--system") => options.system = Some(value.to_string_lossy().into_owned()),
                Some("--input") => options.input = serde_json::from_slice(&fs::read(value)?)?,
                Some("--config" | "--bios-dir") => host.extend([key.clone(), value.clone()]),
                _ => return Err(io::Error::other(USAGE)),
            }
        }
        // The first field ends at the first reading, so it is never counted.
        if options.warmup == 0 || options.fields == 0 {
            return Err(io::Error::other("--warmup and --fields must be positive."));
        }
        if options.input.iter().any(|pad| pad.port > 1) {
            return Err(io::Error::other("Scripted input has ports 0 and 1."));
        }
        Ok((options, host))
    }

    fn provider(&self) -> ScriptedInput {
        let mut script = ScriptedInput::default();
        let mut held = [0_u16; 2];
        for pad in &self.input {
            let old = std::mem::replace(&mut held[usize::from(pad.port)], pad.buttons);
            for (bit, button) in BUTTONS.into_iter().enumerate() {
                if (old ^ pad.buttons) >> bit & 1 != 0 {
                    script.push(
                        pad.field,
                        ControlChange {
                            control: Control::Gamepad(pad.port, button),
                            pressed: pad.buttons >> bit & 1 != 0,
                        },
                    );
                }
            }
        }
        script
    }
}

/// User-mode instructions retired by a thread, on Linux where the kernel
/// grants the counter. A count that was not running all the time is dropped,
/// never scaled.
struct Instructions {
    #[cfg(target_os = "linux")]
    counter: Option<perf_event::Counter>,
}

impl Instructions {
    /// The calling thread, with the threads it starts from now on if
    /// `children`.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn start(children: bool) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            counter: {
                let mut builder = perf_event::Builder::new().observe_self();
                builder.pinned(!children).inherit(children);
                builder
                    .build()
                    .and_then(|mut counter| counter.enable().map(|()| counter))
                    .ok()
            },
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(clippy::unused_self))]
    fn read(&mut self) -> Option<u64> {
        #[cfg(target_os = "linux")]
        return self.times().map(|times| times.count);
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// The kernel can report a counter that ran for longer than it was enabled,
    /// and the crate panics on it. Read again, and give the count up if it stays.
    #[cfg(target_os = "linux")]
    fn times(&mut self) -> Option<perf_event::CountAndTime> {
        let counter = self.counter.as_mut()?;
        (0..3).find_map(|_| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                counter.read_count_and_time().ok()
            }))
            .ok()
        })?
    }

    /// Whether the counter ran for as long as it was enabled.
    #[cfg_attr(not(target_os = "linux"), allow(clippy::unused_self))]
    fn whole(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        return self
            .counter
            .as_mut()
            .is_some_and(|counter| counter.disable().is_ok())
            && self
                .times()
                .is_some_and(|times| times.time_running == times.time_enabled);
        #[cfg(not(target_os = "linux"))]
        false
    }
}

/// The core thread at one moment: host time and instructions retired.
#[derive(Clone, Copy)]
struct Mark {
    at: Instant,
    /// Spent in disc reads so far, by the runtime's own count.
    disc: Duration,
    instructions: Option<u64>,
}

/// What passed between two marks.
#[derive(Clone, Copy, Debug, Default)]
struct Cost {
    wall: Duration,
    disc: Duration,
    instructions: Option<u64>,
}

impl Mark {
    fn since(self, start: Self) -> Cost {
        Cost {
            wall: self.at - start.at,
            disc: self.disc.saturating_sub(start.disc),
            instructions: self
                .instructions
                .zip(start.instructions)
                .and_then(|(end, start)| end.checked_sub(start)),
        }
    }
}

struct Sample {
    whole: Cost,
    /// `None` for the rare field that read the clock at another place.
    parts: Option<Parts>,
}

impl Sample {
    /// What the parts leave.
    fn other(&self) -> Option<Cost> {
        let Parts {
            machine,
            rewind,
            audio,
        } = self.parts?;
        let counted = [machine, rewind, audio].map(|part| part.instructions);
        Some(Cost {
            wall: self
                .whole
                .wall
                .saturating_sub(machine.wall + rewind.wall + audio.wall),
            disc: Duration::ZERO,
            instructions: self
                .whole
                .instructions
                .zip(counted.into_iter().sum::<Option<u64>>())
                .map(|(whole, counted)| whole.saturating_sub(counted)),
        })
    }
}

impl Cost {
    fn without_disc(self) -> Self {
        Self {
            wall: self.wall.saturating_sub(self.disc),
            ..self
        }
    }
}

/// The parts of `top_runtime::diagnostics::FieldParts`. The runtime reads its
/// clock where each one starts and ends, which puts a count on them too.
#[derive(Clone, Copy)]
struct Parts {
    /// The session's run, its disc reads and the copy of the picture.
    machine: Cost,
    rewind: Cost,
    /// Resampling and submission.
    audio: Cost,
}

/// Clock readings of one paced field with the runtime's account of the field
/// on: the end of the wait, the driver loop, the opening of the account, the
/// log's own, both ends of the machine, the log, both ends of the rewind
/// capture, the pacer, both ends of the audio, and the loop again.
const FIELD_READINGS: usize = 13;
/// Readings between two waits when no field ran: the end of the wait and the
/// driver loop. The log's health report asks for such a wait.
const IDLE_READINGS: usize = 2;

/// What the clock read, once every field has run.
struct Readings {
    samples: Vec<Sample>,
    /// Mean of the other threads of the process over the counted fields.
    other_threads: Option<u64>,
    /// Emulated time of the counted fields.
    emulated: Duration,
}

struct Metering {
    now: Duration,
    /// Waits seen, one per field.
    fields: usize,
    core: Option<Instructions>,
    process: Instructions,
    /// The process count and the emulated time where the counted fields start.
    base: Option<(Option<u64>, Duration)>,
    /// When the driver took over again.
    resumed: Option<Mark>,
    /// The driver's clock readings since then.
    readings: Vec<Mark>,
    samples: Vec<Sample>,
    done: mpsc::Sender<Readings>,
}

impl Metering {
    fn mark(&mut self) -> Mark {
        let instructions = self.core.as_mut().and_then(Instructions::read);
        Mark {
            at: Instant::now(),
            disc: top_content::disc_read_time(),
            instructions,
        }
    }

    fn finish(&mut self) {
        let mut samples = std::mem::take(&mut self.samples);
        if !self.core.as_mut().is_some_and(Instructions::whole) {
            for sample in &mut samples {
                sample.whole.instructions = None;
                if let Some(parts) = &mut sample.parts {
                    parts.machine.instructions = None;
                    parts.rewind.instructions = None;
                    parts.audio.instructions = None;
                }
            }
        }
        let (process, from) = self.base.unwrap_or_default();
        let own: Option<u64> = samples.iter().map(|field| field.whole.instructions).sum();
        let other_threads = self
            .process
            .read()
            .zip(process)
            .zip(own)
            .map(|((end, start), own)| {
                end.saturating_sub(start).saturating_sub(own) / samples.len() as u64
            });
        // The receiver may have given up.
        let _ = self.done.send(Readings {
            samples,
            other_threads,
            emulated: self.now.saturating_sub(from),
        });
    }
}

/// Host time that jumps to every deadline, until the last field has run.
struct MeterClock {
    warmup: usize,
    last: usize,
    state: Mutex<Metering>,
}

impl MeterClock {
    /// Made on the thread that starts the runtime, so that the process count
    /// holds every thread of the game.
    fn new(options: &Options) -> (Self, mpsc::Receiver<Readings>) {
        let (done, readings) = mpsc::channel();
        let clock = Self {
            warmup: options.warmup,
            last: options.warmup + options.fields,
            state: Mutex::new(Metering {
                now: Duration::ZERO,
                fields: 0,
                core: None,
                process: Instructions::start(true),
                base: None,
                resumed: None,
                readings: Vec::with_capacity(16),
                samples: Vec::with_capacity(options.fields),
                done,
            }),
        };
        (clock, readings)
    }

    fn lock(&self) -> MutexGuard<'_, Metering> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for MeterClock {
    fn now(&self) -> Duration {
        let mut state = self.lock();
        if state.resumed.is_some() {
            let mark = state.mark();
            state.readings.push(mark);
        }
        state.now
    }

    fn wait_until(&self, deadline: Duration) {
        let mut state = self.lock();
        if state.fields == self.last {
            drop(state);
            // The deadline stays ahead, so the machine rests at the last field
            // until a command arrives.
            thread::park();
            return;
        }
        if state.core.is_none() {
            state.core = Some(Instructions::start(false));
        }
        if state.resumed.is_some() && state.readings.len() <= IDLE_READINGS {
            state.readings.clear();
            state.now = state.now.max(deadline);
            state.resumed = Some(state.mark());
            return;
        }
        let end = state.mark();
        state.fields += 1;
        if let Some(start) = state.resumed.take()
            && state.fields > self.warmup
        {
            let parts = <[Mark; FIELD_READINGS]>::try_from(state.readings.as_slice())
                .ok()
                .map(|marks| Parts {
                    machine: marks[5].since(marks[4]),
                    rewind: marks[8].since(marks[7]),
                    audio: marks[11].since(marks[10]),
                });
            state.samples.push(Sample {
                whole: end.since(start),
                parts,
            });
        }
        state.readings.clear();
        state.now = state.now.max(deadline);
        if state.fields == self.warmup {
            state.base = Some((state.process.read(), state.now));
        }
        if state.fields == self.last {
            state.finish();
            return;
        }
        state.resumed = Some(state.mark());
    }
}

/// p50, p99 and worst of one measure over the counted fields.
#[derive(Debug, Serialize)]
struct Spread<T> {
    p50: T,
    p99: T,
    worst: T,
}

impl<T: Copy> Spread<T> {
    fn of(mut values: Vec<T>, order: impl Fn(&T, &T) -> std::cmp::Ordering) -> Option<Self> {
        values.sort_by(order);
        let at = |percent: usize| {
            values.get((values.len() * percent / 100).min(values.len().saturating_sub(1)))
        };
        Some(Self {
            p50: *at(50)?,
            p99: *at(99)?,
            worst: *at(100)?,
        })
    }
}

/// The spread of a set of costs. A difference of two runs can be negative.
#[derive(Debug, Serialize)]
struct Figures {
    ms: Spread<f64>,
    instructions: Option<Spread<u64>>,
}

/// Signed milliseconds and instructions of one field.
type Figure = (f64, Option<u64>);

fn figure(cost: Cost) -> Figure {
    (milliseconds(cost.wall), cost.instructions)
}

impl Figures {
    fn of(fields: impl IntoIterator<Item = Figure>) -> Option<Self> {
        let (ms, counts): (Vec<_>, Vec<_>) = fields.into_iter().unzip();
        Some(Self {
            ms: Spread::of(ms, f64::total_cmp)?,
            instructions: counts
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .and_then(|counts| Spread::of(counts, u64::cmp)),
        })
    }
}

/// One run, printed as one line.
#[derive(Debug, Serialize)]
struct Row {
    system: String,
    /// Of the media file. A disc also has the hash of its raw data track, which
    /// does not change with the container.
    sha1: String,
    data_sha1: Option<String>,
    /// The execution profile of a system that has more than one.
    profile: Option<&'static str>,
    rewind: bool,
    warmup: usize,
    fields: usize,
    /// Emulated time per field, which is what a field may cost in real time.
    budget_ms: f64,
    /// Everything the core thread does for a field.
    field: Option<Figures>,
    /// The session's run and the copy of the picture. The time leaves out the
    /// disc reads; the instructions hold them.
    machine: Option<Figures>,
    disc_ms: Option<Spread<f64>>,
    rewind_capture: Option<Figures>,
    audio: Option<Figures>,
    /// Status, commands, saves and handing the picture over.
    other: Option<Figures>,
    /// Fields that the parts hold. They leave out a field that changes mode.
    split_fields: usize,
    /// Mean per field of every thread but the core one.
    other_threads_instructions: Option<u64>,
    /// From the declared sample and field rates.
    audio_frames_per_field: f64,
    /// The null device pulls what the runtime resampled; it plays nothing.
    device_time: &'static str,
    /// `None` when the session refused to save; `state_error` says why.
    state_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state_error: Option<String>,
    /// Mean stored bytes of a rewind cut, its picture included.
    rewind_cut_bytes: Option<usize>,
    /// The rewind ring reached its memory limit.
    rewind_limited: bool,
    /// Share of the field per stage, in percent, from the runtime's sampled
    /// stage timer.
    #[serde(skip_serializing_if = "Option::is_none")]
    stages: Option<Vec<(&'static str, f64)>>,
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.
}

fn layout(staged: &Staged) -> Layout {
    if staged.is_libretro() {
        Layout::Libretro
    } else if staged.tdo_titles().is_some() {
        Layout::Snes
    } else if staged.pcfx().is_some() {
        Layout::PcFx
    } else if staged.ngcd_titles().is_some() {
        Layout::NeoGeoCd
    } else {
        crate::desktop::input_layout_or_default(Some(staged.hardware_family()))
    }
}

/// Take events until `wanted` answers. `Err` when the machine fails, or when it
/// stops while it is `measuring`; after that a stop is the answer to `UserPause`.
fn events<T>(
    game: &GameRuntime,
    measuring: bool,
    mut wanted: impl FnMut(Option<&Event>) -> io::Result<Option<T>>,
) -> io::Result<T> {
    let mut packet = Vec::new();
    let mut progress = (Instant::now(), game.runtime.status().cut);
    loop {
        if let Some(answer) = wanted(None)? {
            return Ok(answer);
        }
        let gone = game.runtime.events().disconnected();
        game.drain(&mut packet);
        for event in packet.drain(..) {
            match &event {
                Event::Stopped(reason) if measuring => {
                    return Err(io::Error::other(format!("The machine stopped: {reason:?}")));
                }
                Event::RewindCaptureFailed(error) => {
                    return Err(io::Error::other(format!("No rewind capture: {error:?}")));
                }
                Event::InputFailed(error) => {
                    return Err(io::Error::other(format!("Input refused: {error:?}")));
                }
                Event::ConsoleOff(_) => {
                    return Err(io::Error::other("The console switched itself off."));
                }
                _ => {}
            }
            if let Some(answer) = wanted(Some(&event))? {
                return Ok(answer);
            }
        }
        if gone {
            return Err(io::Error::other("The core thread is gone."));
        }
        let cut = game.runtime.status().cut;
        if cut != progress.1 {
            progress = (Instant::now(), cut);
        } else if progress.0.elapsed() > PATIENCE {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn command(game: &mut GameRuntime, command: Command) -> io::Result<Reply> {
    let sent = game.send(command)?;
    events(game, false, |event| match event {
        Some(Event::Command { tag, result }) if *tag == sent => match result {
            Ok(Reply::State(state)) => Ok(Some(Reply::State(state.clone()))),
            Ok(_) => Ok(Some(Reply::Done)),
            Err(CommandError::Io(error)) => Err(io::Error::other(error.to_string())),
            Err(error) => Err(io::Error::other(format!("The session refused: {error:?}"))),
        },
        _ => Ok(None),
    })
}

/// Pause at the end of the field and save, as a player does. A refused save
/// is an answer of its own.
fn save(game: &mut GameRuntime) -> io::Result<(Status, io::Result<Reply>)> {
    // Not `Pause`, the debugger's: that one may stop inside a field, where a
    // session refuses to save.
    command(game, Command::UserPause)?;
    let status = game.runtime.status();
    let state = command(
        game,
        Command::Save {
            label: "census".into(),
        },
    )
    .map_err(|error| {
        // A session saves only at the end of a complete field, so say what the
        // last picture knew of its field.
        let field = match game.frames.take() {
            Some(FramePacket::Software(frame)) => frame.as_frame().field.copied(),
            _ => None,
        };
        let field = field.map_or("no field in the last picture".into(), |field| {
            format!(
                "field complete {}, aligned {}, ends at the cut {}",
                field.complete,
                field.aligned,
                field.end == status.cut
            )
        });
        io::Error::other(format!(
            "{error}; slot ready {}, {field}",
            status.slot_ready
        ))
    });
    Ok((status, state))
}

/// Share of each stage in percent, the largest first.
fn shares(spent: &[Duration; STAGES]) -> Vec<(&'static str, f64)> {
    let total: Duration = spent.iter().sum();
    let mut shares: Vec<_> = Stage::ALL
        .iter()
        .map(|&stage| {
            let share = spent[stage as usize].as_secs_f64() / total.as_secs_f64();
            (stage.label(), (share * 1000.).round() / 10.)
        })
        .filter(|&(_, share)| share > 0.)
        .collect();
    shares.sort_by(|a, b| b.1.total_cmp(&a.1));
    shares
}

#[allow(clippy::cast_precision_loss)] // Host-only report arithmetic.
fn measure(
    staged: &Staged,
    options: &Options,
    sha1: &str,
    rewind: bool,
    split: bool,
) -> io::Result<Row> {
    let (clock, readings) = MeterClock::new(options);
    let input = (!options.input.is_empty())
        .then(|| Input::for_layout(options.provider(), default_bindings(), layout(staged)));
    let mut game = staged
        .spawn(
            clock,
            RuntimeOptions {
                input,
                playback: PlaybackConfig {
                    rewind_enabled: rewind,
                    ..PlaybackConfig::default()
                },
                ..RuntimeOptions::default()
            },
        )
        .map_err(|refusal| io::Error::other(refusal.problem.summary))?;
    if split {
        command(&mut game, Command::Performance(true))?;
    }
    // The runtime keeps the account of a field only for its log or panel.
    game.runtime
        .set_diagnostic_sink(Some(Box::new(|_, _| ())))?;
    command(&mut game, Command::Resume)?;
    let mut spent = [Duration::ZERO; STAGES];
    let mut field = 0;
    let readings = events(&game, true, |event| {
        if let Some(Event::Performance(frame)) = event {
            field += 1;
            if let Some(sample) = &frame.stages
                && field > options.warmup
            {
                for (total, wall) in spent.iter_mut().zip(sample.wall) {
                    *total += wall;
                }
            }
        }
        match readings.try_recv() {
            Ok(readings) => Ok(Some(readings)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(error) => Err(io::Error::other(error)),
        }
    })?;
    let (status, state) = save(&mut game)?;
    game.runtime.shutdown()?;

    let samples = readings.samples;
    let parts = || samples.iter().filter_map(|sample| sample.parts);
    let audio = status.av_info.map_or(0., |av| {
        let ratio =
            |ratio: top_host_api::Ratio| ratio.numerator as f64 / ratio.denominator.get() as f64;
        ratio(av.sample_rate) / ratio(av.fps)
    });
    let (cuts, bytes) = status.rewind_storage;
    let media = staged.diagnostic_media(None);
    let row = Row {
        system: staged.system_label(),
        sha1: sha1.into(),
        data_sha1: media.content_sha1(),
        profile: media.execution_profile,
        rewind,
        warmup: options.warmup,
        fields: samples.len(),
        budget_ms: milliseconds(readings.emulated) / samples.len() as f64,
        field: Figures::of(samples.iter().map(|sample| figure(sample.whole))),
        machine: Figures::of(parts().map(|parts| figure(parts.machine.without_disc()))),
        disc_ms: Spread::of(
            parts()
                .map(|parts| milliseconds(parts.machine.disc))
                .collect(),
            f64::total_cmp,
        ),
        rewind_capture: rewind
            .then(|| Figures::of(parts().map(|parts| figure(parts.rewind))))
            .flatten(),
        audio: Figures::of(parts().map(|parts| figure(parts.audio))),
        other: Figures::of(samples.iter().filter_map(Sample::other).map(figure)),
        split_fields: parts().count(),
        other_threads_instructions: readings.other_threads,
        audio_frames_per_field: audio,
        device_time: "not included",
        state_bytes: match &state {
            Ok(Reply::State(state)) => Some(state.len()),
            _ => None,
        },
        state_error: state.err().map(|error| error.to_string()),
        rewind_cut_bytes: rewind.then(|| bytes.checked_div(cuts)).flatten(),
        rewind_limited: status.rewind_memory_limited,
        stages: split.then(|| shares(&spent)),
    };
    Ok(row)
}

fn file_sha1(path: &Path) -> io::Result<String> {
    let mut hash = Sha1::new();
    let mut file = fs::File::open(path)?;
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            count => hash.update(&buffer[..count]),
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// Run the media from power-on with rewind off and then on, and print one line
/// of JSON for each. `--stages` adds a run with the stage timer.
pub(crate) fn run(media: &OsString, args: &[OsString]) -> io::Result<()> {
    let (options, host) = Options::parse(media, args)?;
    let host = Host::parse(&host)?;
    let sha1 = file_sha1(&options.media)?;
    let run = |rewind, stages| {
        // Each run gets an empty data folder: no save of the last one.
        let (staged, _scratch) = host
            .stage(&LoadRequest {
                path: options.media.clone(),
                system: options.system.clone(),
                ..LoadRequest::default()
            })
            .map_err(|error| io::Error::other(error.0))?;
        let row = measure(&staged, &options, &sha1, rewind, stages)?;
        println!("{}", serde_json::to_string(&row)?);
        io::Result::Ok(())
    };
    run(false, false)?;
    run(true, false)?;
    if options.stages {
        run(false, true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> io::Result<(Options, Vec<OsString>)> {
        Options::parse(
            &"game.bin".into(),
            &args.iter().map(OsString::from).collect::<Vec<_>>(),
        )
    }

    fn options(warmup: usize, fields: usize) -> Options {
        let (warmup, fields) = (warmup.to_string(), fields.to_string());
        parse(&["--warmup", &warmup, "--fields", &fields])
            .unwrap()
            .0
    }

    #[test]
    fn the_host_keeps_its_own_options() {
        let (options, host) =
            parse(&["--fields", "9", "--bios-dir", "firmware", "--stages"]).unwrap();
        assert_eq!(
            (options.warmup, options.fields, options.stages),
            (600, 9, true)
        );
        assert_eq!(host, ["--bios-dir", "firmware"]);
        assert!(parse(&["--fields"]).is_err());
        assert!(parse(&["--fields", "0"]).is_err());
        assert!(parse(&["--warmup", "0"]).is_err());
        assert!(parse(&["--window", "yes"]).is_err());
    }

    #[test]
    fn a_script_becomes_the_changes_between_its_pads() {
        let mut options = options(1, 9);
        options.input = serde_json::from_str(
            r#"[{"field":3,"port":0,"buttons":9},{"field":5,"port":0,"buttons":8}]"#,
        )
        .unwrap();
        let mut script = options.provider();
        let mut at = |field| {
            let mut changes = Vec::new();
            top_runtime::input::InputProvider::poll(&mut script, field, &mut |change| {
                changes.push((change.control, change.pressed));
            });
            changes
        };
        assert_eq!(
            at(3),
            [
                (Control::Gamepad(0, Button::B), true),
                (Control::Gamepad(0, Button::Start), true)
            ]
        );
        assert_eq!(at(5), [(Control::Gamepad(0, Button::B), false)]);
    }

    #[test]
    fn the_clock_samples_the_fields_after_the_warm_up_and_then_rests() {
        let (clock, readings) = MeterClock::new(&options(2, 3));
        for field in 1..=5 {
            assert!(readings.try_recv().is_err());
            // The fourth field reads the clock once more, so it has no parts.
            for _ in 0..FIELD_READINGS + usize::from(field == 4) {
                clock.now();
            }
            if field == 3 {
                // The log's health report is due before the next field.
                clock.wait_until(Duration::from_millis(50));
                clock.now();
                clock.now();
            }
            clock.wait_until(Duration::from_millis(20) * field);
        }
        let readings = readings.try_recv().unwrap();
        let split: Vec<_> = readings.samples.iter().map(|s| s.parts.is_some()).collect();
        assert_eq!(split, [true, false, true]);
        assert_eq!(readings.emulated, Duration::from_millis(60));
        thread::current().unpark();
        clock.wait_until(Duration::from_secs(9));
        assert_eq!(clock.now(), Duration::from_millis(100));
    }

    #[test]
    fn spreads_stay_inside_the_samples() {
        let spread = Spread::of(vec![4, 1, 3, 2], i32::cmp).unwrap();
        assert_eq!((spread.p50, spread.p99, spread.worst), (3, 4, 4));
        assert!(Spread::of(Vec::<i32>::new(), i32::cmp).is_none());
    }
}
