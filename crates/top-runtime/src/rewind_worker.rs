// SPDX-License-Identifier: MPL-2.0
use std::{
    fmt, io,
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
};

use serde::{Deserialize, Serialize};
use top_session::{RewindCapture, RewindResult};

use crate::session::RuntimeRewind;

/// Work and storage of the rewind history, for the log, the recorder and
/// benchmarks. The counts only grow while the same history is in use.
///
/// The history's own counts are those of the newest capture. A session that
/// keeps plain snapshots instead of a compressed history (Atari 5200 and XEGS)
/// reports `cuts` and `bytes` alone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RewindActivity {
    /// Retained cuts, and their bytes including pictures.
    pub cuts: usize,
    pub bytes: usize,
    /// The part of the retained bytes that is pictures, as of the newest
    /// capture. After going back it is too high until a field is captured.
    pub picture_bytes: usize,
    /// Cuts stored as a full image, and those bytes before compression.
    pub full: u64,
    pub full_bytes: u64,
    /// Cuts stored as the difference from the cut before, likewise.
    pub deltas: u64,
    pub delta_bytes: u64,
    /// Oldest cuts dropped for age or space, and the bytes that freed.
    pub evicted: u64,
    pub evicted_bytes: u64,
    /// Captures handed to the compression worker.
    pub jobs: u64,
    /// Captures that stay uncompressed because the worker was busy.
    pub skipped: u64,
    /// Compressed captures that replaced their raw copy.
    pub stored: u64,
    /// Captures that compression did not make smaller.
    pub unshrunk: u64,
    /// Compressed captures whose cut was gone by the time they were ready.
    pub stale: u64,
}

/// What a capture stored in the history.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureKind {
    Full,
    Delta,
}

impl RewindActivity {
    /// What the one capture since `before` stored, if there was one.
    pub(crate) const fn captured_since(&self, before: &Self) -> Option<CaptureKind> {
        if self.full > before.full {
            Some(CaptureKind::Full)
        } else if self.deltas > before.deltas {
            Some(CaptureKind::Delta)
        } else {
            None
        }
    }
}

/// `Rewind: 601 cuts, 48.2 MiB (pictures 31.0) | full 14, 1.6 MiB | …`
impl fmt::Display for RewindActivity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Rewind: {} cuts, {} MiB (pictures {}) | full {}, {} MiB | deltas {}, {} MiB | evicted {}, {} MiB | worker: jobs {}, busy {}, stored {}, unshrunk {}, stale {}",
            self.cuts,
            Mib(self.bytes as u64),
            Mib(self.picture_bytes as u64),
            self.full,
            Mib(self.full_bytes),
            self.deltas,
            Mib(self.delta_bytes),
            self.evicted,
            Mib(self.evicted_bytes),
            self.jobs,
            self.skipped,
            self.stored,
            self.unshrunk,
            self.stale,
        )
    }
}

/// A byte count in MiB with one decimal, rounded down.
pub(crate) struct Mib(pub(crate) u64);

impl fmt::Display for Mib {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MIB: u64 = 1024 * 1024;
        write!(f, "{}.{}", self.0 / MIB, self.0 % MIB * 10 / MIB)
    }
}

/// One outstanding job, including an unread reply. A slow worker can only
/// reduce compression coverage. Raw captures remain available in the ring.
pub(crate) struct RewindWorker {
    jobs: Option<SyncSender<RewindCapture>>,
    results: Receiver<Option<RewindResult>>,
    thread: Option<JoinHandle<()>>,
    busy: bool,
    activity: RewindActivity,
}

impl RewindWorker {
    pub(crate) fn start() -> io::Result<Self> {
        Self::start_with(RewindCapture::compress)
    }

    pub(crate) fn start_with(
        compress: impl Fn(RewindCapture) -> Option<RewindResult> + Send + 'static,
    ) -> io::Result<Self> {
        let (jobs, work) = mpsc::sync_channel::<RewindCapture>(1);
        let (reply, results) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("top-rewind".into())
            .spawn(move || {
                for capture in work {
                    if reply.send(compress(capture)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            results,
            thread: Some(thread),
            busy: false,
            activity: RewindActivity::default(),
        })
    }

    /// Put a finished job's result into the history it came from.
    pub(crate) fn store(&mut self, history: &mut dyn RuntimeRewind) {
        let Ok(result) = self.results.try_recv() else {
            return;
        };
        self.busy = false;
        let count = match result.map(|result| history.accept_rewind(result)) {
            Some(true) => &mut self.activity.stored,
            Some(false) => &mut self.activity.stale,
            None => &mut self.activity.unshrunk,
        };
        *count += 1;
    }

    pub(crate) fn offer(&mut self, capture: RewindCapture) {
        let history = capture.counters();
        self.activity = RewindActivity {
            picture_bytes: history.picture_bytes,
            full: history.full,
            full_bytes: history.full_bytes,
            deltas: history.deltas,
            delta_bytes: history.delta_bytes,
            evicted: history.evicted,
            evicted_bytes: history.evicted_bytes,
            ..self.activity
        };
        let sent = !self.busy
            && self
                .jobs
                .as_ref()
                .is_some_and(|jobs| jobs.try_send(capture).is_ok());
        self.busy |= sent;
        if sent {
            self.activity.jobs += 1;
        } else {
            self.activity.skipped += 1;
        }
    }

    /// The counts so far, without the history's present size.
    pub(crate) const fn activity(&self) -> RewindActivity {
        self.activity
    }

    /// Count from zero again. A running job still reports its result.
    pub(crate) fn reset_activity(&mut self) {
        self.activity = RewindActivity::default();
    }
}

impl Drop for RewindWorker {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
