// SPDX-License-Identifier: MPL-2.0
use std::{
    io,
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
};

use top_session::{RewindCapture, RewindResult};

/// One outstanding job, including an unread reply. A slow worker can only
/// reduce compression coverage. Raw captures remain available in the ring.
pub(crate) struct RewindWorker {
    jobs: Option<SyncSender<RewindCapture>>,
    results: Receiver<Option<RewindResult>>,
    thread: Option<JoinHandle<()>>,
    busy: bool,
}

impl RewindWorker {
    pub(crate) fn start() -> io::Result<Self> {
        let (jobs, work) = mpsc::sync_channel::<RewindCapture>(1);
        let (reply, results) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("top-rewind".into())
            .spawn(move || {
                for capture in work {
                    if reply.send(capture.compress()).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            results,
            thread: Some(thread),
            busy: false,
        })
    }

    pub(crate) fn poll(&mut self) -> Option<RewindResult> {
        let result = self.results.try_recv().ok()?;
        self.busy = false;
        result
    }

    pub(crate) fn offer(&mut self, capture: RewindCapture) {
        if !self.busy
            && let Some(jobs) = &self.jobs
        {
            self.busy = jobs.try_send(capture).is_ok();
        }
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
