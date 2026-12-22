// SPDX-License-Identifier: MPL-2.0
//! Direct Jaguar launch and generation-checked durable stores.

use std::{io, num::NonZeroU64, path::PathBuf, sync::Arc};
use top_core::jag::SaveKind;
pub use top_core::jag::{
    Board, BootError, Cartridge, CartridgeFormat, CdSpeed, ClockScale, Console, Executable,
    Expansion, Firmware, JagOptions, JagStandard, MAX_EXECUTABLE_LEN, Profile, Role, Sideload,
    SideloadError,
};
use top_host_api::{CoreSession, PortSet, StateError, Time};
use top_session::{PauseHandle, WriteAck, jag::JagSession};

use crate::{
    Clock, FrameReceiver, Runtime, RuntimeOptions, RuntimeSession,
    io_worker::{SaveWorker, card_conflict},
};

#[derive(Clone)]
pub struct JagLaunch {
    pub firmware: Firmware,
    pub machine_options: JagOptions,
    pub cartridge: Option<Cartridge>,
    /// An explicit development upload, which never has a cartridge beside it.
    pub sideload: Option<Sideload>,
    pub save_paths: [PathBuf; 3],
    pub label: String,
    pub pad_label: String,
}

impl JagLaunch {
    /// Start paused on the core thread.
    ///
    /// # Errors
    /// The core, its optional save stores, or the runtime refused startup.
    pub fn spawn(
        self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Runtime::spawn_with(clock, None, options, move |_| {
            let mut session = match self.sideload {
                Some(sideload) => JagSession::boot_sideload(
                    self.firmware,
                    sideload,
                    0,
                    NonZeroU64::MIN,
                    (&self.label, &self.pad_label),
                    self.machine_options,
                ),
                None => JagSession::boot_with_options(
                    self.firmware,
                    self.cartridge,
                    Arc::from([]),
                    0,
                    NonZeroU64::MIN,
                    (&self.label, &self.pad_label),
                    self.machine_options,
                ),
            }
            .map_err(io::Error::other)?;
            let mut stores = Vec::new();
            for (kind, path) in SaveKind::ALL.into_iter().zip(self.save_paths) {
                if let Some(len) = session.save_len(kind) {
                    let (worker, initial) = SaveWorker::start_jag(path, len)?;
                    if let Some(bytes) = initial {
                        session
                            .initialize_save(kind, &bytes)
                            .map_err(|e| io::Error::other(format!("{e:?}")))?;
                    }
                    stores.push(Store {
                        kind,
                        worker,
                        pending: false,
                        failed: false,
                    });
                }
            }
            Ok(JagRuntime { session, stores })
        })
    }
}

struct Store {
    kind: SaveKind,
    worker: SaveWorker,
    pending: bool,
    failed: bool,
}

impl Store {
    fn offer(&mut self, session: &mut JagSession) -> io::Result<()> {
        if !self.pending
            && let Some(image) = session.save_offer(self.kind)
        {
            self.worker
                .write((image.generation, image.bytes.to_vec()))?;
            self.pending = true;
        }
        Ok(())
    }

    fn acknowledged(
        &mut self,
        session: &mut JagSession,
        (id, result): crate::io_worker::Reply,
    ) -> io::Result<()> {
        self.pending = false;
        match result {
            Ok(()) => session.acknowledge_save(self.kind, id, WriteAck::Complete),
            Err(error) if card_conflict(&error).is_some() => {
                session.acknowledge_save(self.kind, id, WriteAck::Incomplete);
                session.detach_save(self.kind);
                return Err(error);
            }
            Err(error) => {
                session.acknowledge_save(self.kind, id, WriteAck::Incomplete);
                return Err(error);
            }
        }
        Ok(())
    }

    fn wait(&mut self, session: &mut JagSession) -> io::Result<()> {
        if self.pending {
            let reply = self.worker.replies.recv().map_err(io::Error::other)?;
            self.acknowledged(session, reply)?;
        }
        Ok(())
    }
}

struct JagRuntime {
    session: JagSession,
    stores: Vec<Store>,
}

impl RuntimeSession for JagRuntime {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            self.session
                .enter_integrity_claim(top_session::IntegrityClaim::Hardcore)
        } else {
            Ok(())
        }
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.behaviour_epoch())
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(self.session.pause_handle())
    }

    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(&mut self.session)
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.session.save_named_slot(label)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.session.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.session.device(1)
    }

    fn poll_durable(&mut self) {
        for store in &mut self.stores {
            if let Ok(reply) = store.worker.replies.try_recv() {
                store.failed = store.acknowledged(&mut self.session, reply).is_err();
            }
            if !store.failed {
                store.failed = store.offer(&mut self.session).is_err();
            }
        }
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        let mut result = Ok(());
        for store in &mut self.stores {
            let save = store
                .wait(&mut self.session)
                .and_then(|()| store.offer(&mut self.session))
                .and_then(|()| store.wait(&mut self.session));
            store.failed = save.is_err();
            result = result.and(save);
        }
        result
    }

    fn finish_console(&mut self) -> io::Result<()> {
        self.commit_durable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn stale_jaguar_save_worker_cannot_replace_the_newer_generation() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("jag-cart-test-eeprom.srm");
        let (first, initial) = SaveWorker::start_jag(path.clone(), 2).unwrap();
        let (stale, _) = SaveWorker::start_jag(path.clone(), 2).unwrap();
        assert!(initial.is_none());

        first.write((1, vec![1, 2])).unwrap();
        first.replies.recv().unwrap().1.unwrap();
        stale.write((1, vec![3, 4])).unwrap();
        let conflict = stale.replies.recv().unwrap().1.unwrap_err();
        assert!(card_conflict(&conflict).is_some());
        assert_eq!(fs::read(path).unwrap(), [1, 2]);

        stale.close().unwrap();
        first.close().unwrap();
    }
}
