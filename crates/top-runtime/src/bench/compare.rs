// SPDX-License-Identifier: MPL-2.0
//! A native session and a trusted libretro core on one headless bench.
//!
//! Each call to [`LibretroBench::step`] runs field N of both machines from
//! the same pad sample. The seats keep their own clocks. If one would lap
//! the other, it waits under ADR-0040 H1–H4. We never discard a field or
//! search for a visually similar one. Field zero is the first after power-on.
//!
//! [`LibretroBench::replay`] takes the pad log of a single native movie
//! (ADR-0042). Only the native machine is bound by its manifest. The hosted
//! core is a black box, with no claim about state hashes or reproducibility.

mod output;

use std::{
    fs::File,
    io::{self, Read},
    num::NonZeroUsize,
    sync::Arc,
    time::Duration,
};

use sha2::{Digest, Sha256};
use top_host_api::{HostEvent, HostEventKind};
use top_session::SealedFieldResolver;
use top_workbench::{
    Bench, BenchError, BenchEvent, BenchMovie, InputRouter, Instant, Manifest, MovieStart, Record,
    Refusal, Route, Seat, SeatIndex, StepError, TurnEnd,
};

use super::FieldSeat;
use crate::{
    RuntimeSession,
    driver::Opened,
    libretro::{HostedContent, HostedLaunch, HostedRuntimeSession},
    movie,
    video::Picture as Delivery,
};
use output::Capture;
pub use output::{Envelope, Output, Picture};

const NATIVE: SeatIndex = SeatIndex(0);
const HOSTED: SeatIndex = SeatIndex(1);

/// One corresponding span of the two cores' published memory maps.
/// Each tuple is (descriptor index, byte offset within that descriptor).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RamRange {
    pub native: (usize, usize),
    pub hosted: (usize, usize),
    pub length: NonZeroUsize,
}

/// Inclusive limits. The defaults require exact visible RGB, stereo levels
/// and sound duration per field. RAM is opt-in and always compared exactly.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub pixel_tolerance: u8,
    pub level_tolerance: u16,
    pub time_tolerance: Duration,
    pub ram: Vec<RamRange>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Difference {
    Video,
    Audio,
    /// Index in [`Comparison::ram`] and first differing byte within the range.
    Ram {
        range: usize,
        byte: usize,
    },
}

#[derive(Debug)]
pub struct FieldPair {
    /// Zero-based field on each machine.
    pub field: u64,
    /// Zero-based bench turn that completed the pair.
    pub turn: u64,
    pub native: Output,
    pub hosted: Output,
    /// First difference, checking picture, sound, then the requested ranges.
    pub difference: Option<Difference>,
}

/// A comparison that cannot be made is never a match.
#[derive(Debug, Eq, PartialEq)]
pub enum CompareError {
    InvalidMovie,
    UnsupportedRecord(u64),
    TooManyPads,
    Refused(Refusal),
    Bench(BenchError),
    Step(StepError),
    Turn(SeatIndex, Box<TurnEnd>),
    Shutdown(SeatIndex),
    RateChanged(SeatIndex),
    NoPicture(SeatIndex),
    InvalidAudio(SeatIndex),
    UnavailableRam {
        seat: SeatIndex,
        range: usize,
    },
    /// A previous error may have left the two seats at different fields.
    Interrupted,
}

pub struct LibretroBench {
    bench: Bench<FieldSeat>,
    previous: [Option<Arc<Picture>>; 2],
    resolver: SealedFieldResolver,
    interrupted: bool,
}

