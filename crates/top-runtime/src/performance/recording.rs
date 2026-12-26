// SPDX-License-Identifier: MPL-2.0
//! Frontend performance recording. No game data or filesystem paths in rows.
use super::latency::Latency;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU64, AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{CaptureKind, PictureActivity, RewindActivity, Status, diagnostics::FieldParts};

pub const LIMIT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Frame {
    pub host_ns: u64,
    pub interval_ms: Option<f64>,
    /// Absent on a UI-only redraw or a rewind picture (no forward field).
    pub emulation_ms: Option<f64>,
    pub core_idle_ms: Option<f64>,
    pub drawable_wait_ms: Option<f64>,
    pub upload_encode_ms: f64,
    /// Includes driver / vsync blocking that SDL cannot further separate.
    pub submit_present_ms: f64,
    pub frontend_ms: f64,
    pub frontend_sleep_ms: f64,
    pub audio_fill_samples: usize,
    pub underrun_events: u64,
    pub speed_percent: f64,
    pub audio_band: Option<crate::AudioBand>,
    pub pacing: Option<crate::PacingMode>,
    pub missed_deadlines: Option<u64>,
    pub timer_slips: Option<u64>,
    pub fast_forward: bool,
    pub rewind: bool,
    /// When the present call was entered, on the clock of `host_ns`. Absent
    /// from older recordings and from a presentation made without a clock.
    #[serde(default)]
    pub present_submitted_ns: Option<u64>,
    /// The presenter's validated estimate of the display boundary by which
    /// the next field must be submitted, on the clock of `host_ns`. An
    /// estimate, never a measured scanout time: null on the timer and until
    /// the cadence of synchronized presentations is proven.
    #[serde(default)]
    pub vblank_estimate_ns: Option<u64>,
    /// Absent from recordings made before input was traced.
    #[serde(flatten)]
    pub latency: Latency,
}

/// The time of one completed core field up to the start of the next, and the
/// counts at its end. Written for every field, whether or not the shell showed
/// its picture. The parts add up to the interval between the two starts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Field {
    /// When the next field started.
    pub host_ns: u64,
    /// The same counter as [`Sample::field`].
    pub field: u64,
    pub machine_ms: f64,
    pub disc_ms: f64,
    pub rewind_ms: f64,
    pub audio_ms: f64,
    pub other_ms: f64,
    pub wait_ms: f64,
    /// What the field stored in the rewind history, if it was captured.
    pub captured: Option<CaptureKind>,
    pub rewind: RewindActivity,
    pub pictures: PictureActivity,
}

