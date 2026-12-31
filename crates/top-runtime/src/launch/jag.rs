// SPDX-License-Identifier: MPL-2.0
//! Direct Jaguar launch and generation-checked durable stores.

/// Movies of a Jaguar with a cartridge.
pub mod replay;

use std::{io, num::NonZeroU64, path::PathBuf, sync::Arc};
/// A disc of the set [`JagLaunch::spawn_with_discs`] takes.
pub use top_core::CdMedia;
pub use top_core::jag::{
    Board, BootError, Cartridge, CartridgeBoard, CartridgeFormat, CdSpeed, ClockScale, Console,
    Executable, ExecutableFormat, ExecutionProfile, Expansion, Firmware, JagOptions, JagStandard,
    MAX_EXECUTABLE_LEN, MemoryTrack, OPEN_BOOT_SHA1, Profile, Role, Sideload, SideloadError,
};
use top_core::jag::{Controller, SaveKind};
use top_host_api::{CoreSession, JagLoadView, PortSet, Probe as _, StateError, Time};
use top_session::{
    GuardError, PauseHandle, WriteAck, guarded_load,
    jag::{JagCheckpoint, JagSession},
};
use top_workbench::ReplayLaw;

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
    pub object_resolution: top_session::jag::ObjectResolution,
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

    /// A console with a cartridge and a pad in each port, for a host without
    /// settings of its own. It has no save files.
    #[must_use]
    pub fn bare(firmware: Firmware, cartridge: Cartridge) -> Self {
        Self {
            firmware,
            machine_options: JagOptions::default(),
            cartridge: Some(cartridge),
            sideload: None,
            save_paths: Default::default(),
            label: "Atari Jaguar".into(),
            device_labels: Default::default(),
            ports: [Controller::Pad as u32; 2],
            run_ahead: 0,
            object_resolution: top_session::jag::ObjectResolution::Native,
        }
    }

    /// Build the machine and plug its devices in. A live launch, a restart and
    /// the launch from a movie all start here, so that the devices are the same
    /// queued inputs in each. The saves come later.
    fn power_on(self, discs: Arc<[CdMedia]>) -> io::Result<JagSession> {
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
        session
            .set_object_resolution(self.object_resolution)
            .map_err(|error| io::Error::other(format!("Jaguar object resolution: {error:?}")))?;
        Ok(session)
    }

    /// A console whose saves stay in the machine.
    pub(crate) fn without_saves(self) -> io::Result<JagRuntime> {
        let ports = self.ports;
        let session = self.power_on(Arc::from([]))?;
        Ok(JagRuntime::new(session, ports, Vec::new()))
    }

    pub(crate) fn open_with_discs(mut self, discs: Arc<[CdMedia]>) -> io::Result<JagRuntime> {
        let save_paths = std::mem::take(&mut self.save_paths);
        let ports = self.ports;
        let mut session = self.power_on(discs)?;
        let mut stores = Vec::new();
        for (kind, path) in SaveKind::ALL.into_iter().zip(save_paths) {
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
        Ok(JagRuntime::new(session, ports, stores))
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

/// Fields between two bus counts for the performance panel, about four seconds.
const BUS_COUNT_PERIOD: u32 = 240;
/// A count starts this many fields after a field with the stage timer, so the
/// two never meet: the driver samples one field in
/// [`SAMPLE_PERIOD`](crate::performance::SAMPLE_PERIOD).
const BUS_COUNT_OFFSET: u32 = 10;
const _: () = assert!((BUS_COUNT_OFFSET as u64) < crate::performance::SAMPLE_PERIOD);

/// The memory bus by master, for the performance panel. The debugger counts
/// it, on a schedule that visits and reports every edge. That nearly doubles
/// the cost of a field, so the panel counts one now and then.
#[derive(Default)]
struct BusCount {
    open: bool,
    /// The panel switched the debugger's count on, and switches it off again.
    /// A count that a debugger switched on stays on.
    running: bool,
    since_sample: u32,
    since_count: Option<u32>,
    last: Option<JagLoadView>,
}

impl BusCount {
    fn open(&mut self, session: &mut JagSession, open: bool) {
        self.stop(session);
        *self = Self {
            open,
            ..Self::default()
        };
    }

    fn stop(&mut self, session: &mut JagSession) {
        if self.running {
            self.running = session.set_jag_load(false).is_err();
        }
    }

    /// The next field has the stage timer. A count that found no whole field
    /// by now gives up.
    fn sampled(&mut self, session: &mut JagSession) {
        self.since_sample = 0;
        self.stop(session);
    }

    fn before_field(&mut self, session: &mut JagSession) {
        if !self.open {
            return;
        }
        // The first field of a count can start behind a transfer of the field
        // before it. The count then needs a second one.
        if self.running
            && let Ok(view) = session.jag_load_view()
        {
            self.last = Some(view);
            self.stop(session);
        }
        self.since_sample = self.since_sample.saturating_add(1);
        self.since_count = self.since_count.map(|fields| fields.saturating_add(1));
        if self.since_sample == BUS_COUNT_OFFSET
            && self
                .since_count
                .is_none_or(|fields| fields >= BUS_COUNT_PERIOD)
            && session.jag_load_enabled() == Some(false)
        {
            self.running = session.set_jag_load(true).is_ok();
            self.since_count = Some(0);
        }
    }
}

/// A Jaguar with the save files it writes to.
pub struct JagRuntime {
    session: JagSession,
    /// The devices at power-on, for the manifest of a movie.
    ports: [u32; 2],
    /// Empty for the machine of a movie, whose saves stay in it.
    stores: Vec<Store>,
    undo: Option<JagCheckpoint>,
    bus: BusCount,
}

impl JagRuntime {
    fn new(session: JagSession, ports: [u32; 2], stores: Vec<Store>) -> Self {
        Self {
            session,
            ports,
            stores,
            undo: None,
            bus: BusCount::default(),
        }
    }
}

#[cfg(test)]
impl JagRuntime {
    pub(crate) fn close_stores(self) {
        for store in self.stores {
            store.worker.close().unwrap();
        }
    }
}

impl RuntimeSession for JagRuntime {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(replay::replay_law(&self.session))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<top_workbench::Console>> {
        replay::console(&self.session, self.ports).map(|console| vec![console])
    }

    fn unrecordable_part(&self) -> Option<&'static str> {
        self.session.unrecordable_part()
    }

    fn holds_store(&self) -> bool {
        !self.stores.is_empty()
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
        if self.session.local_play_only() || self.session.integrity_mode() {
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
        self.bus.open(&mut self.session, on);
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        if hooks.is_some() {
            self.bus.sampled(&mut self.session);
        }
        self.session.set_profiling(hooks);
    }

    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut top_session::EffectJournal,
        index: u64,
        control: top_host_api::RunControl,
        out: &mut top_host_api::FrameOutputs<'_, 'frame>,
    ) -> top_host_api::RunOutcome {
        self.bus.before_field(&mut self.session);
        journal.run_frame(index, self.core(), control, out)
    }

    fn jag_load(&self) -> Option<JagLoadView> {
        self.session.jag_load_view().ok().or(self.bus.last)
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
        launch_program(dir, value, &[])
    }

    /// `launch_track` with Tom's field timing, 845 clocks a half line and 524
    /// half lines a field.
    fn launch_timed(dir: &std::path::Path) -> JagLaunch {
        let timing = [(0xf0_002e, 844), (0xf0_003e, 523), (0xf0_0028, 1)];
        launch_program(dir, 0x5a, &timing)
    }

    fn launch_program(dir: &std::path::Path, value: u16, setup: &[(u32, u16)]) -> JagLaunch {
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
        for &(addr, data) in setup {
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
            object_resolution: top_session::jag::ObjectResolution::Native,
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
    fn gamedrive_gdbios_reads_card_text_and_exports_a_copy_across_states() {
        // The unoptimized launch and restore frames exceed the test thread's
        // 2 MiB stack. Use the same stack size as Runtime::spawn_with.
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(exercise_gamedrive)
            .unwrap()
            .join()
            .unwrap();
    }

    fn gamedrive_program() -> Vec<u8> {
        // The 68000 calls the stand-in GDBIOS table at $E01000. Read "in"
        // into DRAM, print that string, then copy its four bytes to "out".
        let mut rom = vec![0; 0x1000];
        let words: &[u16] = &[
            0x0020, 0, 0x00e0, 8, // SP and PC
            0x33fc, 0x001b, 0x00f0, 0, // MEMCON1
            0x33fc, 0x100c, 0x00f0, 2, // MEMCON2
            0x207c, 0x00e0, 0x0800, 0x7001, 0x4eb9, 0x00e0, 0x1028, // open
            0x2400, 0x207c, 0, 0x1000, 0x7204, 0x4eb9, 0x00e0, 0x1034, // read
            0x2002, 0x4eb9, 0x00e0, 0x102c, // close
            0x207c, 0, 0x1000, 0x4eb9, 0x00e0, 0x1068, // print
            0x207c, 0x00e0, 0x0810, 0x700a, 0x4eb9, 0x00e0, 0x1028, // create
            0x2400, 0x207c, 0, 0x1000, 0x7204, 0x4eb9, 0x00e0, 0x1038, // write
            0x2002, 0x4eb9, 0x00e0, 0x102c, 0x60fe, // close and spin
        ];
        for (pair, word) in rom.chunks_exact_mut(2).zip(words) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        rom[0x800..0x802].copy_from_slice(b"in");
        rom[0x810..0x813].copy_from_slice(b"out");
        rom.extend_from_slice(&top_cart::gamedrive::gdbios::block());
        rom
    }

    fn exercise_gamedrive() {
        use top_core::jag::HostFileImage;
        use top_host_api::{DebugError, JagProbeExt};

        let rom = gamedrive_program();
        let dir = tempfile::tempdir().unwrap();
        for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
            let open = |data: &[u8]| {
                let image = HostFileImage::from_entries(&[("in", data)]).unwrap();
                let cart = Cartridge::gamedrive(&[0; 0x2000])
                    .unwrap()
                    .with_host_files(image);
                JagLaunch {
                    firmware: Firmware::synthetic(&rom),
                    cartridge: Some(cart),
                    machine_options: JagOptions {
                        execution,
                        ..Default::default()
                    },
                    ..launch_track(dir.path(), 0)
                }
                .open_with_discs(Arc::from([]))
                .unwrap()
            };
            let mut live = open(b"GD\n\0");
            let exact = execution == ExecutionProfile::Exact;
            assert_eq!(live.gdb_target().is_some(), exact);
            if exact {
                assert_eq!(
                    live.session.jag_skunkboard_line("no"),
                    Err(DebugError::Unavailable)
                );
            } else {
                assert!(live.session.jag_skunkboard_line("no").is_err());
            }
            run_field(&mut live);
            assert_eq!(live.unrecordable_part(), Some("Jaguar GameDrive"));
            assert!(live.manifest_consoles().is_none());
            let mut state = Snapshot::default();
            live.session
                .save_state(StateContext::File, &mut state)
                .unwrap();
            let exported = |runtime: &JagRuntime| {
                if !exact {
                    assert!(runtime.session.jag_host_view(true).is_none());
                    return;
                }
                let view = runtime.session.jag_host_view(true).unwrap();
                assert_eq!(view.input_space, None);
                assert_eq!(
                    view.files.unwrap(),
                    vec![
                        (String::from("in"), b"GD\n\0".to_vec()),
                        (String::from("out"), b"GD\n\0".to_vec()),
                    ]
                );
            };
            let check_text_and_close = |runtime: JagRuntime| {
                let text = runtime.session.kdebug_console();
                assert_eq!(text.is_some(), exact);
                if let Some(text) = text {
                    assert_eq!(text.lines.len(), 1);
                    assert_eq!(text.lines[0].text.as_ref(), "GD");
                }
                runtime.close_stores();
            };
            exported(&live);
            check_text_and_close(live);
            let mut other = open(b"NO\n\0");
            assert!(
                other
                    .session
                    .load_state(StateContext::File, StateSource::Bytes(&state.0))
                    .is_err()
            );
            other.close_stores();
            let mut replay = open(b"GD\n\0");
            replay
                .session
                .load_state(StateContext::File, StateSource::Bytes(&state.0))
                .unwrap();
            exported(&replay);
            replay.close_stores();
        }
    }

    #[test]
    fn the_panel_counts_the_bus_away_from_the_stage_sample() {
        use crate::performance::{SAMPLE_PERIOD, Stage, measure_sampled};

        let scratch = tempfile::tempdir().unwrap();
        let open = || {
            launch_timed(scratch.path())
                .open_with_discs(Arc::from([]))
                .unwrap()
        };
        let frame = |runtime: &mut JagRuntime, journal: &mut _, field| {
            let outcome = RuntimeSession::run_field(
                runtime,
                journal,
                field,
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Discard,
                    effects: &mut Discard,
                },
            );
            assert_eq!(outcome, RunOutcome::FrameDone);
        };
        let state = |runtime: &mut JagRuntime| {
            let mut image = Snapshot::default();
            runtime
                .session
                .save_state(StateContext::SameBinary, &mut image)
                .unwrap();
            image.0
        };
        let mut plain = open();
        let mut measured = open();
        measured.capture_jag_load(true);
        let mut plain_journal = top_session::EffectJournal::default();
        let mut journal = top_session::EffectJournal::default();
        let mut counted = 0;
        for field in 0..2 * SAMPLE_PERIOD {
            frame(&mut plain, &mut plain_journal, field);
            if field % SAMPLE_PERIOD == 0 {
                let ((), data) = measure_sampled(Stage::Scheduler, |hooks| {
                    measured.set_profiling(Some(hooks));
                    frame(&mut measured, &mut journal, field);
                    measured.set_profiling(None);
                });
                assert_eq!(measured.session.jag_load_enabled(), Some(false));
                assert!(data.work[Stage::M68000 as usize] > 0);
            } else {
                frame(&mut measured, &mut journal, field);
                counted += u32::from(measured.session.jag_load_enabled() == Some(true));
            }
            assert_eq!(state(&mut measured), state(&mut plain), "field {field}");
        }
        assert!((1..=2).contains(&counted), "{counted} fields");
        assert!(measured.jag_load().unwrap().m68k.transfers > 0);

        // A debugger's own count survives the panel.
        measured.session.set_jag_load(true).unwrap();
        measured.capture_jag_load(false);
        assert_eq!(measured.session.jag_load_enabled(), Some(true));
        for store in plain.stores.into_iter().chain(measured.stores) {
            store.worker.close().unwrap();
        }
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
    fn a_private_timeline_cannot_create_or_replace_the_memory_track_save() {
        let scratch = tempfile::tempdir().unwrap();
        let launch = launch_track(scratch.path(), 0x5a);
        let path = launch.save_paths[2].clone();
        let mut live = launch.clone().open_with_discs(Arc::from([])).unwrap();
        run_field(&mut live);

        // A state of a peer never owns the saves of the machine that loads it.
        let mut replay = launch.open_with_discs(Arc::from([])).unwrap();
        let mut before = Snapshot::default();
        replay
            .session
            .save_state(StateContext::Netplay, &mut before)
            .unwrap();
        replay
            .session
            .load_state(StateContext::Netplay, StateSource::Bytes(&before.0))
            .unwrap();
        let mut before_write = replay.session.checkpoint().unwrap();
        run_field(&mut replay);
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