impl LibretroBench {
    /// Open both cores on the calling thread. Supply a trusted software core
    /// and build the native session from the same content, with pristine saves.
    /// The caller selects the system and any firmware for the native machine.
    /// Keep path-backed media stable through both loads. The bench ignores
    /// [`HostedLaunch::save_dir`] and attaches no save files or playback
    /// devices. The trusted core still runs with the caller's permissions.
    ///
    /// # Errors
    /// Reports content, core launch and bench power-on failures.
    pub fn open(
        system: &str,
        launch: &HostedLaunch,
        native: impl FnOnce(&HostedContent) -> io::Result<Box<dyn RuntimeSession>>,
    ) -> io::Result<Self> {
        let media = match &launch.content {
            HostedContent::Data { bytes, .. } => Sha256::digest(bytes).into(),
            HostedContent::Path(path) => {
                let mut digest = Sha256::new();
                let mut file = File::open(path)?;
                let mut buffer = [0; 8192];
                loop {
                    let len = file.read(&mut buffer)?;
                    if len == 0 {
                        break;
                    }
                    digest.update(&buffer[..len]);
                }
                digest.finalize().into()
            }
            HostedContent::NoGame => [0; 32],
        };
        let left = seat(native(&launch.content)?, system, media, [0; 32])?;
        let mut hosted = HostedRuntimeSession::for_comparison(launch)?;
        let mut options = Sha256::new();
        for (key, value) in hosted.snapshot().values {
            options.update(key);
            options.update([0]);
            options.update(value);
            options.update([0]);
        }
        let right = seat(
            Box::new(hosted),
            "libretro",
            media,
            options.finalize().into(),
        )?;
        let routes = (0..2)
            .map(|port| Route::Mirror {
                seats: vec![(NATIVE, port), (HOSTED, port)],
            })
            .collect();
        let bench = Bench::power_on(vec![(left, 0), (right, 0)], InputRouter::new(routes))
            .map_err(|error| io::Error::other(format!("bench power-on: {error:?}")))?;
        Ok(Self {
            bench,
            previous: [None, None],
            resolver: SealedFieldResolver::default(),
            interrupted: false,
        })
    }

    /// Mirror up to two pads, in port order, using [`HostEventKind::Pad`] bits.
    /// A port omitted from the sample keeps its previous level.
    ///
    /// # Errors
    /// Reports refused inputs, a stopped machine or missing evidence. After a
    /// partially executed pair the caller must start a fresh bench.
    pub fn step(&mut self, pads: &[u16], rules: &Comparison) -> Result<FieldPair, CompareError> {
        if self.interrupted {
            return Err(CompareError::Interrupted);
        }
        if pads.len() > self.bench.router().routes().len() {
            return Err(CompareError::TooManyPads);
        }
        self.interrupted = true;
        let field = self.bench.turns() / 2;
        let (first, a) = self.turn(pads)?;
        let other = if first == NATIVE { HOSTED } else { NATIVE };
        // Hold on a tie too. Even if the other seat wins the tie by index,
        // S3 would reuse its pad sample for the first seat's next field.
        let wait = self.instant(first)? <= self.instant(other)?;
        if wait {
            self.bench
                .apply(BenchEvent::Hold { seats: vec![first] })
                .map_err(CompareError::Bench)?;
        }
        let turn = self.bench.turns();
        let (_, b) = self.turn(pads)?;
        if wait {
            self.bench
                .apply(BenchEvent::Release { seats: vec![first] })
                .map_err(CompareError::Bench)?;
        }
        // The input source owns the recording. Keep only the current pair.
        self.bench.take_log();
        let (native, hosted) = if first == NATIVE { (a, b) } else { (b, a) };
        let difference = match native.compare(&hosted, rules) {
            None => self.compare_ram(&rules.ram)?,
            found => found,
        };
        self.interrupted = false;
        Ok(FieldPair {
            field,
            turn,
            native,
            hosted,
            difference,
        })
    }

    fn instant(&self, index: SeatIndex) -> Result<Instant, CompareError> {
        let seat = self.bench.seat(index).ok_or(CompareError::Interrupted)?;
        let clock = self.bench.clock(index).ok_or(CompareError::Interrupted)?;
        clock
            .instant(seat.cut())
            .map_err(|_| CompareError::Interrupted)
    }

