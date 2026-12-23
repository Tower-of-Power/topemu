// SPDX-License-Identifier: MPL-2.0
//! The save file of the Mobile Adapter GB that a Game Boy pair carries.

use std::{
    io,
    path::PathBuf,
    sync::mpsc::{Sender, TryRecvError},
};

use top_session::{WriteAck, gb_pair::GbPairSession};

use crate::io_worker::SaveWorker;

/// Writes each confirmed image of the adapter's memory on a worker thread.
pub(crate) struct MemoryFile {
    worker: SaveWorker,
    pending: Option<u64>,
    failures: Sender<io::Error>,
    reported: bool,
}

impl MemoryFile {
    pub(crate) fn open(path: PathBuf, failures: Sender<io::Error>) -> io::Result<Self> {
        Ok(Self {
            worker: SaveWorker::start_writing(path)?,
            pending: None,
            failures,
            reported: false,
        })
    }

    /// Take a finished write and offer the next one, without waiting. A
    /// failure is reported once, until a write succeeds again.
    pub(crate) fn poll(&mut self, pair: &mut GbPairSession) {
        match self
            .receive(pair, false)
            .and_then(|done| self.offer(pair).map(|()| done))
        {
            Ok(true) => self.reported = false,
            Ok(false) => {}
            Err(error) => {
                if !self.reported {
                    self.reported = true;
                    let _ = self.failures.send(error);
                }
            }
        }
    }

    /// Wait until the newest confirmed image is on disk.
    pub(crate) fn flush(&mut self, pair: &mut GbPairSession) -> io::Result<()> {
        // A failed earlier write is queued again and gets this one more try.
        let _ = self.receive(pair, true);
        self.offer(pair)?;
        self.receive(pair, true).map(|_| ())
    }

    pub(crate) fn close(self) -> io::Result<()> {
        self.worker.close()
    }

    fn offer(&mut self, pair: &mut GbPairSession) -> io::Result<()> {
        if self.pending.is_some() {
            return Ok(());
        }
        let Some(write) = pair.take_mobile_write() else {
            return Ok(());
        };
        if let Err(error) = self.worker.write((write.id, write.bytes)) {
            pair.acknowledge_mobile_write(write.id, WriteAck::Incomplete);
            return Err(error);
        }
        self.pending = Some(write.id);
        Ok(())
    }

    /// Returns true when a write finished.
    fn receive(&mut self, pair: &mut GbPairSession, wait: bool) -> io::Result<bool> {
        let Some(expected) = self.pending else {
            return Ok(false);
        };
        let replies = &self.worker.replies;
        let reply = if wait {
            replies.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            replies.try_recv()
        };
        let result = match reply {
            Ok((id, result)) if id == expected => result,
            Ok(_) => Err(io::Error::other("unexpected write acknowledgment")),
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => Err(io::Error::other("the save writer stopped")),
        };
        self.pending = None;
        let ack = if result.is_ok() {
            WriteAck::Complete
        } else {
            WriteAck::Incomplete
        };
        pair.acknowledge_mobile_write(expected, ack);
        result.map(|()| true)
    }
}
