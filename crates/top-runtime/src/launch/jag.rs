// SPDX-License-Identifier: MPL-2.0
//! Direct Jaguar launch and generation-checked durable stores.

use std::{io, num::NonZeroU64, path::PathBuf, sync::Arc};
/// A disc of the set [`JagLaunch::spawn_with_discs`] takes.
pub use top_core::CdMedia;
use top_core::jag::SaveKind;
pub use top_core::jag::{
    Board, BootError, Cartridge, CartridgeFormat, CdSpeed, ClockScale, Console, Executable,
    ExecutableFormat, ExecutionProfile, Expansion, Firmware, JagOptions, JagStandard,
    MAX_EXECUTABLE_LEN, MemoryTrack, Profile, Role, Sideload, SideloadError,
};
use top_host_api::{CoreSession, JagLoadView, PortSet, Probe as _, StateError, Time};
use top_session::{
    GuardError, PauseHandle, WriteAck, guarded_load,
    jag::{JagCheckpoint, JagSession},
};

use crate::{
    CdTrayStatus, Clock, FrameReceiver, Runtime, RuntimeOptions, RuntimeSession,
    io_worker::{SaveWorker, card_conflict},
    session::RuntimeRewind,
};

#[derive(Clone)]
pub struct JagLaunch {
    pub firmware: Firmware,
    pub machine_options: JagOptions,
    pub cartridge: Option<Cartridge>,
    /// A development upload, which never has a cartridge beside it.
    pub sideload: Option<Sideload>,
    pub save_paths: [PathBuf; 3],
    pub label: String,
    /// Names of the port devices, indexed by [`top_core::jag::Controller`]
    /// code.
    pub device_labels: [String; 8],
    /// The devices plugged in at start, as [`top_core::jag::Controller`]
    /// codes. Later swaps are recorded inputs and never restart the game.
    pub ports: [u32; 2],
    /// Predicted fields shown at start: 0, 1 or 2.
    pub run_ahead: u8,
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
        self.spawn_with_discs(Arc::from([]), clock, options)
    }

    /// Start paused with the first image from the admitted disc set inserted.
    ///
    /// # Errors
    /// The firmware, media set, save stores or runtime refused startup.
    pub fn spawn_with_discs(
        self,
        discs: Arc<[CdMedia]>,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Runtime::spawn_with(clock, None, options, move |_| self.open_with_discs(discs))
    }

    fn open_with_discs(self, discs: Arc<[CdMedia]>) -> io::Result<JagRuntime> {
        let mut session = match self.sideload {
            // An upload has its own constructor and never mounts discs.
            Some(sideload) => JagSession::boot_sideload(
                self.firmware,
                sideload,
                0,
                NonZeroU64::MIN,
                (&self.label, &self.device_labels),
                self.machine_options,
            ),
            None => JagSession::boot_with_options(
                self.firmware,
                self.cartridge,
                discs,
                0,
                NonZeroU64::MIN,
                (&self.label, &self.device_labels),
                self.machine_options,
            ),
        }
        .map_err(io::Error::other)?;
        for (port, device) in [0, 1].into_iter().zip(self.ports) {
            session
                .set_device(port, device)
                .map_err(|error| io::Error::other(format!("Jaguar port {port}: {error:?}")))?;
        }
        session
            .set_run_ahead(core::num::NonZeroU8::new(self.run_ahead))
            .map_err(|error| io::Error::other(format!("Jaguar run-ahead: {error:?}")))?;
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
        Ok(JagRuntime {
            session,
            stores,
            undo: None,
            counts_bus: false,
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
    undo: Option<JagCheckpoint>,
    /// The bus count was switched on for the performance panel, so closing
    /// the panel switches it off again and leaves a debugger's own on.
    counts_bus: bool,
}

impl RuntimeSession for JagRuntime {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn performance_root(&self) -> crate::performance::Stage {
        crate::performance::Stage::Scheduler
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
        if self.session.integrity_mode() {
            None
        } else {
            Some(&mut self.session)
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.session.integrity_mode(), false)
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn capture_jag_load(&mut self, on: bool) {
        let running = self.session.jag_load_enabled() == Some(true);
        if on && !running {
            self.counts_bus = self.session.set_jag_load(true).is_ok();
        } else if !on && self.counts_bus {
            self.counts_bus = self.session.set_jag_load(false).is_err();
        }
    }

    fn jag_load(&self) -> Option<JagLoadView> {
        self.session.jag_load_view().ok()
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.session.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        let checkpoint = self.session.checkpoint().map_err(GuardError::Backup)?;
        guarded_load(
            &mut self.session,
            top_host_api::StateContext::File,
            top_host_api::StateSource::Bytes(bytes),
        )?;
        self.undo = Some(checkpoint);
        Ok(())
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        let mut checkpoint = self.undo.take().ok_or(StateError::Invalid)?;
        self.session.restore_checkpoint(&mut checkpoint)
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn cd_tray(&mut self) -> Option<CdTrayStatus> {
        let media = self.session.media()?;
        CdTrayStatus::new(media.ejected(), media.image_count(), media.image_index())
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

    use top_host_api::{
        AudioSink, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl, RunOutcome,
        StateContext, StateSink, StateSource, VideoOut,
    };

    #[derive(Default)]
    struct Snapshot(Vec<u8>);

    impl StateSink for Snapshot {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    struct Discard;

    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    impl EffectSink for Discard {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    fn launch_track(dir: &std::path::Path, value: u16) -> JagLaunch {
        let mut console = vec![0xff; 0x100];
        console[..4].copy_from_slice(&0x20_0000_u32.to_be_bytes());
        console[4..8].copy_from_slice(&0xe0_0100_u32.to_be_bytes());
        let move_word = |code: &mut Vec<u8>, addr: u32, data: u16| {
            // MOVE.W #data,(addr).L
            code.extend_from_slice(&[0x33, 0xfc]);
            code.extend_from_slice(&data.to_be_bytes());
            code.extend_from_slice(&addr.to_be_bytes());
        };
        for (addr, data) in [
            (0xf0_0000, 0x001b), // ROMHI, 16-bit ROM1
            (0xf0_0002, 0x100c), // big endian
            (0xf0_0028, 0),      // VMODE
            (0xdf_ff00, 0),      // release CD ROM
        ] {
            move_word(&mut console, addr, data);
        }
        // JMP $880000, the next cartridge ROM address above the flash window.
        console.extend_from_slice(&[0x4e, 0xf9, 0, 0x88, 0, 0]);
        let mut cart = vec![0xff; 0x8_0000];
        for (addr, data) in [
            (0x81_5554, 0xaa),
            (0x80_aaa8, 0x55),
            (0x81_5554, 0xa0),
            (0x80_0000, value),
        ] {
            move_word(&mut cart, addr, data);
        }
        cart.extend_from_slice(&[0x60, 0xfe]);
        JagLaunch {
            firmware: Firmware::synthetic_cd(&console, &[])
                .with_memory_track(MemoryTrack::Am29f010),
            machine_options: JagOptions::default(),
            cartridge: Some(Cartridge::parse(&cart, CartridgeFormat::Raw).unwrap()),
            sideload: None,
            save_paths: [
                "cart.srm",
                "cd-eeprom.srm",
                "profile-memory-track-am29f010.srm",
            ]
            .map(|name| dir.join(name)),
            label: "Synthetic Jaguar CD".into(),
            device_labels: Default::default(),
            ports: [1, 1],
            run_ahead: 0,
        }
    }

    fn run_field(runtime: &mut JagRuntime) {
        let mut audio = Discard;
        let mut effects = Discard;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        let outcome = runtime.session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: true,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        );
        assert_eq!(outcome, RunOutcome::FrameDone);
    }

    #[test]
    fn memory_track_first_save_reopen_conflict_and_unload_after_restore() {
        let scratch = tempfile::tempdir().unwrap();
        let launch = launch_track(scratch.path(), 0x5a);
        let path = launch.save_paths[2].clone();
        let mut first = launch.open_with_discs(Arc::from([])).unwrap();
        let mut stale = launch_track(scratch.path(), 0x33)
            .open_with_discs(Arc::from([]))
            .unwrap();
        assert!(!path.exists());
        assert_eq!(
            first.session.save_len(SaveKind::MemoryTrack),
            Some(0x2_0000)
        );
        assert_eq!(first.session.save_len(SaveKind::Cartridge), None);

        let mut old = Snapshot::default();
        first
            .session
            .save_state(StateContext::SameInstance, &mut old)
            .unwrap();
        run_field(&mut first);
        first.commit_durable().unwrap();
        let formatted = fs::read(&path).unwrap();
        assert_eq!(formatted.len(), 0x2_0000);
        assert_eq!(formatted[0], 0x5a);
        assert!(formatted[1..].iter().all(|&b| b == 0xff));

        run_field(&mut stale);
        let conflict = stale.commit_durable().unwrap_err();
        assert!(card_conflict(&conflict).is_some());
        assert_eq!(fs::read(&path).unwrap(), formatted);
        stale.finish_console().unwrap();

        // Reopening the same profile sees the prior byte. Program the same
        // location from another cartridge session and check the flash AND.
        let mut reopened = launch_track(scratch.path(), 0xe7)
            .open_with_discs(Arc::from([]))
            .unwrap();
        run_field(&mut reopened);
        reopened.finish_console().unwrap();
        let mut newer = formatted;
        newer[0] = 0x42;
        assert_eq!(fs::read(&path).unwrap(), newer);

        first
            .session
            .load_state(StateContext::SameInstance, StateSource::Bytes(&old.0))
            .unwrap();
        run_field(&mut first); // recreate the old write on the private timeline
        first.finish_console().unwrap();
        assert_eq!(fs::read(path).unwrap(), newer);

        for stores in [first.stores, stale.stores, reopened.stores] {
            for store in stores {
                store.worker.close().unwrap();
            }
        }
    }

    #[test]
    fn replay_cannot_create_or_replace_the_memory_track_save() {
        let scratch = tempfile::tempdir().unwrap();
        let launch = launch_track(scratch.path(), 0x5a);
        let path = launch.save_paths[2].clone();
        let mut live = launch.clone().open_with_discs(Arc::from([])).unwrap();
        live.session.begin_movie().unwrap();
        run_field(&mut live);
        let movie = Arc::new(live.session.finish_movie().unwrap());

        let mut replay = launch.open_with_discs(Arc::from([])).unwrap();
        replay.session.play_movie(movie).unwrap();
        let mut before_write = replay.session.checkpoint().unwrap();
        run_field(&mut replay);
        assert!(replay.session.movie_finished());
        replay.finish_console().unwrap();
        assert!(!path.exists());

        live.finish_console().unwrap();
        let confirmed = fs::read(&path).unwrap();
        assert_eq!(confirmed[0], 0x5a);
        replay
            .session
            .restore_checkpoint(&mut before_write)
            .unwrap();
        run_field(&mut replay);
        replay.session.stop_movie();
        replay.finish_console().unwrap();
        assert_eq!(fs::read(path).unwrap(), confirmed);

        for stores in [live.stores, replay.stores] {
            for store in stores {
                store.worker.close().unwrap();
            }
        }
    }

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