    fn turn(&mut self, pads: &[u16]) -> Result<(SeatIndex, Output), CompareError> {
        let (index, _) = self.bench.next_turn().ok_or(CompareError::Interrupted)?;
        let previous = &mut self.previous[usize::from(index.0)];
        let mut capture = Capture {
            pads,
            previous: previous.take(),
            ..Capture::default()
        };
        let report = self.bench.step(&mut capture).map_err(CompareError::Step)?;
        if let Some(refusal) = report.refused.first() {
            return Err(CompareError::Refused(*refusal));
        }
        if report.end != TurnEnd::Complete {
            return Err(CompareError::Turn(index, Box::new(report.end)));
        }
        let rate = self.bench.identity().seats[usize::from(index.0)].rate;
        let seat = self
            .bench
            .seat_mut(index)
            .ok_or(CompareError::Interrupted)?;
        if index == HOSTED && seat.rate() != rate {
            return Err(CompareError::RateChanged(index));
        }
        if let Some(reason) = seat.stop.take() {
            return Err(CompareError::Turn(
                index,
                Box::new(TurnEnd::Stopped(reason)),
            ));
        }
        if seat.switched_off() {
            return Err(CompareError::Shutdown(index));
        }
        // Mega Drive hands the presenter sealed colour codes, outside the
        // ordinary software frame callback. Resolve the same pitched view.
        if let Some(Delivery::Native(codes, _)) = seat.native.take() {
            let (storage, view, layout) = self.resolver.resolve(&codes);
            capture.picture = Picture::read(layout.view(&storage[view]));
            self.resolver.recycle(storage);
            seat.codes = Some(codes);
        }
        let output = capture.finish(index)?;
        *previous = Some(Arc::clone(&output.picture));
        Ok((index, output))
    }

    fn compare_ram(&mut self, ranges: &[RamRange]) -> Result<Option<Difference>, CompareError> {
        for (range, selection) in ranges.iter().enumerate() {
            let mut read = |seat, (region, offset): (usize, usize)| {
                let memory = self.bench.seat_mut(seat)?.session.core().memory();
                let bytes = memory.view(region)?.get(offset..)?;
                Some(bytes.get(..selection.length.get())?.to_vec())
            };
            let native = read(NATIVE, selection.native).ok_or(CompareError::UnavailableRam {
                seat: NATIVE,
                range,
            })?;
            let hosted = read(HOSTED, selection.hosted).ok_or(CompareError::UnavailableRam {
                seat: HOSTED,
                range,
            })?;
            if let Some(byte) = native.iter().zip(hosted).position(|(&a, b)| a != b) {
                return Ok(Some(Difference::Ram { range, byte }));
            }
        }
        Ok(None)
    }

    /// Replay one native power-on movie, stopping at the first differing
    /// field. Check the entire log before feeding either seat. Both machines
    /// receive each pad change in log order, including changes at the final
    /// cut, which has no following field. No live controls are polled.
    ///
    /// # Errors
    /// Refuses another machine's recording, unsupported events, taints, and
    /// anything that would interrupt [`Self::step`].
    pub fn replay(
        mut self,
        movie: &BenchMovie,
        rules: &Comparison,
    ) -> Result<Option<FieldPair>, CompareError> {
        let Manifest::Bound { identity, .. } = &movie.manifest else {
            return Err(CompareError::InvalidMovie);
        };
        let live = self.bench.identity();
        if self.bench.turns() != 0
            || !matches!(movie.start, MovieStart::PowerOn { .. })
            || movie.check().is_err()
            || movie::check_digests(&movie.manifest).is_err()
            || identity.law != live.law
            || !identity.cables.is_empty()
            || identity.seats != live.seats[..1]
        {
            return Err(CompareError::InvalidMovie);
        }
        // A difference in an early field must not mask a later taint.
        for record in movie.log.records() {
            let Record::Input {
                seat: NATIVE,
                event:
                    HostEvent {
                        at: None,
                        kind: HostEventKind::Pad { port: 0..=1, .. },
                    },
                ..
            } = record
            else {
                return Err(CompareError::UnsupportedRecord(record.turn()));
            };
        }
        let mut records = movie.log.records().iter().peekable();
        for field in 0..=movie.end {
            while let Some(Record::Input { event, .. }) = records.next_if(|r| r.turn() == field) {
                for seat in [NATIVE, HOSTED] {
                    self.bench
                        .admit(seat, event.clone())
                        .map_err(CompareError::Bench)?
                        .map_err(CompareError::Refused)?;
                }
            }
            if field == movie.end {
                break;
            }
            let pair = self.step(&[], rules)?;
            if pair.difference.is_some() {
                return Ok(Some(pair));
            }
        }
        Ok(None)
    }
}

fn seat(
    session: Box<dyn RuntimeSession>,
    system: &str,
    media: [u8; 32],
    options: [u8; 32],
) -> io::Result<FieldSeat> {
    let opened = Opened {
        session,
        saves: Vec::new(),
        pce_save_dir: None,
        refused: Vec::new(),
        content: Vec::new(),
    };
    FieldSeat::open(opened, system.into(), media, options).map(|(seat, _)| seat)
}

#[cfg(all(test, unix))]
mod tests;
