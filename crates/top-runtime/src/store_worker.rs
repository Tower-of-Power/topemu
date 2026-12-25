// SPDX-License-Identifier: MPL-2.0
//! The thread behind a save store that keeps several files consistent (Neo Geo
//! and Neo Geo Pocket), so the core thread never waits on a disk.
//!
//! The writer of the session stays on the core thread. It queues its jobs here
//! and applies each answer. The store itself lives on this thread.

use std::{
    io,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

/// A job goes in, and its id comes back with what happened to it.
pub struct StoreWorker<J, O> {
    requests: Sender<J>,
    pub replies: Receiver<(u64, O)>,
    join: thread::JoinHandle<()>,
}

impl<J: Send + 'static, O: Send + 'static> StoreWorker<J, O> {
    /// Runs `publish` for each job. The calling thread is unparked after every
    /// answer, like with the other save workers.
    ///
    /// # Errors
    /// The thread could not be started.
    pub(crate) fn spawn(
        name: &str,
        mut publish: impl FnMut(&J) -> (u64, O) + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, jobs) = mpsc::channel::<J>();
        let (results, replies) = mpsc::channel();
        let core = thread::current();
        let join = thread::Builder::new().name(name.into()).spawn(move || {
            for job in jobs {
                if results.send(publish(&job)).is_err() {
                    break;
                }
                core.unpark();
            }
        })?;
        Ok(Self {
            requests,
            replies,
            join,
        })
    }

    /// Queue a job. Offer the same job again after a transient failure.
    ///
    /// # Errors
    /// The worker is gone.
    pub fn submit(&self, job: J) -> io::Result<()> {
        self.requests
            .send(job)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "save worker disconnected"))
    }

    /// Finish the queued jobs and stop the thread.
    ///
    /// # Errors
    /// The thread panicked.
    pub fn close(self) -> io::Result<()> {
        drop(self.requests);
        self.join
            .join()
            .map_err(|_| io::Error::other("save worker panicked"))
    }
}
