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
        let result = self.receive(pair, false).and_then(|()| self.offer(pair));
        if let Err(error) = result
            && !self.reported
        {
            self.reported = true;
            let text = format!("The Mobile Adapter GB memory could not be saved: {error}");
            let _ = self.failures.send(io::Error::new(error.kind(), text));
        }
    }

    /// Wait until the newest confirmed image is on disk.
    pub(crate) fn flush(&mut self, pair: &mut GbPairSession) -> io::Result<()> {
        // A failed earlier write is queued again and gets this one more try.
        let _ = self.receive(pair, true);
        self.offer(pair)?;
        self.receive(pair, true)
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

    fn receive(&mut self, pair: &mut GbPairSession, wait: bool) -> io::Result<()> {
        let Some(expected) = self.pending else {
            return Ok(());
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
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err(io::Error::other("the save writer stopped")),
        };
        self.pending = None;
        let ack = if result.is_ok() {
            self.reported = false;
            WriteAck::Complete
        } else {
            WriteAck::Incomplete
        };
        pair.acknowledge_mobile_write(expected, ack);
        result
    }
}

#[cfg(test)]
mod tests {
    use std::{num::NonZeroU64, sync::mpsc};

    use top_host_api::{Effect, EffectSink, ExecutionPhase, StateContext};
    use top_session::gb_pair::{
        Fitting, Gb, GbConfig, GbExt, GbPair, GbPairExt, GbPairOptions, GbSeat, MEMORY_BYTES,
        SerialTopology, System,
    };

    use super::*;

    struct Discard;
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }

    fn pair(memory: [u8; MEMORY_BYTES]) -> GbPairSession {
        let seat = || {
            let mut rom = vec![0; 0x8000];
            rom[0x100..0x102].copy_from_slice(&[0x18, 0xfe]); // JR to itself
            rom[0x14d] = rom[0x134..0x14d]
                .iter()
                .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
            System::<Gb>::gb_power_on(
                GbConfig::cgb_handover(),
                rom.into_boxed_slice(),
                None,
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let options = GbPairOptions {
            serial: SerialTopology::MobileAdapter(GbSeat::A),
            mobile: Fitting::default(),
            ..GbPairOptions::default()
        };
        let mut system =
            System::<GbPair>::gb_pair_from_seats([seat(), seat()], options, NonZeroU64::MIN)
                .unwrap();
        system.gb_pair_load_mobile_memory(memory).unwrap();
        GbPairSession::from_gb_pair_system(system)
    }

    /// Give `session` another memory in a confirmed frame.
    fn change(session: &mut GbPairSession, memory: [u8; MEMORY_BYTES]) {
        let state = pair(memory).save_bytes().unwrap();
        session
            .load_bytes(StateContext::SameInstance, &state)
            .unwrap();
        let cut = session.system().gb_pair_next_cut();
        assert!(
            session
                .advance_to(cut, ExecutionPhase::Retained, &mut Discard)
                .unwrap()
        );
    }

    #[test]
    fn flush_leaves_the_newest_memory_on_disk() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("adapter.sav");
        let (failures, notices) = mpsc::channel();
        let mut file = MemoryFile::open(path.clone(), failures).unwrap();
        let mut session = pair([0; MEMORY_BYTES]);
        file.flush(&mut session).unwrap();
        assert!(!path.exists());

        change(&mut session, [1; MEMORY_BYTES]);
        file.poll(&mut session);
        change(&mut session, [2; MEMORY_BYTES]);
        file.flush(&mut session).unwrap();
        file.close().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [2; MEMORY_BYTES]);
        assert!(notices.try_recv().is_err());
    }

    #[test]
    fn each_run_of_failures_is_reported_once() {
        let folder = tempfile::tempdir().unwrap();
        // A file in place of the folder makes every write fail until it is gone.
        let blocked = folder.path().join("blocked");
        std::fs::write(&blocked, []).unwrap();
        let (failures, notices) = mpsc::channel();
        let mut file = MemoryFile::open(blocked.join("adapter.sav"), failures).unwrap();
        let mut session = pair([0; MEMORY_BYTES]);
        for memory in [1, 2] {
            change(&mut session, [memory; MEMORY_BYTES]);
            file.poll(&mut session);
            // Each poll takes one failure and offers the image again.
            let mut polls = 0;
            while notices.try_recv().is_err() {
                polls += 1;
                assert!(polls < 10_000, "no failure was reported");
                std::thread::sleep(std::time::Duration::from_millis(1));
                file.poll(&mut session);
            }
            assert!(file.flush(&mut session).is_err());
            file.poll(&mut session);
            assert!(notices.try_recv().is_err());
            std::fs::remove_file(&blocked).unwrap();
            file.flush(&mut session).unwrap();
            std::fs::remove_dir_all(&blocked).unwrap();
            std::fs::write(&blocked, []).unwrap();
        }
        file.close().unwrap();
    }
}