impl Field {
    pub(crate) fn new(
        now: Duration,
        field: u64,
        parts: &FieldParts,
        captured: Option<CaptureKind>,
        status: &Status,
    ) -> Self {
        let ms = |part: Duration| part.as_secs_f64() * 1000.;
        Self {
            host_ns: u64::try_from(now.as_nanos()).unwrap_or(u64::MAX),
            field,
            machine_ms: ms(parts.machine),
            disc_ms: ms(parts.disc),
            rewind_ms: ms(parts.rewind),
            audio_ms: ms(parts.audio),
            other_ms: ms(parts.other),
            wait_ms: ms(parts.wait),
            captured,
            rewind: status.rewind_activity,
            pictures: status.pictures,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sample {
    pub host_ns: u64,
    pub field: u64,
    pub wall_ms: Vec<f64>,
    pub work: Vec<u64>,
    /// Calibrated cost of one clock read, already out of `wall_ms`. Zero in
    /// recordings from before the calibration, whose stages still hold it.
    #[serde(default)]
    pub clock_read_ns: u64,
    /// Estimated clock reads in the field, which belong to no stage.
    #[serde(default)]
    pub unattributed_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Row {
    Header {
        version: u32,
        metadata: serde_json::Value,
    },
    /// Boxed: it is much larger than the other rows.
    Frame(Box<Frame>),
    Sample(Sample),
    Field(Field),
    End {
        dropped_rows: u64,
    },
}

#[derive(Debug)]
struct Shared {
    enabled: AtomicBool,
    dropped: AtomicU64,
    sending: AtomicUsize,
    started: Instant,
    limit: Duration,
}

#[derive(Clone, Debug)]
pub struct Sink {
    tx: mpsc::SyncSender<Row>,
    shared: Arc<Shared>,
}
impl Sink {
    /// A sink that is always on and keeps nothing.
    #[cfg(test)]
    pub(crate) fn discarding() -> Self {
        Self {
            tx: mpsc::sync_channel(1).0,
            shared: Arc::new(Shared {
                enabled: AtomicBool::new(true),
                dropped: AtomicU64::new(0),
                sending: AtomicUsize::new(0),
                started: Instant::now(),
                limit: LIMIT,
            }),
        }
    }

    /// Nonblocking, bounded, and allocation-free for frame rows. Saturation is
    /// explicit in the footer; it never stalls emulation or presentation.
    pub fn push(&self, row: Row) {
        self.shared.sending.fetch_add(1, SeqCst);
        if self.active() && self.tx.try_send(row).is_err() {
            self.shared.dropped.fetch_add(1, Relaxed);
        }
        self.shared.sending.fetch_sub(1, SeqCst);
    }
    /// Advance a native SNES debugger interval and record its host emulation
    /// time. A stopped partial field counts as forward work if its cut advanced.
    ///
    /// # Errors
    /// Forwards the debugger's execution errors.
    pub fn run_snes_debug(
        &self,
        session: &mut top_session::SnesDebugSession,
        target: top_host_api::Time,
    ) -> Result<Option<top_host_api::StopReason>, top_host_api::DebugError> {
        if !self.active() {
            return session.run_until(target);
        }
        let from = session.system().cut();
        let start = Instant::now();
        let stop = session.run_until(target)?;
        if session.system().cut() != from {
            self.push(Row::Frame(Box::new(Frame {
                host_ns: u64::try_from(self.shared.started.elapsed().as_nanos())
                    .unwrap_or(u64::MAX),
                emulation_ms: Some(start.elapsed().as_secs_f64() * 1000.0),
                ..Frame::default()
            })));
        }
        Ok(stop)
    }

    /// Time one bounded native GBA debugger interval using the shared recorder.
    ///
    /// # Errors
    /// Forwards the debugger's execution errors.
    pub fn run_gba_debug(
        &self,
        session: &mut top_session::gba::GbaSession,
    ) -> Result<Option<top_host_api::StopReason>, top_host_api::DebugError> {
        if !self.active() {
            return session.advance_debugger();
        }
        let from = session.cut();
        let start = Instant::now();
        let stop = session.advance_debugger()?;
        if session.cut() != from {
            self.push(Row::Frame(Box::new(Frame {
                host_ns: u64::try_from(self.shared.started.elapsed().as_nanos())
                    .unwrap_or(u64::MAX),
                emulation_ms: Some(start.elapsed().as_secs_f64() * 1000.0),
                ..Frame::default()
            })));
        }
        Ok(stop)
    }

    #[must_use]
    pub fn active(&self) -> bool {
        self.shared.enabled.load(SeqCst) && self.shared.started.elapsed() < self.shared.limit
    }
}

pub struct Recorder {
    pub sink: Sink,
    done: mpsc::Receiver<io::Result<PathBuf>>,
}
impl Recorder {
    /// Folder creation, metadata probing and all writes run on the worker.
    ///
    /// # Errors
    /// Returns errors starting the worker. File errors arrive through `poll`.
    pub fn start(
        path: PathBuf,
        metadata: impl FnOnce() -> serde_json::Value + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(4096);
        let (done, completed) = mpsc::channel();
        let shared = Arc::new(Shared {
            enabled: AtomicBool::new(true),
            dropped: AtomicU64::new(0),
            sending: AtomicUsize::new(0),
            started: Instant::now(),
            limit: LIMIT,
        });
        let state = shared.clone();
        thread::Builder::new()
            .name("performance writer".into())
            .spawn(move || {
                let result = (|| {
                    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
                    let file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)?;
                    let mut out = BufWriter::with_capacity(256 * 1024, file);
                    write_row(
                        &mut out,
                        &Row::Header {
                            version: 1,
                            metadata: metadata(),
                        },
                    )?;
                    loop {
                        match rx.recv_timeout(Duration::from_millis(20)) {
                            Ok(row) => write_row(&mut out, &row)?,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                        if !state.enabled.load(SeqCst) || state.started.elapsed() >= state.limit {
                            state.enabled.store(false, SeqCst);
                            while state.sending.load(SeqCst) != 0 {
                                thread::yield_now();
                            }
                            for row in rx.try_iter() {
                                write_row(&mut out, &row)?;
                            }
                            break;
                        }
                    }
                    write_row(
                        &mut out,
                        &Row::End {
                            dropped_rows: state.dropped.load(Relaxed),
                        },
                    )?;
                    out.flush()?;
                    out.get_ref().sync_all()?;
                    Ok(path)
                })();
                state.enabled.store(false, SeqCst);
                let _ = done.send(result);
            })?;
        Ok(Self {
            sink: Sink { tx, shared },
            done: completed,
        })
    }
    /// Wait only at application shutdown, after stopping the runtime.
    /// # Errors
    /// Returns writer errors or a failure to finish within five seconds.
    pub fn finish(self) -> io::Result<PathBuf> {
        self.stop();
        self.done
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?
    }
    pub fn stop(&self) {
        self.sink.shared.enabled.store(false, SeqCst);
    }
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.sink.shared.started.elapsed().min(LIMIT)
    }
    #[must_use]
    pub fn poll(&self) -> Option<io::Result<PathBuf>> {
        match self.done.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(io::Error::other("performance writer stopped")))
            }
        }
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// # Errors
/// Returns serialization or output errors.
pub fn write_row(out: &mut impl Write, row: &Row) -> io::Result<()> {
    serde_json::to_writer(&mut *out, row)?;
    out.write_all(b"\n")
}

/// Print distributions and the evidence surrounding long frames / underruns.
///
/// # Errors
/// Rejects invalid recordings, unsupported versions, or input/output errors.
pub fn summarize(input: impl io::Read, out: &mut impl Write) -> io::Result<()> {
    let mut frames = Vec::new();
    let mut samples = Vec::new();
    let mut fields = Vec::new();
    let mut ended = false;
    let mut header = false;
    for (line, text) in BufReader::new(input).lines().enumerate() {
        let row: Row = serde_json::from_str(&text?)
            .map_err(|e| io::Error::other(format!("line {}: {e}", line + 1)))?;
        if line == 0 {
            match row {
                Row::Header {
                    version: 1,
                    metadata,
                } => {
                    header = true;
                    writeln!(out, "TopEmu performance v1\n{metadata}")?;
                    continue;
                }
                _ => return Err(io::Error::other("missing or unsupported header")),
            }
        }
        if ended {
            return Err(io::Error::other("row after end"));
        }
        match row {
            Row::Frame(mut frame) => {
                frame.latency = frame
                    .latency
                    .intervals(frame.present_submitted_ns, Some(frame.host_ns));
                frames.push(*frame);
            }
            Row::Sample(sample) => samples.push(sample),
            Row::Field(field) => fields.push(field),
            Row::End { dropped_rows } => {
                ended = true;
                writeln!(out, "Dropped rows: {dropped_rows}")?;
            }
            Row::Header { .. } => return Err(io::Error::other("duplicate header")),
        }
    }
    if !header {
        return Err(io::Error::other("missing header"));
    }
    if !ended {
        writeln!(out, "Incomplete recording: no end row")?;
    }
    writeln!(
        out,
        "{} presented frames, {} sampled fields",
        frames.len(),
        samples.len()
    )?;
    input_latency(&frames, out)?;
    distributions(&frames, &samples, &fields, out)?;
    field_totals(&fields, out)?;
    sample_costs(&samples, out)?;
    incidents(&frames, out)
}

/// How many samples stand behind the latency distributions. Every column
/// they count is printed with the others below.
fn input_latency(frames: &[Frame], out: &mut impl Write) -> io::Result<()> {
    let rows = || frames.iter().map(|frame| &frame.latency);
    let fields = rows().filter(|row| row.input_publication.is_some()).count();
    if fields == 0 {
        return writeln!(out, "Input latency: not recorded");
    }
    let changes = rows().filter(|row| row.input_change.is_some()).count();
    let submitted = rows()
        .filter(|row| row.latch_to_submit_ms.is_some())
        .count();
    let missed = rows().filter(|row| row.missed_latch == Some(true)).count();
    writeln!(
        out,
        "Input latency: {changes} control changes shown, {missed} read before a latch that missed them; \
         {fields} pictures of a new field, {submitted} with a submit time"
    )?;
    let counts = rows().filter_map(|row| row.missed_latches);
    let known = counts.clone().count();
    if known > 0 {
        writeln!(
            out,
            "Missed eligible latches: {} across {known} changes ({} unavailable)",
            counts.sum::<usize>(),
            changes.saturating_sub(known)
        )?;
    } else {
        writeln!(out, "Missed eligible latches: unavailable")?;
    }
    writeln!(out, "Events pending during swap: unavailable")
}

fn distributions(
    frames: &[Frame],
    samples: &[Sample],
    fields: &[Field],
    out: &mut impl Write,
) -> io::Result<()> {
    let mut columns = std::collections::BTreeMap::<String, Vec<f64>>::new();
    for frame in frames {
        if let serde_json::Value::Object(fields) = serde_json::to_value(frame)? {
            for (name, value) in fields {
                // Sequence numbers and absolute clock readings have no
                // distribution. Misses are summed across shown changes.
                if name.ends_with("_ns")
                    || matches!(
                        name.as_str(),
                        "input_publication" | "input_change" | "missed_latches"
                    )
                {
                    continue;
                }
                if let Some(value) = value.as_f64() {
                    columns.entry(name).or_default().push(value);
                }
            }
        }
    }
    // Each estimate against the presentation it was made for, the next one:
    // how long before the estimated boundary that picture was submitted
    // (negative: after it), and how long after the boundary its present
    // call came back. On a display the estimate is valid for, the second
    // stays within an eighth of a refresh period while the first is
    // positive (the header of `top_gfx::refresh` has the procedure).
    for pair in frames.windows(2) {
        let (Some(estimate), Some(submitted)) =
            (pair[0].vblank_estimate_ns, pair[1].present_submitted_ns)
        else {
            continue;
        };
        columns
            .entry("vblank_estimate.submit_margin_ms".into())
            .or_default()
            .push(signed_ms(estimate, submitted));
        columns
            .entry("vblank_estimate.return_after_ms".into())
            .or_default()
            .push(signed_ms(pair[1].host_ns, estimate));
    }
    for sample in samples {
        for (i, value) in sample.wall_ms.iter().copied().enumerate() {
            columns
                .entry(format!("sample.stage[{i}].ms"))
                .or_default()
                .push(value);
        }
        for (i, value) in sample.work.iter().copied().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            columns
                .entry(format!("sample.stage[{i}].work"))
                .or_default()
                .push(value as f64);
        }
    }
    for field in fields {
        for (name, value) in [
            ("machine", field.machine_ms),
            ("disc", field.disc_ms),
            ("rewind", field.rewind_ms),
            ("audio", field.audio_ms),
            ("other", field.other_ms),
            ("wait", field.wait_ms),
        ] {
            columns
                .entry(format!("field.{name}.ms"))
                .or_default()
                .push(value);
        }
        if let Some(captured) = field.captured {
            let name = match captured {
                CaptureKind::Full => "field.rewind.full.ms",
                CaptureKind::Delta => "field.rewind.delta.ms",
            };
            columns
                .entry(name.into())
                .or_default()
                .push(field.rewind_ms);
        }
    }
    let traced = frames
        .iter()
        .any(|frame| frame.latency.input_publication.is_some());
    print_distributions(columns, traced, out)
}

fn print_distributions(
    columns: std::collections::BTreeMap<String, Vec<f64>>,
    traced: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    if traced {
        for name in [
            "dequeue_to_latch_ms",
            "latch_to_submit_ms",
            "dequeue_to_return_ms",
            "publish_to_return_ms",
        ] {
            if !columns.contains_key(name) {
                writeln!(out, "{name}: unavailable (n=0)")?;
            }
        }
    }
    for (name, mut values) in columns {
        values.retain(|v| v.is_finite());
        values.sort_by(f64::total_cmp);
        if values.is_empty() {
            continue;
        }
        let quantile =
            |percent: usize| values[(values.len() * percent).div_ceil(100).saturating_sub(1)];
        writeln!(
            out,
            "{name}: p50={:.3} p95={:.3} p99={:.3} max={:.3} (n={})",
            quantile(50),
            quantile(95),
            quantile(99),
            values[values.len() - 1],
            values.len()
        )?;
    }
    Ok(())
}

/// `later - earlier` in milliseconds, for two points on the host clock.
#[allow(clippy::cast_precision_loss)] // A difference of nearby clock readings.
fn signed_ms(later: u64, earlier: u64) -> f64 {
    (i128::from(later) - i128::from(earlier)) as f64 / 1_000_000.
}

/// The counts at the last recorded field.
fn field_totals(fields: &[Field], out: &mut impl Write) -> io::Result<()> {
    let Some(Field {
        rewind, pictures, ..
    }) = fields.last()
    else {
        return Ok(());
    };
    writeln!(out, "{} core fields\n{rewind}\n{pictures}", fields.len())
}

/// Compare each stage with its own median cost per deterministic work unit.
/// Summing work * median stage cost avoids adding unlike work units together.
#[allow(clippy::cast_precision_loss)]
fn sample_costs(samples: &[Sample], out: &mut impl Write) -> io::Result<()> {
    let stages = samples.iter().map(|s| s.work.len()).max().unwrap_or(0);
    let medians: Vec<_> = (0..stages)
        .map(|i| {
            let mut costs: Vec<_> = samples
                .iter()
                .filter_map(|s| {
                    let wall = *s.wall_ms.get(i)?;
                    let work = *s.work.get(i)?;
                    (work > 0 && wall.is_finite() && wall > 0.).then_some(wall / work as f64)
                })
                .collect();
            costs.sort_by(f64::total_cmp);
            costs.get(costs.len().saturating_sub(1) / 2).copied()
        })
        .collect();
    writeln!(
        out,
        "Sample costs (wall / expected wall at median stage cost per work unit):"
    )?;
    writeln!(out, "field host_ns wall_ms work_normalized_slowdown")?;
    for sample in samples {
        let mut wall = 0.;
        let mut expected = 0.;
        for (i, median) in medians.iter().enumerate() {
            if let (Some(median), Some(&work), Some(&ms)) =
                (median, sample.work.get(i), sample.wall_ms.get(i))
                && work > 0
                && ms.is_finite()
                && ms >= 0.
            {
                wall += ms;
                expected += work as f64 * median;
            }
        }
        let ratio = if expected > 0. {
            format!("{:.3}x", wall / expected)
        } else {
            "n/a".into()
        };
        writeln!(out, "{} {} {wall:.3} {ratio}", sample.field, sample.host_ns)?;
    }
    Ok(())
}

fn incidents(frames: &[Frame], out: &mut impl Write) -> io::Result<()> {
    let mut worst: Vec<_> = frames.iter().enumerate().collect();
    worst.sort_by(|(_, a), (_, b)| {
        b.interval_ms
            .unwrap_or(0.)
            .total_cmp(&a.interval_ms.unwrap_or(0.))
    });
    writeln!(out, "10 worst frames (by presentation interval):")?;
    for (i, frame) in worst.into_iter().take(10) {
        writeln!(out, "frame {i}: {}", serde_json::to_string(frame)?)?;
    }
    let events: Vec<_> = frames
        .iter()
        .enumerate()
        .filter(|(_, f)| f.underrun_events > 0)
        .map(|(i, _)| i)
        .collect();
    let mut at = 0;
    while at < events.len() {
        let start = events[at];
        let mut end = start;
        at += 1;
        while at < events.len()
            && frames[events[at]]
                .host_ns
                .saturating_sub(frames[end].host_ns)
                <= 250_000_000
        {
            end = events[at];
            at += 1;
        }
        writeln!(out, "Underrun cluster frames {start}..{end} (250 ms gap):")?;
        for (i, frame) in frames
            .iter()
            .enumerate()
            .take(end + 1)
            .skip(start.saturating_sub(3))
        {
            writeln!(out, "frame {i}: {}", serde_json::to_string(frame)?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each vblank estimate is set against the next presentation: the
    /// submit margin before it and the return after it. The points on the
    /// host clock themselves get no distribution.
    #[test]
    fn the_summary_sets_a_vblank_estimate_against_the_next_presentation() {
        const PERIOD: u64 = 16_666_666;
        let mut recording = Vec::new();
        let mut write = |row| write_row(&mut recording, &row).unwrap();
        write(Row::Header {
            version: 1,
            metadata: serde_json::json!({}),
        });
        for index in 0..4_u64 {
            // Returned half a millisecond after the grid; submitted four
            // milliseconds before it. The first has no estimate yet.
            let grid = 100_000_000 + index * PERIOD;
            write(Row::Frame(Box::new(Frame {
                host_ns: grid + 500_000,
                present_submitted_ns: Some(grid - 4_000_000),
                vblank_estimate_ns: (index > 0).then_some(grid + PERIOD),
                ..Frame::default()
            })));
        }
        write(Row::End { dropped_rows: 0 });
        let mut out = Vec::new();
        summarize(recording.as_slice(), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains(
                "vblank_estimate.submit_margin_ms: p50=4.000 p95=4.000 p99=4.000 max=4.000"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "vblank_estimate.return_after_ms: p50=0.500 p95=0.500 p99=0.500 max=0.500"
            ),
            "{text}"
        );
        assert!(!text.contains("vblank_estimate_ns:"), "{text}");
        assert!(!text.contains("present_submitted_ns:"), "{text}");
    }

    #[test]
    fn full_channel_never_blocks_and_counts_loss() {
        let (tx, rx) = mpsc::sync_channel(1);
        let sink = Sink {
            tx,
            shared: Arc::new(Shared {
                enabled: AtomicBool::new(true),
                dropped: AtomicU64::new(0),
                sending: AtomicUsize::new(0),
                started: Instant::now(),
                limit: LIMIT,
            }),
        };
        sink.push(Row::Frame(Box::default()));
        sink.push(Row::Frame(Box::default()));
        assert_eq!(sink.shared.dropped.load(Relaxed), 1);
        assert!(matches!(rx.try_recv().unwrap(), Row::Frame(_)));
        sink.shared.enabled.store(false, SeqCst);
        sink.push(Row::Frame(Box::default()));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn limit_disables_producer_without_gui_polling() {
        let (tx, rx) = mpsc::sync_channel(1);
        let sink = Sink {
            tx,
            shared: Arc::new(Shared {
                enabled: AtomicBool::new(true),
                dropped: AtomicU64::new(0),
                sending: AtomicUsize::new(0),
                started: Instant::now(),
                limit: Duration::ZERO,
            }),
        };
        assert!(!sink.active());
        sink.push(Row::Frame(Box::default()));
        assert!(rx.try_recv().is_err());
    }
}

#[cfg(test)]
mod snes_tests {
    use super::{Recorder, Row};
    use core::num::NonZeroU64;
    use top_core::{
        System, Time,
        snes::{Board, Snes, SnesExt, board::PowerOnPolicy, cart::Mapper},
    };

    #[test]
    fn native_debug_execution_produces_a_standard_recording_frame() {
        let folder = tempfile::tempdir().unwrap();
        let recording = Recorder::start(
            folder.path().join("snes.jsonl"),
            || serde_json::json!({"system": "SNES"}),
        )
        .unwrap();
        let mut image = vec![0xdb; 0x8000];
        image[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        let system = System::<Snes>::snes_boot(
            Board::default(),
            Mapper::LoRom {
                lower_rom: false,
                full_sram: false,
            },
            image.into_boxed_slice(),
            0,
            PowerOnPolicy::Zeroed,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut session = top_session::SnesDebugSession::new(system);
        let target = Time::snes_master(2_000);
        assert!(
            recording
                .sink
                .run_snes_debug(&mut session, target)
                .unwrap()
                .is_none()
        );
        assert!(
            recording
                .sink
                .run_snes_debug(&mut session, target)
                .unwrap()
                .is_none()
        );
        assert!(!session.is_observing());

        let path = recording.finish().unwrap();
        let contents = std::fs::read_to_string(path).unwrap();
        let rows: Vec<Row> = contents
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(
            matches!(rows.as_slice(), [Row::Header { .. }, Row::Frame(frame), Row::End { .. }]
            if frame.emulation_ms.is_some())
        );
    }
}
