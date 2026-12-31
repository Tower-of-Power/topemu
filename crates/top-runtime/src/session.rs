// SPDX-License-Identifier: MPL-2.0
use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};
use top_host_api::clock::ClockReading;
use top_host_api::{
    CoreSession, IntegrityReport, OptionDef, StateContext, StateError, StateSink, StateSource,
    StateToken, Time, cheat_entry, entry_list_with, wire::Entry,
};
use top_session::{
    A2600Session, DebugSession, Directory, GgPairSession, GgSeat, GuardError, PauseHandle,
    VerifyGate, WriteAck, guarded_load, inspect_slot, wrap_slot,
};
use top_workbench::{Console, ReplayLaw};

use crate::{
    launch::{a2600, a5200, a7800, gb, md, odyssey, sms, x32},
    neogeo_desktop::NeoGeoDesktop,
};

/// A board may expose passive reads internally without permitting a host
/// debugger. Keep ordinary pause and settings inspection available either way.
pub(crate) fn debug_probe(
    core: &mut dyn CoreSession,
) -> Result<&mut dyn top_host_api::Probe, top_host_api::DebugError> {
    if core.local_play_only() {
        return Err(top_host_api::DebugError::Refused);
    }
    core.probe().ok_or(top_host_api::DebugError::Unsupported)
}

/// Deterministic unit image and clock-away duration ready for
/// `HostEventKind::Insert` (ADR-0070 U8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedUnit {
    /// Complete deterministic bytes to shelve in
    /// [`SaveSet`](top_session::save_set::SaveSet) (memory plus any
    /// deterministic clock registers/phase, without host stamps).
    pub image: Vec<u8>,
    /// Seconds the unit's clock was away (`HostEventKind::Insert::away`).
    pub away: u64,
}

/// What a session says about its own settings, read at one command boundary.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inspected {
    /// Live selection, separate from the binding configuration rows.
    pub execution: Option<top_host_api::ExecutionReport>,
    pub report: IntegrityReport,
    /// The active-entry list (ADR-0042 §2.4). A host that needs the list takes
    /// this one and never builds its own.
    pub entries: Vec<Entry>,
    /// Option schema and live values reported by the running session.
    pub options: Vec<(OptionDef, Option<String>)>,
}

impl Inspected {
    /// `content` holds the rows only the host knows
    /// ([`RuntimeOptions::content`](crate::RuntimeOptions::content)).
    pub(crate) fn of(session: &mut dyn RuntimeSession, content: &[Entry]) -> Self {
        let hosted = session.hosted_snapshot().is_some();
        let texts = session.cheat_texts().into_iter().enumerate();
        let cheats = texts.map(|(index, text)| cheat_entry(index, text));
        let core = session.core();
        let execution = core.execution();
        let schedule = execution
            .as_ref()
            .and_then(|report| top_session::execution::schedule_entry(&report.identity));
        let others = cheats
            .chain(content.iter().cloned())
            .chain(schedule)
            .collect();
        let report = core.integrity();
        let options = core.options();
        // A report may leave out an option the session has away from its
        // default, and the list would then call it default.
        let mut full = report.clone();
        for def in options.schema() {
            if !full.options.iter().any(|(key, _)| *key == def.key)
                && let Some(value) = options.value(&def.key)
            {
                full.options.push((def.key.clone(), value.to_owned()));
            }
        }
        // The options of a hosted core are another program's and have no class
        // of ours. Without its schema they are listed as configuration with
        // the value in use, which `rc_libretro` judges.
        let schema: &[OptionDef] = if hosted { &[] } else { options.schema() };
        let entries = entry_list_with(schema, &full, others);
        let options = options
            .schema()
            .iter()
            .map(|def| {
                let current = options.value(&def.key).map(str::to_owned);
                (def.clone(), current)
            })
            .collect();
        Self {
            execution,
            report,
            entries,
            options,
        }
    }
}

/// Rewind services shared by native cartridge sessions.
pub trait RuntimeRewind {
    fn integrity_mode(&self) -> bool;
    /// Whether rewind is on while the player has not chosen. A new console with
    /// more than 4 MiB of memory blocks answers no until its measured row
    /// passes (ADR-0071 §5.4 and §5.5).
    fn rewind_by_default(&self) -> bool {
        true
    }
    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool;
    fn disable_rewind(&mut self);
    fn rewind_available(&self) -> usize;
    fn rewind_storage(&self) -> (usize, usize, bool);
    /// Keep the present cut. The host calls this after each field that it wants
    /// in the history, and measures and spaces the calls (ADR-0071 §5.3). So a
    /// session does not keep the cut of a field that it returns to the host. It
    /// may keep the cut of a load, and of a field that ends inside a debugger
    /// run.
    ///
    /// # Errors
    /// Reports an unavailable or invalid checkpoint.
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError>;
    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool;
    /// # Errors
    /// Reports an unavailable or invalid checkpoint.
    fn rewind(&mut self, fields: usize) -> Result<(), StateError>;
}

/// For a session without an integrity gate.
pub(crate) const fn no_integrity_gate<T>(_: &T) -> bool {
    false
}

macro_rules! runtime_rewind {
    ($session:ty, $integrity:expr $(, const $profile:ident: bool)? $(, default = $default:expr)?) => {
        impl $(<const $profile: bool>)? RuntimeRewind for $session {
            fn integrity_mode(&self) -> bool {
                $integrity(self)
            }
            $(fn rewind_by_default(&self) -> bool {
                $default(self)
            })?
            fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
                <$session>::configure_rewind(self, bytes, fields)
            }
            fn disable_rewind(&mut self) {
                <$session>::disable_rewind(self)
            }
            fn rewind_available(&self) -> usize {
                <$session>::rewind_available(self)
            }
            fn rewind_storage(&self) -> (usize, usize, bool) {
                <$session>::rewind_storage(self)
            }
            fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
                <$session>::capture_rewind(self)
            }
            fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
                <$session>::accept_rewind(self, result)
            }
            fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
                <$session>::rewind(self, fields)
            }
        }
    };
}
pub(crate) use runtime_rewind;

runtime_rewind!(
    top_session::TdoSession,
    top_session::TdoSession::integrity_mode
);
runtime_rewind!(
    top_session::PcfxSession,
    top_session::PcfxSession::integrity_mode
);
runtime_rewind!(DebugSession, DebugSession::integrity_mode);
runtime_rewind!(GgPairSession, GgPairSession::integrity_mode);
runtime_rewind!(top_session::gb_pair::GbPairSession, no_integrity_gate);
runtime_rewind!(top_session::gb_quad::GbQuadSession, no_integrity_gate);
runtime_rewind!(top_session::OdysseySession, no_integrity_gate);
runtime_rewind!(
    top_session::SmsSession,
    top_session::SmsSession::integrity_mode
);
runtime_rewind!(
    top_session::NativeSession<top_core::S32xProfile<false, true, PEER>>,
    <top_session::NativeSession<top_core::S32xProfile<false, true, PEER>>>::integrity_mode,
    const PEER: bool
);
runtime_rewind!(
    top_session::NativeSession<top_core::MdCd>,
    <top_session::NativeSession<top_core::MdCd>>::integrity_mode
);
runtime_rewind!(
    top_session::NativeSession<top_core::S32xCd>,
    <top_session::NativeSession<top_core::S32xCd>>::integrity_mode
);
runtime_rewind!(
    top_session::NgcdSession,
    top_session::NgcdSession::integrity_mode
);
runtime_rewind!(
    top_session::NeoGeoSession,
    top_session::NeoGeoSession::integrity_mode
);
runtime_rewind!(
    top_session::SnesSession,
    top_session::SnesSession::integrity_mode
);

runtime_rewind!(
    top_session::jag::JagSession,
    top_session::jag::JagSession::integrity_mode
);

impl RuntimeRewind for top_session::mld::MldSession {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }
    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.configure_rewind(bytes, fields)
    }
    fn disable_rewind(&mut self) {
        self.disable_rewind();
    }
    fn rewind_available(&self) -> usize {
        self.rewind_available()
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind_storage()
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        self.capture_rewind()
    }
    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        self.accept_rewind(result)
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.rewind(fields)
    }
}

/// Nominal field of a session whose fixed-vsync lock is qualified by
/// measuring completed fields (ADR-0020, output and pacing).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FixedVsyncField {
    /// Scheduled ticks of one field of the declared display format.
    pub ticks: u64,
    /// The farthest a field may be from `ticks` and still be of the declared
    /// length, itself included: 0 for a machine whose fields never vary, half
    /// a line for one that alternates between the two whole-line lengths
    /// around `ticks`.
    pub tolerance: u64,
}

/// One completed field as the cadence window sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldCadence {
    /// Scheduled ticks from the opening to the closing cut.
    pub ticks: u64,
    /// Whether the field closed on a qualified vertical sync.
    pub aligned: bool,
}

/// Session services that the core thread needs in addition to the portable
/// core contract. The cut and constant tick rate describe one clock domain
/// during forward execution. A successful load can move to an earlier cut.
/// This driver accepts software video and duplicate frames.
pub trait RuntimeSession {
    /// The physical list at power-on, when the session can report it (ADR-0066).
    /// A bench asks each seat separately. No settings or save names depend on it.
    fn content_id(&self) -> Option<top_content::ContentId> {
        None
    }

    fn mld(&mut self) -> Option<&mut top_session::mld::MldSession> {
        None
    }

    fn mld_status(&self) -> Option<crate::mld::Status> {
        None
    }

    /// Count the Jaguar shared bus per master while a monitor panel is open.
    /// Observation only; other consoles ignore it.
    fn capture_jag_load(&mut self, _on: bool) {}

    /// The latest completed field of that count.
    fn jag_load(&self) -> Option<top_host_api::JagLoadView> {
        None
    }

    fn diagnostic_machine(&mut self) -> Option<&mut dyn top_core::DiagnosticMachine> {
        None
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        None
    }

    /// The state hash at the current cut (ADR-0003 §7). It changes nothing.
    ///
    /// # Errors
    /// Refuses a cut without one. A session that never has one cannot record.
    fn state_hash(&mut self) -> Result<u64, StateError> {
        Err(StateError::Unsupported)
    }

    /// What the results depend on besides the inputs. `None` for a session
    /// that cannot record.
    fn replay_law(&mut self) -> Option<ReplayLaw> {
        None
    }

    /// What the machine holds, read before its first field: the durable images
    /// are those it starts with. `None` for a session that cannot record. The
    /// entries of the manifest are those of [`Inspected`].
    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        None
    }

    /// The gate that keeps every input but the movie's out of the machine
    /// (ADR-0042 §2.11 V6). `None` for a session that has no such gate, which
    /// then verifies no movie.
    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        None
    }

    /// Rotation requested by the core for presentation.
    fn video_rotation(&self) -> top_gfx::Rotation {
        top_gfx::Rotation::R0
    }

    fn core_shutdown_requested(&self) -> bool {
        false
    }

    fn hosted_snapshot(&mut self) -> Option<crate::libretro::HostedCoreSnapshot> {
        None
    }

    /// # Errors
    /// Returns an error for an unknown port or unsupported device.
    fn set_port_device(
        &mut self,
        port: u32,
        device: u32,
    ) -> Result<(), top_host_api::ControlError> {
        self.core().ports().set_device(port, device)
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        None
    }
    /// MD, PBC-on-MD, Mega CD and 32X use reference-scale canonical PCM.
    /// Standalone Sega 8-bit sessions override this to retain their makeup.
    fn audio_family(&self) -> crate::AudioFamily {
        crate::AudioFamily::MegaDrive
    }

    /// `Some` when fields vary in length, so the runtime locks to a fixed
    /// refresh only after measuring the cadence. Other families keep their
    /// existing vsync behaviour.
    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        None
    }

    /// The field completed since the last call, if any.
    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        None
    }

    fn native_capture(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        None
    }
    fn video_view_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        None
    }
    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        None
    }
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        self.presenter_session()
            .map(|session| session as &mut dyn RuntimeRewind)
    }

    fn video_accuracy_label(&self) -> Option<&'static str> {
        None
    }

    fn core(&mut self) -> &mut dyn CoreSession;
    /// Side-effect-free `RetroAchievements` memory view for this session, or
    /// `None` when the system has no supported console ID (for example Mega LD
    /// or Neo Geo AES/MVS deferred to `#960`).
    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        None
    }
    /// Borrowed zero-copy view of a hosted libretro core's memory
    /// (`SET_MEMORY_MAPS` + raw `SYSTEM_RAM`/`SAVE_RAM`) at a confirmed cut.
    /// Native sessions return `None` and expose [`Self::achievement_memory`].
    fn hosted_achievement_memory(&mut self) -> Option<top_libretro_host::HostedMemoryView<'_>> {
        None
    }
    /// Native sessions can hand the presenter a sealed MD field.
    fn presenter_session(&mut self) -> Option<&mut DebugSession> {
        None
    }

    /// The session the live GDB stub attaches to: a native Mega Drive session
    /// (not Power Base Converter mode), a Neo Geo family session, a Jaguar
    /// session, a 32X cartridge session or a PC-FX session. Other
    /// compositions answer `None` and the stub refuses to start on them.
    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        self.presenter_session()
            .filter(|session| !session.is_pbc())
            .map(|session| session as &mut dyn crate::gdb::GdbTarget)
    }

    /// Root accounting stage for this session's native execution.
    fn performance_root(&self) -> crate::performance::Stage {
        crate::performance::Stage::Presentation
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        if let Some(session) = self.presenter_session() {
            session.set_profiling(hooks);
        }
    }
    fn fired_hypotheses(&mut self) -> u32 {
        self.presenter_session()
            .map_or(0, |session| session.fired_video_hacks())
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.presenter_session()
            .and_then(|session| session.digests())
    }

    fn gg_audio_focus(&self) -> Option<GgSeat> {
        None
    }

    fn lynx_audio_focus(&self) -> Option<top_session::LynxSeat> {
        None
    }

    /// Drive one retained field through the runtime's effect journal.
    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut top_session::EffectJournal,
        index: u64,
        control: top_host_api::RunControl,
        out: &mut top_host_api::FrameOutputs<'_, 'frame>,
    ) -> top_host_api::RunOutcome {
        journal.run_frame(index, self.core(), control, out)
    }

    /// Finish retained-frame bookkeeping after the driver releases the output borrow.
    fn finish_field(&mut self) {}

    fn cut(&self) -> Time;
    fn ticks_per_second(&self) -> NonZeroU64;

    /// Exact rational tick rate in Hz for families whose tick grid is a
    /// non-integer rational (such as NTSC NES at `472,500,000 / 11` Hz).
    fn ticks_per_second_ratio(&self) -> top_host_api::Ratio {
        top_host_api::Ratio {
            numerator: self.ticks_per_second().get(),
            denominator: NonZeroU64::MIN,
        }
    }

    /// Whether [`Self::save_user`] can encode at this cut. A native session
    /// saves only at the end of a complete field.
    fn slot_ready(&self) -> bool {
        true
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        None
    }

    /// Replace the session's enabled cheat patches, reporting which
    /// patch kinds the session can apply.
    fn set_cheats(&mut self, _patches: top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support::NONE
    }

    /// The cheat patches that apply. `None` for a session that keeps its cheats
    /// in another form or has none.
    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        None
    }

    /// The cheats that apply, in the notation of the active-entry list. A
    /// session that cannot name them gives none; its report then raises the
    /// class.
    fn cheat_texts(&self) -> Vec<String> {
        self.enabled_cheats()
            .into_iter()
            .flat_map(top_cheats::Patches::patches)
            .map(|patch| patch.to_string())
            .collect()
    }

    /// Replace the enabled GBA cheat list. An empty list removes every code.
    ///
    /// # Errors
    /// Refuses a list the cartridge does not take and a session whose
    /// inputs are claimed.
    fn set_gba_cheats(
        &mut self,
        _program: &top_cheats::gba::Program,
    ) -> Result<(), top_host_api::DebugError> {
        Err(top_host_api::DebugError::Unsupported)
    }

    /// Queue card strips on the cartridge reader at the current cut.
    ///
    /// Every clock of the machine, for the player (ADR-0069 §8).
    fn clock_readings(&self) -> Vec<ClockReading> {
        Vec::new()
    }

    /// # Errors
    /// Refuses a machine without a reader, a full queue and a session whose
    /// inputs are claimed.
    fn swipe_gba_cards(
        &mut self,
        _cards: &[top_session::gba::cards::Swipe],
    ) -> Result<(), top_host_api::DebugError> {
        Err(top_host_api::DebugError::Unsupported)
    }

    /// # Errors
    /// The session may not support palette edits.
    fn edit_palette(
        &mut self,
        edit: top_session::PaletteEdit,
    ) -> Result<(), top_host_api::DebugError> {
        self.presenter_session()
            .ok_or(top_host_api::DebugError::Unsupported)?
            .edit_palette(edit)
    }

    /// # Errors
    /// The session may not have an integrity gate.
    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        self.presenter_session()
            .ok_or(top_host_api::DebugError::Unsupported)?
            .set_integrity_mode(enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        self.presenter_session().map_or((false, false), |native| {
            (native.integrity_mode(), native.outside_writes() != 0)
        })
    }

    fn port_two_device(&self) -> Option<u32> {
        None
    }

    fn port_one_device(&self) -> Option<u32> {
        None
    }

    /// The Atari 2600 console switches at the current cut.
    fn console_switches(&self) -> Option<top_session::ConsoleSwitches> {
        None
    }

    /// The Atari 7800 console switches and picture origin at the current cut.
    fn a7800_observed(&self) -> Option<crate::input::A7800Observed> {
        None
    }

    /// An Atari XEGS's keyboard peripheral and console keys at the present cut.
    fn a8_observed(&self) -> Option<crate::input::A8Observed> {
        None
    }

    /// The cassette deck, while a Supercharger is running.
    fn tape(&self) -> Option<top_host_api::TapeStatus> {
        None
    }

    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        None
    }

    fn active_lines(&self) -> Option<u32> {
        None
    }

    /// # Errors
    /// Returns a session error if it cannot encode a user save.
    fn save_user(&mut self, _label: &str) -> Result<Vec<u8>, StateError> {
        save_file(self.core())
    }

    /// # Errors
    /// Returns a session error if it cannot load a user save.
    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        guarded_load(self.core(), StateContext::File, StateSource::Bytes(bytes))
    }

    /// # Errors
    /// Returns a session error if the user load cannot be undone.
    fn undo_user_load(&mut self) -> Result<(), StateError> {
        Err(StateError::Unsupported)
    }

    /// An owned, confirmed save-RAM image and the ID to acknowledge.
    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn snes_rtc_write(&mut self, _force: bool) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_snes_rtc(&mut self, _id: u64, _ack: WriteAck) {}

    /// The cartridge clock record of a GBA board, written only at a commit.
    fn gba_rtc_write(&mut self, _force: bool) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_gba_rtc(&mut self, _id: u64, _ack: WriteAck) {}

    fn lynx_nvram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_lynx_nvram(&mut self, _id: u64, _ack: WriteAck) {}

    fn lynx_link_save_paths(
        &self,
    ) -> Vec<(top_session::LynxSeat, top_session::LynxSaveStore, PathBuf)> {
        Vec::new()
    }

    fn lynx_link_save_write(
        &mut self,
        _seat: top_session::LynxSeat,
        _store: top_session::LynxSaveStore,
    ) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_lynx_link_save(
        &mut self,
        _seat: top_session::LynxSeat,
        _store: top_session::LynxSaveStore,
        _id: u64,
        _ack: WriteAck,
    ) {
    }

    fn pcb_battery_pending(&self) -> bool {
        false
    }

    fn pcb_battery_write(&mut self) -> Option<top_session::PcbBatteryWrite> {
        None
    }

    fn acknowledge_pcb_battery(&mut self, _id: u64, _ack: WriteAck) {}

    fn acknowledge_save_ram(&mut self, _id: u64, _ack: WriteAck) {}

    fn pcfx_backup_write(
        &mut self,
        _store: top_core::pcfx::PcfxSaveStore,
    ) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_pcfx_backup(
        &mut self,
        _store: top_core::pcfx::PcfxSaveStore,
        _id: u64,
        _ack: WriteAck,
    ) {
    }

    fn detach_pcfx_backup(&mut self, _store: top_core::pcfx::PcfxSaveStore) {}

    fn detach_save_card(&mut self) {}

    fn pce_session(&mut self) -> Option<&mut top_session::PceSession> {
        None
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        None
    }

    /// What draws the frames of a session that asked for the renderer of the
    /// host: once after the start, and once more if the renderer stops.
    fn take_renderer_news(&mut self) -> Option<top_session::dc::DrawnBy> {
        None
    }

    /// The declared save media (ADR-0070 §2.10). A family with a list answers
    /// here, and has none of the methods for single stores.
    fn saves(&mut self) -> Option<&mut top_session::save_set::SaveSet> {
        None
    }

    /// The files of [`Self::saves`]. The driver takes them once, after the
    /// start. `None` for a session without a folder of saves and a sealed one.
    fn take_save_store(&mut self) -> Option<crate::save_media::SaveStore> {
        None
    }

    /// The clock part that goes beside the memory of a medium, for the host's
    /// time in seconds since 1970. `None` leaves the file as it is (ADR-0070
    /// C3).
    fn save_clock(&mut self, _id: top_host_api::SaveId, _utc: u64) -> Option<Vec<u8>> {
        None
    }

    /// The clock part for a specific confirmed
    /// [`SaveOffer::revision`](top_session::save_set::SaveOffer::revision) and
    /// paired [`SaveOffer::sidecar`](top_session::save_set::SaveOffer::sidecar),
    /// for the host's time in seconds since 1970. `None` leaves the clock file
    /// as it is (ADR-0070 C3).
    ///
    /// Families whose clock or sidecar file accompanies a
    /// [`SaveSet`](top_session::save_set::SaveSet) medium should override this
    /// so retried writes and pre-load flushes after a foreign detach encode the
    /// exact confirmed snapshot of `revision` (paired with `sidecar`) rather
    /// than the live machine state.
    ///
    /// The default delegates to [`Self::save_clock`] only while the medium is
    /// still attached and `revision` matches its current target revision; stale
    /// retries and pre-load flushes after a foreign detach return `None` rather
    /// than pairing newer or foreign clock data with older RAM.
    fn save_clock_revision(
        &mut self,
        id: top_host_api::SaveId,
        revision: u64,
        _sidecar: &[u8],
        utc: u64,
    ) -> Option<Vec<u8>> {
        let live = self
            .saves()
            .is_some_and(|set| set.detached(id).is_none() && set.revision(id) == Some(revision));
        if live { self.save_clock(id, utc) } else { None }
    }

    /// The clock part for any medium key, including an ejected unit flushing
    /// under [`SaveKey::Unit`](top_session::save_set::SaveKey::Unit) after
    /// leaving its socket (ADR-0070 U10).
    ///
    /// The default resolves [`SaveKey::Place`](top_session::save_set::SaveKey::Place)
    /// directly and [`SaveKey::Unit`](top_session::save_set::SaveKey::Unit) via
    /// its current socket.
    fn save_clock_key(&mut self, key: top_session::save_set::SaveKey, utc: u64) -> Option<Vec<u8>> {
        let id = match key {
            top_session::save_set::SaveKey::Place(id) => id,
            top_session::save_set::SaveKey::Unit(tag) => self.saves()?.socket_of(tag)?,
        };
        self.save_clock(id, utc)
    }

    /// The clock part for a specific confirmed revision of `key`, including an
    /// ejected or retrying unit under
    /// [`SaveKey::Unit`](top_session::save_set::SaveKey::Unit).
    ///
    /// The default resolves `key` to its current socket and delegates to
    /// [`Self::save_clock_revision`].
    fn save_clock_key_revision(
        &mut self,
        key: top_session::save_set::SaveKey,
        revision: u64,
        sidecar: &[u8],
        utc: u64,
    ) -> Option<Vec<u8>> {
        let id = match key {
            top_session::save_set::SaveKey::Place(id) => id,
            top_session::save_set::SaveKey::Unit(tag) => self.saves()?.socket_of(tag)?,
        };
        self.save_clock_revision(id, revision, sidecar, utc)
    }

    /// Resolves an opened unit's files into a deterministic shelf image and
    /// `HostEventKind::Insert::away` seconds (ADR-0070 U8 and U10).
    ///
    /// The default keeps the memory image alone with `away = 0`, preserving
    /// byte-identical behaviour for non-clocked units.
    ///
    /// # Errors
    /// Refuses an unreadable or invalid clock sidecar.
    fn prepare_unit(
        &mut self,
        unit: &crate::save_units::Unit,
        found: &crate::save_media::Attached,
        _utc: u64,
    ) -> io::Result<PreparedUnit> {
        let key = top_session::save_set::SaveKey::Unit(unit.tag);
        let image = found
            .memory
            .clone()
            .or_else(|| {
                self.saves()
                    .and_then(|set| set.image(key))
                    .map(<[u8]>::to_vec)
            })
            .unwrap_or_else(|| unit.first.clone());
        Ok(PreparedUnit { image, away: 0 })
    }

    /// Called after [`SaveMedia`](crate::save_media::SaveMedia) forgets an
    /// ejected unit whose files are closed and unlocked, so the session can
    /// drop retired unit clock state.
    fn save_unit_forgotten(&mut self, _unit: top_session::save_set::UnitTag) {}

    /// Called after the player re-attaches a detached medium with *Keep these
    /// saves* (ADR-0070 T5), giving the session the new [`SaveSet`](top_session::save_set::SaveSet)
    /// `revision` so it can snapshot the live clock or sidecar state for that
    /// revision.
    fn save_kept(&mut self, _id: top_host_api::SaveId, _revision: u64) {}

    fn neogeo_status(&self) -> Option<crate::NeoGeoStatus> {
        None
    }

    /// Perform a Neo Geo cabinet switch or memory-card action.
    ///
    /// # Errors
    /// Returns [`crate::CommandError`] for unsupported systems or invalid state.
    fn neogeo_cabinet(
        &mut self,
        _action: crate::NeoGeoCabinetAction,
    ) -> Result<crate::Reply, crate::CommandError> {
        Err(crate::CommandError::Input(
            top_host_api::EventError::Unsupported,
        ))
    }

    /// Hand a console profile's queued writes to its store and take the
    /// answers back. Called every pass of the core loop; it never blocks.
    fn poll_durable(&mut self) {}

    /// The guest powered the console off, or a close ran out of time. Reported
    /// once, after the last confirmed images are durable.
    fn console_off(&mut self) -> Option<crate::ConsoleOff> {
        None
    }

    /// Wait until every image a console with its own profile has confirmed is
    /// durable, as a hold for a game switch needs. The game keeps running.
    ///
    /// # Errors
    /// Reports a store that could not take the images.
    fn commit_durable(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Bring a console with its own profile down before the runtime closes
    /// and wait for its confirmed images. Quitting always passes here.
    ///
    /// # Errors
    /// Reports a store that could not take the final images.
    fn finish_console(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Raw regional internal backup RAM, when this composition has a CD unit.
    fn export_cd_bram(&self) -> Option<&[u8]> {
        None
    }

    /// Raw PC-FX external backup card, when one is fitted.
    fn export_pcfx_card(&self) -> Option<&[u8]> {
        None
    }

    /// # Errors
    /// Refuses unsupported compositions or a wrong-length image.
    fn import_cd_bram(&mut self, _bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        Err(top_host_api::DebugError::Unsupported)
    }

    fn a7800_eeprom_write(&mut self) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_a7800_eeprom(&mut self, _id: u64, _ack: WriteAck) {}
    fn a7800_hsc_write(&mut self) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_a7800_hsc(&mut self, _id: u64, _ack: WriteAck) {}

    fn cd_bram_write(&mut self) -> Option<(u64, Vec<u8>, bool)> {
        None
    }

    fn acknowledge_cd_bram(&mut self, _id: u64, _ack: WriteAck) {}

    fn xband_game_write(&mut self) -> Option<(u64, Vec<u8>)> {
        None
    }

    fn acknowledge_xband_game(&mut self, _id: u64, _ack: WriteAck) {}

    fn linked_save_path(&self, _seat: GgSeat) -> Option<&Path> {
        None
    }

    fn save_ram_write_at(&mut self, seat: GgSeat) -> Option<(u64, Vec<u8>)> {
        match seat {
            GgSeat::A => self.save_ram_write(),
            GgSeat::B => None,
        }
    }

    /// The session ends or commits: queue a cartridge clock that only ticked
    /// since the last write of its battery file (ADR-0069 K4).
    fn save_clock_at(&mut self, _seat: GgSeat) {}

    fn acknowledge_save_ram_at(&mut self, seat: GgSeat, id: u64, ack: WriteAck) {
        if seat == GgSeat::A {
            self.acknowledge_save_ram(id, ack);
        }
    }
}

impl RuntimeSession for top_session::SnesSession {
    fn clock_readings(&self) -> Vec<ClockReading> {
        self.clock_reading().into_iter().collect()
    }

    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        self.gun_geometry()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::SnesSession::set_cheats(self, patches)
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::SnesSession::set_profiling(self, hooks);
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.replay_identity().behaviour_epoch)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn ticks_per_second_ratio(&self) -> top_host_api::Ratio {
        self.ticks_per_second_ratio()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::SnesSession::set_integrity_mode(self, enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    /// The runtime doubles the lines of a field, so an interlaced picture
    /// scales by the same line count as a progressive one.
    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.load_named_slot(bytes).map_err(GuardError::Load)
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.undo_load()
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        if self.has_xband() {
            let write = self.xband_save_write()?.clone();
            Some(save_image(&write, self.persisted_xband_save()?))
        } else if self.has_sgb() {
            self.set_sgb_save_epoch(crate::launch::gb::now_unix_seconds());
            let write = self.take_sgb_save_write()?;
            Some((write.id(), write.into_bytes()))
        } else {
            let write = self.save_write()?.clone();
            Some(save_image(&write, self.persisted_save()))
        }
    }

    fn save_clock_at(&mut self, _seat: GgSeat) {
        if self.has_sgb() {
            self.set_sgb_save_epoch(crate::launch::gb::now_unix_seconds());
            self.save_sgb_clock();
        }
    }

    fn snes_rtc_write(&mut self, force: bool) -> Option<(u64, Vec<u8>)> {
        let write = self.rtc_write(crate::snes::rtc_host_epoch(), force)?;
        Some((
            write.generation,
            crate::snes::rtc_image(write.record, write.stamp),
        ))
    }

    fn acknowledge_snes_rtc(&mut self, generation: u64, ack: WriteAck) {
        if ack == WriteAck::Complete {
            self.confirm_rtc_flushed(generation);
        }
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        if self.has_xband() {
            self.acknowledge_xband_save(id, ack);
        } else if self.has_sgb() {
            let _ = self.acknowledge_sgb_save(id, ack);
        } else {
            self.acknowledge_save(id, ack);
        }
    }

    fn xband_game_write(&mut self) -> Option<(u64, Vec<u8>)> {
        if !self.has_xband() {
            return None;
        }
        let write = self.save_write()?.clone();
        Some(save_image(&write, self.persisted_save()))
    }

    fn acknowledge_xband_game(&mut self, id: u64, ack: WriteAck) {
        if self.has_xband() {
            self.acknowledge_save(id, ack);
        }
    }
}

/// The answer to a player's save: `file`, which `save_user` just gave, if it can
/// be listed as a slot, and otherwise `file` in an envelope that can. Whoever
/// loads the answer takes the file out again with [`top_session::slot_file`].
pub(crate) fn listable(
    session: &mut dyn RuntimeSession,
    label: &str,
    file: Vec<u8>,
) -> Result<Vec<u8>, StateError> {
    listable_with_thumb(session, label, file, None)
}

/// [`listable`], using a loaded slot's RGB8 thumbnail when the session has no
/// picture of its own yet (for example, right after loading a slot).
pub(crate) fn listable_with_thumb(
    session: &mut dyn RuntimeSession,
    label: &str,
    file: Vec<u8>,
    fallback_rgb: Option<&[u8]>,
) -> Result<Vec<u8>, StateError> {
    if inspect_slot(&file, &mut Directory::new(128)).is_ok() {
        return Ok(file);
    }
    let field = pictured_field(session);
    let content = content_digest(session.manifest_consoles().as_deref().unwrap_or_default());
    let pixels = match session.restored_picture() {
        Some(picture) => return wrap_slot(field, content, label, Some(picture), &file),
        None => fallback_rgb.and_then(thumb_xrgb),
    };
    let picture = pixels.as_deref().and_then(|pixels| {
        let (width, height) = top_session::SlotInfo::THUMBNAIL_SIZE;
        let width = u32::try_from(width).ok()?;
        let height = u32::try_from(height).ok()?;
        Some(top_host_api::FrameRef {
            pixels,
            width,
            height,
            pitch: width * 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 1,
                denominator: NonZeroU64::MIN,
            },
            field: None,
        })
    });
    wrap_slot(field, content, label, picture, &file)
}

/// Expand a `96 * 72 * 3` RGB8 slot thumbnail into tightly packed XRGB8888 so
/// [`wrap_slot`] samples each pixel back unchanged.
fn thumb_xrgb(rgb: &[u8]) -> Option<Vec<u8>> {
    let (width, height) = top_session::SlotInfo::THUMBNAIL_SIZE;
    if rgb.len() != width * height * 3 {
        return None;
    }
    let mut pixels = Vec::with_capacity(width * height * 4);
    for chunk in rgb.chunks_exact(3) {
        pixels.extend_from_slice(
            &u32::from_be_bytes([0, chunk[0], chunk[1], chunk[2]]).to_ne_bytes(),
        );
    }
    Some(pixels)
}

/// The number of the field that ended at the cut, by the machine's own clock. A
/// session's own count may start again after a load. It counts fields of the
/// nominal length.
fn pictured_field(session: &mut dyn RuntimeSession) -> u64 {
    let (fields, ticks) = (
        session.core().av_info().fps,
        session.ticks_per_second_ratio(),
    );
    let ended = || {
        let above = u128::from(session.cut().edge)
            .checked_mul(fields.numerator.into())?
            .checked_mul(ticks.denominator.get().into())?;
        let below = u128::from(fields.denominator.get()) * u128::from(ticks.numerator);
        u64::try_from((above + below / 2).checked_div(below)?).ok()
    };
    ended().unwrap_or(0).saturating_sub(1)
}

/// The digest of the only medium, or one of all of them in order. Zeros if the
/// session names none. A battery is not part of it.
fn content_digest(consoles: &[Console]) -> [u8; 32] {
    let digests: Vec<_> = consoles
        .iter()
        .flat_map(|console| &console.media)
        .map(|medium| medium.digest)
        .collect();
    match digests[..] {
        [] => [0; 32],
        [only] => only,
        _ => Sha256::digest(digests.concat()).into(),
    }
}

/// The user state of a session at a field boundary.
///
/// It is for the host's own use and never listed, so here and in [`restore`] it
/// has no envelope ([`listable`]).
pub(crate) fn checkpoint(session: &mut dyn RuntimeSession) -> Result<Vec<u8>, StateError> {
    // A user save holds a picture. A machine that has run no field since
    // power-on or since a load has none.
    if session.slot_ready() {
        session.save_user("")
    } else {
        save_file(session.core())
    }
}

/// Load what [`checkpoint`] gave.
pub(crate) fn restore(session: &mut dyn RuntimeSession, image: &[u8]) -> Result<(), GuardError> {
    let result = session.load_user(image);
    // Some sessions want the label and picture that `checkpoint` had to leave
    // out. A refused load has changed nothing.
    if matches!(result, Err(GuardError::Load(StateError::Invalid)))
        && inspect_slot(image, &mut Directory::new(128)).is_err()
    {
        let source = StateSource::Bytes(image);
        return guarded_load(session.core(), StateContext::File, source);
    }
    result
}

/// The core's File state, without the label and picture of a user save.
pub(crate) fn save_file(core: &mut dyn CoreSession) -> Result<Vec<u8>, StateError> {
    let mut bytes = StateBytes(Vec::new());
    let token = core.save_state(StateContext::File, &mut bytes)?;
    if token != StateToken::Unmanaged {
        core.release_state(token);
        return Err(StateError::Unsupported);
    }
    Ok(bytes.0)
}

pub(crate) struct StateBytes(pub(crate) Vec<u8>);

impl StateSink for StateBytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

impl RuntimeSession for DebugSession {
    fn content_id(&self) -> Option<top_content::ContentId> {
        crate::launch::tower::pass_through(self)
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::NativeSession::<top_core::Md>::set_cheats(self, patches)
    }

    fn diagnostic_machine(&mut self) -> Option<&mut dyn top_core::DiagnosticMachine> {
        Some(self)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        DebugSession::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(ReplayLaw {
            core: "md".into(),
            profile: "exact".into(),
            epoch: self.behaviour_epoch(),
            schema: self.schema_digest(),
            field_cut: 0,
        })
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        md::console(self).map(|console| vec![console])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn xband_game_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.xband_game_save_write()?.clone();
        Some(save_image(&write, self.persisted_xband_game_save()?))
    }

    fn acknowledge_xband_game(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_xband_game_save(id, ack);
    }

    fn video_accuracy_label(&self) -> Option<&'static str> {
        DebugSession::video_accuracy_label(self)
    }

    fn presenter_session(&mut self) -> Option<&mut DebugSession> {
        Some(self)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut top_session::EffectJournal,
        index: u64,
        control: top_host_api::RunControl,
        out: &mut top_host_api::FrameOutputs<'_, 'frame>,
    ) -> top_host_api::RunOutcome {
        self.run_native_field(self.run_ahead_depth(), journal, index, control, out)
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        self.pause_handle().ok()
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(u32::from(self.active_video_lines()))
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.load_slot(bytes).map(|_| ()).map_err(GuardError::Load)
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.undo_load()
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.save_write()?.clone();
        Some(save_image(&write, self.persisted_save()))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }
}

impl<const PEER: bool> RuntimeSession
    for top_session::NativeSession<top_core::S32xProfile<false, true, PEER>>
{
    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        if self.caps().probe { Some(self) } else { None }
    }

    fn diagnostic_machine(&mut self) -> Option<&mut dyn top_core::DiagnosticMachine> {
        Some(self)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::NativeSession::<top_core::S32xProfile<false, true, PEER>>::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        x32::replay_law(self)
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        x32::console(self).map(|console| vec![console])
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }
    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::NativeSession::<top_core::S32xProfile<false, true, PEER>>::set_cheats(
            self, patches,
        )
    }
    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::NativeSession::<top_core::S32xProfile<false, true, PEER>>::set_profiling(
            self, hooks,
        );
    }

    fn native_capture(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        self.native_composite()
    }
    fn fired_hypotheses(&mut self) -> u32 {
        self.reported_adapter_hacks()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::NativeSession::<top_core::S32xProfile<false, true, PEER>>::set_integrity_mode(
            self, enabled,
        )
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }
    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.picture()
    }
    fn video_view_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        top_session::NativeSession::<top_core::S32xProfile<false, true, PEER>>::video_view_picture(
            self,
        )
    }
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        if self.has_accelerator() {
            None
        } else {
            Some(self)
        }
    }
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn cut(&self) -> top_host_api::Time {
        self.cut()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(u32::from(self.active_video_lines()))
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), top_session::GuardError> {
        self.load_slot(bytes)
            .map(|_| ())
            .map_err(top_session::GuardError::Load)
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.undo_load()
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.save_write()?.clone();
        Some(save_image(&write, self.persisted_save()))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }
}

impl RuntimeSession for top_session::SmsSession {
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        top_session::SmsSession::restored_picture(self)
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::SmsSession::set_cheats(self, patches)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::SmsSession::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(sms::replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        sms::console(self).map(|console| vec![console])
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }
    fn audio_family(&self) -> crate::AudioFamily {
        crate::AudioFamily::Sega8Bit
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn fired_hypotheses(&mut self) -> u32 {
        top_session::SmsSession::fired_video_hacks(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.load_named_slot(bytes).map_err(GuardError::Load)
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        top_session::SmsSession::pause_handle(self).ok()
    }

    fn edit_palette(
        &mut self,
        edit: top_session::PaletteEdit,
    ) -> Result<(), top_host_api::DebugError> {
        self.edit_palette(edit)
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        self.set_integrity_mode(enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.port_device(1)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.port_device(0)
    }

    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        self.gun_geometry()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.save_write()?.clone();
        Some(save_image(&write, self.persisted_save()))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }
}

impl RuntimeSession for top_session::A2600Session {
    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::A2600Session::set_cheats(self, patches)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        A2600Session::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(a2600::replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![a2600::console(self)])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        let (ticks, tolerance) = A2600Session::fixed_vsync_field(self);
        Some(FixedVsyncField { ticks, tolerance })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let info = self.take_last_field()?;
        Some(FieldCadence {
            ticks: info.end.edge.saturating_sub(info.start.edge),
            aligned: info.aligned,
        })
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.ticks_per_second()).expect("a console clock")
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn console_switches(&self) -> Option<top_session::ConsoleSwitches> {
        Some(A2600Session::console_switches(self))
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        A2600Session::pause_handle(self).ok()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        A2600Session::set_integrity_mode(self, enabled)
    }

    /// The debugger's gate is the integrity claim. An admitted edit or freeze counts
    /// as an outside write.
    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.active_integrity_claim().is_some(),
            self.outside_writes() != 0,
        )
    }

    fn tape(&self) -> Option<top_host_api::TapeStatus> {
        top_host_api::MediaControl::tape(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.save_write()?.clone();
        let image = self.persisted_eeprom()?;
        Some(save_image(&write, image))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.take_eeprom_notice()
    }
}

impl RuntimeRewind for top_session::A2600Session {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }
    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        A2600Session::configure_rewind(self, bytes, fields)
    }
    fn disable_rewind(&mut self) {
        A2600Session::disable_rewind(self);
    }
    fn rewind_available(&self) -> usize {
        A2600Session::rewind_available(self)
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        A2600Session::rewind_storage(self)
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        A2600Session::capture_rewind(self)
    }
    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        A2600Session::accept_rewind(self, result)
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        A2600Session::rewind(self, fields)
    }
}

/// The presented window of a 7800 picture, from the live crop option.
fn a7800_window(session: &top_session::A7800Session) -> (usize, usize, usize, usize) {
    session.presentation_window()
}

impl RuntimeSession for top_session::A7800Session {
    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::A7800Session::set_cheats(self, &patches)
    }

    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(self)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }
    fn cut(&self) -> Time {
        self.cut()
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.ticks_per_second()).expect("Atari 7800 clock")
    }
    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::A7800Session::state_hash(self)
    }
    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(a7800::replay_law(self))
    }
    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        self.manifest_data().map(|data| vec![a7800::console(&data)])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }
    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        (!self.tia_regime()).then(|| FixedVsyncField {
            ticks: self.nominal_maria_field_ticks(),
            tolerance: 0,
        })
    }
    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let info = self.take_last_field()?;
        Some(FieldCadence {
            ticks: info.end.edge - info.start.edge,
            aligned: info.aligned,
        })
    }
    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(top_session::A7800Session::pause_handle(self))
    }
    fn a7800_observed(&self) -> Option<crate::input::A7800Observed> {
        let (_, top, _, _) = a7800_window(self);
        Some(crate::input::A7800Observed {
            console: top_session::A7800Session::console_switches(self),
            picture_top: u16::try_from(top).unwrap_or_default(),
        })
    }
    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let gun = Some(crate::input::A7800_LIGHT_GUN);
        if self.port_one_device() != gun && self.port_two_device() != gun {
            return None;
        }
        let (x, _, width, height) = a7800_window(self);
        // MARIA's 320 active dots start at dot 134 and are 160 gun columns.
        let active_x = if self.tia_regime() {
            0
        } else {
            134_usize.saturating_sub(x)
        };
        let size = |value: usize| u32::try_from(value).unwrap_or_default();
        Some(top_host_api::GunGeometry {
            source: [size(width), size(height)],
            active: [size(active_x), 0, size(width.min(320)), size(height)],
            beam: [160, u16::try_from(height).unwrap_or_default()],
        })
    }
    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }
    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }
    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::A7800Session::set_integrity_mode(self, enabled)
    }
    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.active_integrity_claim().is_some(),
            self.outside_writes() != 0,
        )
    }
    fn a7800_hsc_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let (write, base) = self.hsc_write()?;
        Some(save_image(write, base))
    }
    fn acknowledge_a7800_hsc(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_hsc(id, ack);
    }
    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let (write, base) = self.battery_write()?;
        Some(save_image(write, base))
    }
    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_battery(id, ack);
    }
    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        top_session::A7800Session::take_save_notice(self)
    }

    fn a7800_eeprom_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let (write, base) = self.eeprom_write()?;
        Some(save_image(write, base))
    }
    fn acknowledge_a7800_eeprom(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_eeprom(id, ack);
    }
}

impl RuntimeRewind for top_session::A7800Session {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }
    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.configure_rewind(bytes, fields)
    }
    fn disable_rewind(&mut self) {
        self.disable_rewind();
    }
    fn rewind_available(&self) -> usize {
        self.rewind_available()
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind_storage()
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        self.capture_rewind()
    }
    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        self.accept_rewind(result)
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.rewind(fields)
    }
}

pub(crate) fn save_image(write: &top_session::SaveWrite, persisted: &[u8]) -> (u64, Vec<u8>) {
    let mut image = persisted.to_vec();
    for page in write.pages() {
        image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
    }
    (write.id(), image)
}

impl RuntimeSession for top_session::NgcdSession {
    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(self)
    }

    fn diagnostic_machine(&mut self) -> Option<&mut dyn top_core::DiagnosticMachine> {
        Some(self)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.replay_identity().behaviour_epoch)
    }
    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::NgcdSession::set_profiling(self, hooks);
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        use top_host_api::MediaControl;
        crate::CdTrayStatus::new(self.ejected(), self.image_count(), self.image_index())
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn cut(&self) -> Time {
        self.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn video_accuracy_label(&self) -> Option<&'static str> {
        Some("Neo Geo CD RGB (placeholder)")
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::NgcdSession::set_integrity_mode(self, enabled)
    }

    /// The debugger's D10 gate is the integrity claim. Mutation is not wired,
    /// so the session reports no outside writes.
    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), false)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn fired_hypotheses(&mut self) -> u32 {
        top_session::NgcdSession::fired_hypotheses(self)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.load_named_slot(bytes).map_err(GuardError::Load)
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.save_write()?.clone();
        Some(save_image(&write, self.persisted_save()))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }

    fn detach_save_card(&mut self) {
        self.detach_card();
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.take_card_notice()
    }
}

impl RuntimeSession for NeoGeoDesktop {
    fn clock_readings(&self) -> Vec<ClockReading> {
        self.session.clock_reading().into_iter().collect()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.session.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        // `RuntimeSession::set_cheats` is infallible; map gate refusals to `NONE`.
        top_session::NeoGeoSession::set_cheats(&mut self.session, patches)
            .unwrap_or(top_cheats::Support::NONE)
    }

    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(&mut self.session)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.replay_identity().behaviour_epoch)
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::NeoGeoSession::set_profiling(&mut self.session, hooks);
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn video_accuracy_label(&self) -> Option<&'static str> {
        Some("Neo Geo RGB (placeholder)")
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::NeoGeoSession::set_integrity_mode(&mut self.session, enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.session.integrity_mode(), false)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.session.digests()
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 1)
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.session.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.session
            .load_named_slot(bytes)
            .map_err(GuardError::Load)
    }

    fn detach_save_card(&mut self) {
        self.session.detach_saves();
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.session
            .take_save_notice()
            .or_else(|| self.take_notice())
    }

    fn poll_durable(&mut self) {
        self.pump();
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        self.flush()
    }

    fn finish_console(&mut self) -> io::Result<()> {
        self.close()
    }

    fn neogeo_status(&self) -> Option<crate::NeoGeoStatus> {
        let displays = self.session.slot_displays();
        let slot_count = self.session.slot_count();
        Some(crate::NeoGeoStatus {
            is_mvs: self.session.board() == top_session::NeoGeoBoard::Mvs,
            has_card_slot: self.session.has_card_slot(),
            card_inserted: self.session.card_inserted(),
            card_write_protected: self.session.card_write_protected(),
            saves_detached: self.session.saves_detached(),
            dips: self.session.current_dips(),
            active_card_id: self
                .session
                .saves()
                .and_then(top_session::NeoGeoSaves::active_card)
                .map(|id| id.0),
            active_cabinet_id: self
                .session
                .saves()
                .and_then(top_session::NeoGeoSaves::cabinet_id)
                .map(|id| id.0),
            active_slot: displays.active_slot(),
            slot_count,
            led1: displays.led1(),
            led2: displays.led2(),
            marquee_lamp: displays.marquee_lamp(slot_count),
        })
    }

    #[allow(clippy::too_many_lines)] // Keep cabinet command outcomes with their respective actions.
    fn neogeo_cabinet(
        &mut self,
        action: crate::NeoGeoCabinetAction,
    ) -> Result<crate::Reply, crate::CommandError> {
        use crate::{CommandError, NeoGeoCabinetAction, Reply};
        use top_session::NeoGeoInput;
        let at = self.session.cut();
        let field = self.session.field_ticks();
        let release_at = top_host_api::Time {
            domain: at.domain,
            edge: at.edge.saturating_add(field.saturating_mul(2)),
        };
        match action {
            NeoGeoCabinetAction::Coin1 => {
                self.session
                    .submit_input(at, NeoGeoInput::Coins(0x01))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::Coins(0x00))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::Coin2 => {
                self.session
                    .submit_input(at, NeoGeoInput::Coins(0x02))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::Coins(0x00))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::Coin3 => {
                self.session
                    .submit_input(at, NeoGeoInput::Coins(0x04))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::Coins(0x00))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::Coin4 => {
                self.session
                    .submit_input(at, NeoGeoInput::Coins(0x08))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::Coins(0x00))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::NextGame => {
                // S-NG-MVS slots: status B bit 1 (0x02) = next game button.
                self.session
                    .submit_input(at, NeoGeoInput::StartSelect(0x02))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::StartSelect(0x00))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::PrevGame => {
                // S-NG-MVS slots: status B bit 3 (0x08) = previous game button.
                self.session
                    .submit_input(at, NeoGeoInput::StartSelect(0x08))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::StartSelect(0x00))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::Test => {
                self.session
                    .submit_input(at, NeoGeoInput::Test(true))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::Test(false))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::Service => {
                self.session
                    .submit_input(at, NeoGeoInput::Service(true))
                    .map_err(CommandError::Input)?;
                self.session
                    .submit_input(release_at, NeoGeoInput::Service(false))
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::SetLiveDip { bit, on } => {
                self.session
                    .set_live_dip_bit(bit, on)
                    .map_err(CommandError::Input)?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::InsertCard {
                id,
                sealed,
                expected_head,
                write_protected,
            } => {
                if !self.session.has_card_slot() {
                    return Err(CommandError::Input(top_host_api::EventError::Unsupported));
                }
                let card_id = top_session::neogeo_persist::CardId(id);
                let result = self
                    .session
                    .insert_card_at(
                        at,
                        card_id,
                        sealed.as_deref(),
                        expected_head,
                        write_protected,
                    )
                    .map_err(|_| CommandError::Input(top_host_api::EventError::Unsupported))?;
                result.map_err(|error| {
                    CommandError::Io(io::Error::other(format!(
                        "Could not insert card: {error:?}"
                    )))
                })?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::EjectCard => {
                if self.session.saves().is_some() {
                    let _ = self
                        .session
                        .eject_card(at)
                        .map_err(|_| CommandError::Input(top_host_api::EventError::Unsupported))?;
                } else {
                    self.session
                        .submit_input(at, NeoGeoInput::CardInserted(false))
                        .map_err(CommandError::Input)?;
                }
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::SetCardWriteProtect(wp) => {
                self.session
                    .set_card_write_protect(at, wp)
                    .map_err(|_| CommandError::Input(top_host_api::EventError::Unsupported))?;
                Ok(Reply::Done)
            }
            NeoGeoCabinetAction::ExportCard => {
                Ok(Reply::State(self.session.export_card().to_vec()))
            }
            NeoGeoCabinetAction::DetachSaves => {
                self.session.detach_saves();
                Ok(Reply::Done)
            }
        }
    }
}

/// The desktop's pair and the two independent paths for confirmed writes.
pub struct LinkedGgSession {
    pair: GgPairSession,
    saves: [Option<PathBuf>; 2],
}

impl LinkedGgSession {
    pub(crate) fn new(pair: GgPairSession, folder: &Path) -> Self {
        let saves = GgSeat::ALL.map(|seat| {
            pair.battery_save_filename(seat)
                .map(|name| folder.join(name))
        });
        Self { pair, saves }
    }

    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.pair.content_hash()
    }
}

impl RuntimeSession for LinkedGgSession {
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.pair)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.pair.retained_picture()
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.pair.session_identity().behaviour_epoch)
    }
    fn audio_family(&self) -> crate::AudioFamily {
        crate::AudioFamily::Sega8Bit
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.pair
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(&self.pair)
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        self.pair.set_integrity_mode(enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.pair.integrity_mode(), self.pair.outside_writes() != 0)
    }

    fn cut(&self) -> Time {
        self.pair.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.pair.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.pair.slot_ready()
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.pair.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.pair.load_named_slot(bytes).map_err(GuardError::Load)
    }

    fn gg_audio_focus(&self) -> Option<GgSeat> {
        Some(self.pair.audio_focus())
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.pair, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.pair, 1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.pair.av_info().height)
    }

    fn linked_save_path(&self, seat: GgSeat) -> Option<&Path> {
        self.saves[seat as usize].as_deref()
    }

    fn save_ram_write_at(&mut self, seat: GgSeat) -> Option<(u64, Vec<u8>)> {
        let write = self.pair.save_write(seat)?.clone();
        Some(save_image(&write, self.pair.persisted_save(seat)))
    }

    fn acknowledge_save_ram_at(&mut self, seat: GgSeat, id: u64, ack: WriteAck) {
        self.pair.acknowledge_save(seat, id, ack);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_md_reports_keyboard_on_port_one_for_runtime_admission() {
        let mut session = crate::tests::native(None);
        session
            .ports()
            .set_device(0, top_session::MD_SATURN_KEYBOARD)
            .unwrap();
        assert_eq!(
            session.port_one_device(),
            Some(top_session::MD_SATURN_KEYBOARD)
        );
        assert_eq!(session.ports().keyboard_capacity(0), 16);
    }

    #[test]
    fn pc_engine_cheats_are_refused_in_integrity_mode() {
        let mut rom = vec![0; 8192];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
        rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
        let mut session = top_session::PceSession::boot(
            top_core::pce::PceProfile::default(),
            &rom,
            std::num::NonZeroU64::MIN,
        )
        .unwrap();
        let session: &mut dyn RuntimeSession = &mut session;
        let codes = || {
            top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
                address: 0x2010,
                value: 5,
            }])
        };
        assert!(session.set_cheats(codes()).ram);
        session.set_integrity_mode(true).unwrap();
        assert_eq!(session.set_cheats(codes()), top_cheats::Support::NONE);
    }

    fn ram_code(address: u32) -> top_cheats::Patches {
        top_cheats::Patches::from_patches([top_cheats::Patch::RamByte { address, value: 5 }])
    }

    #[test]
    fn nes_cheats_reach_the_session_and_are_refused_in_integrity_mode() {
        // One 16 KiB bank that starts with a jump to itself.
        let mut rom = vec![0xea; 16 + 0x4000];
        rom[..16].fill(0);
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
        rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&0xc000u16.to_le_bytes());
        let boot = || {
            let id = std::num::NonZeroU64::MIN;
            top_session::NesSession::boot(top_core::nes::NesConfig::ntsc(), &rom, id).unwrap()
        };
        let mut session = boot();
        let runtime: &mut dyn RuntimeSession = &mut session;
        assert_eq!(
            runtime.set_cheats(ram_code(0x10)),
            top_cheats::Support::FULL
        );
        assert_eq!(session.cheats(), &ram_code(0x10));

        let mut session = boot();
        let runtime: &mut dyn RuntimeSession = &mut session;
        runtime.set_integrity_mode(true).unwrap();
        assert_eq!(
            runtime.set_cheats(ram_code(0x10)),
            top_cheats::Support::NONE
        );
        assert!(session.cheats().is_empty());
    }

    #[test]
    fn atari_2600_cheats_reach_the_session_and_are_refused_in_integrity_mode() {
        let mut rom = vec![0xea; 4096];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xf0]);
        rom[0xffc..0xffe].copy_from_slice(&0xf000u16.to_le_bytes());
        let mut session = top_session::A2600Session::new(
            top_session::A2600Settings::new(top_core::a2600::Config::default()),
            rom.into(),
            None,
            std::num::NonZeroU64::MIN,
        )
        .unwrap();
        let runtime: &mut dyn RuntimeSession = &mut session;
        let support = runtime.set_cheats(ram_code(0x80));
        assert!(support.ram && !support.rom);
        assert_eq!(session.cheats(), &ram_code(0x80));

        let runtime: &mut dyn RuntimeSession = &mut session;
        assert!(runtime.set_cheats(top_cheats::Patches::new()).ram);
        runtime.set_integrity_mode(true).unwrap();
        assert_eq!(
            runtime.set_cheats(ram_code(0x80)),
            top_cheats::Support::NONE
        );
        assert!(session.cheats().is_empty());
    }

    #[test]
    fn atari_7800_cheats_reach_the_session() {
        let mut session = top_session::A7800Session::dma_fixture(
            top_core::a7800::Config::default(),
            std::num::NonZeroU64::MIN,
        )
        .unwrap();
        let runtime: &mut dyn RuntimeSession = &mut session;
        let support = runtime.set_cheats(ram_code(0x1810));
        assert!(support.ram && !support.rom);
        assert_eq!(session.cheats(), &ram_code(0x1810));
    }
}

runtime_rewind!(
    top_session::GbSession,
    top_session::GbSession::integrity_mode
);

impl RuntimeSession for top_session::GbSession {
    fn clock_readings(&self) -> Vec<ClockReading> {
        self.clock_reading().into_iter().collect()
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::GbSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::GbSession::ticks_per_second()
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: 280_896,
            tolerance: 0,
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = top_session::GbSession::take_field_cadence(self)?;
        Some(FieldCadence { ticks, aligned })
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.set_patches(patches).is_ok() {
            top_cheats::Support::FULL
        } else {
            top_cheats::Support::NONE
        }
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.take_save_write()?;
        Some((write.id(), write.into_bytes()))
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        top_session::GbSession::take_save_notice(self)
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::GbSession::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(gb::replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![gb::console(self)?])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::GbSession::set_integrity_mode(self, enabled);
        Ok(())
    }
}

impl RuntimeSession for top_session::A5200Session {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::A5200Session::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::A5200Session::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::A5200Session::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(a5200::replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![a5200::console(self)])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.set_patches(patches).is_ok() {
            top_cheats::Support::FULL
        } else {
            top_cheats::Support::NONE
        }
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            self.enter_integrity_claim(top_session::IntegrityClaim::Hardcore, None)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.active_integrity_claim().is_some(), false)
    }
}

impl RuntimeRewind for top_session::A5200Session {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }

    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        fields != 0 && self.configure_rewind_within(bytes, fields).is_ok()
    }

    fn disable_rewind(&mut self) {
        // Turning rewind off is never refused.
        let _ = top_session::A5200Session::configure_rewind(self, 0);
    }

    fn rewind_available(&self) -> usize {
        top_session::A5200Session::rewind_available(self)
    }

    fn rewind_storage(&self) -> (usize, usize, bool) {
        let (cuts, bytes) = top_session::A5200Session::rewind_storage(self);
        (cuts, bytes, self.rewind_memory_limited())
    }

    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        top_session::A5200Session::capture_rewind(self)
    }

    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        top_session::A5200Session::accept_rewind(self, result)
    }

    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        top_session::A5200Session::rewind(self, fields)
    }
}

impl RuntimeSession for top_session::A8Session {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn a8_observed(&self) -> Option<crate::input::A8Observed> {
        Some(crate::input::A8Observed {
            keyboard: self.keyboard_connected(),
            console: top_host_api::PortSet::device_state(self, top_host_api::DevicePath::CONSOLE)
                .unwrap_or_default()
                .actions,
            boot: self.boot_console_actions(),
        })
    }

    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let gun = Some(crate::input::A8_LIGHT_GUN);
        if self.port_one_device() != gun && self.port_two_device() != gun {
            return None;
        }
        self.gun_geometry()
    }

    fn cut(&self) -> Time {
        top_session::A8Session::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::A8Session::ticks_per_second(self)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn slot_ready(&self) -> bool {
        top_session::A8Session::slot_ready(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn native_capture(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.set_patches(patches).is_ok() {
            top_cheats::Support::FULL
        } else {
            top_cheats::Support::NONE
        }
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            self.enter_integrity_claim(top_session::IntegrityClaim::Hardcore)
                .map_err(|_| top_host_api::DebugError::Refused)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.active_integrity_claim().is_some(), false)
    }
}

impl RuntimeRewind for top_session::A8Session {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }

    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        fields != 0 && self.configure_rewind_within(bytes, fields).is_ok()
    }

    fn disable_rewind(&mut self) {
        let _ = top_session::A8Session::configure_rewind(self, 0);
    }

    fn rewind_available(&self) -> usize {
        top_session::A8Session::rewind_available(self)
    }

    fn rewind_storage(&self) -> (usize, usize, bool) {
        let (cuts, bytes) = top_session::A8Session::rewind_storage(self);
        (cuts, bytes, self.rewind_memory_limited())
    }

    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        top_session::A8Session::capture_rewind(self)
    }

    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        top_session::A8Session::accept_rewind(self, result)
    }

    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        top_session::A8Session::rewind(self, fields)
    }
}

impl RuntimeSession for top_session::LynxSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn cut(&self) -> Time {
        top_session::LynxSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::LynxSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::LynxSession::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(crate::launch::lynx::replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![crate::launch::lynx::console_row(
            self.manifest_data(),
            Vec::new(),
            None,
        )])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn slot_ready(&self) -> bool {
        top_session::LynxSession::slot_ready(self)
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(top_session::LynxSession::pause_handle(self))
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: self.fixed_field_ticks(),
            tolerance: 0,
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = top_session::LynxSession::take_field_cadence(self)?;
        Some(FieldCadence { ticks, aligned })
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.set_patches(patches).is_ok() {
            top_cheats::Support::FULL
        } else {
            top_cheats::Support::NONE
        }
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            self.enter_integrity_claim(top_session::IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.active_integrity_claim().is_some(),
            self.outside_writes() != 0,
        )
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let store = top_session::LynxSaveStore::Eeprom;
        let write = self.save_write(store)?.clone();
        Some(save_image(&write, self.persisted_save(store)))
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        top_session::LynxSession::take_save_notice(self)
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(top_session::LynxSaveStore::Eeprom, id, ack);
    }

    fn lynx_nvram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let store = top_session::LynxSaveStore::Nvram;
        let write = self.save_write(store)?.clone();
        Some(save_image(&write, self.persisted_save(store)))
    }

    fn acknowledge_lynx_nvram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(top_session::LynxSaveStore::Nvram, id, ack);
    }
}

impl RuntimeRewind for top_session::LynxSession {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }

    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        top_session::LynxSession::configure_rewind(self, bytes, fields)
    }

    fn disable_rewind(&mut self) {
        top_session::LynxSession::disable_rewind(self);
    }

    fn rewind_available(&self) -> usize {
        top_session::LynxSession::rewind_available(self)
    }

    fn rewind_storage(&self) -> (usize, usize, bool) {
        top_session::LynxSession::rewind_storage(self)
    }

    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        top_session::LynxSession::capture_rewind(self)
    }

    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        top_session::LynxSession::accept_rewind(self, result)
    }

    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        top_session::LynxSession::rewind(self, fields)
    }
}

impl RuntimeSession for top_session::ColecoSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::ColecoSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::ColecoSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::ColecoSession::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }
}

impl RuntimeSession for top_session::IntvSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::IntvSession::set_cheats(self, patches)
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }

    fn cut(&self) -> Time {
        top_session::IntvSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::IntvSession::ticks_per_second(self)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::IntvSession::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn saves(&mut self) -> Option<&mut top_session::save_set::SaveSet> {
        Some(top_session::IntvSession::saves(self))
    }
}

impl RuntimeSession for crate::launch::intv::Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.session.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        self.session.set_cheats(patches)
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(&self.session)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.session.integrity_mode(),
            self.session.outside_writes() != 0,
        )
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.session.digests()
    }

    fn saves(&mut self) -> Option<&mut top_session::save_set::SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<crate::save_media::SaveStore> {
        self.files.take()
    }
}

impl RuntimeSession for crate::launch::psx::Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.session.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        self.session.set_cheats(patches)
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(&self.session)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.session.integrity_mode(),
            self.session.outside_writes() != 0,
        )
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.session.ticks_per_second()).unwrap_or(NonZeroU64::MIN)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 1)
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        use top_host_api::MediaControl;
        let session = &mut self.session;
        crate::CdTrayStatus::new(
            session.ejected(),
            session.image_count(),
            session.image_index(),
        )
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.session.digests()
    }

    fn saves(&mut self) -> Option<&mut top_session::save_set::SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<crate::save_media::SaveStore> {
        self.files.take()
    }
}

impl RuntimeSession for top_session::DcSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::DcSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::DcSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::DcSession::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        use top_host_api::MediaControl;
        crate::CdTrayStatus::new(self.ejected(), self.image_count(), self.image_index())
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn take_renderer_news(&mut self) -> Option<top_session::dc::DrawnBy> {
        top_session::DcSession::take_renderer_news(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }
}

impl RuntimeSession for top_session::ChannelFSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::ChannelFSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::ChannelFSession::ticks_per_second(self)
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.set_patches(patches).is_ok() {
            top_cheats::Support {
                rom: false,
                ram: true,
            }
        } else {
            top_cheats::Support::NONE
        }
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(ReplayLaw {
            core: "channelf".into(),
            profile: "exact".into(),
            epoch: self.system().behaviour_epoch(),
            schema: self.system().state().schema_digest(),
            field_cut: 1,
        })
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![crate::launch::channelf::console(
            self.system().machine(),
        )])
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::ChannelFSession::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }
}

impl RuntimeSession for top_session::OdysseySession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::OdysseySession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::OdysseySession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::OdysseySession::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(odyssey::replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![odyssey::console(self.config())])
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }
}

impl RuntimeSession for crate::launch::vb::Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.session.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.session.set_patches(patches).is_ok() {
            top_cheats::Support {
                rom: false,
                ram: true,
            }
        } else {
            top_cheats::Support::NONE
        }
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(&self.session)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::VbSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn video_view_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.session.digests()
    }

    fn saves(&mut self) -> Option<&mut top_session::save_set::SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<crate::save_media::SaveStore> {
        self.files.take()
    }
}

impl RuntimeSession for top_session::NesSession {
    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::NesSession::set_cheats(self, patches)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        top_session::NesSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::NesSession::ticks_per_second(self)
    }

    fn ticks_per_second_ratio(&self) -> top_host_api::Ratio {
        top_session::NesSession::ticks_per_second_ratio(self)
    }

    fn slot_ready(&self) -> bool {
        top_session::NesSession::slot_ready(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        self.gun_geometry()
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::NesSession::set_profiling(self, hooks);
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        use top_host_api::MediaControl;
        let count = self.image_count();
        (count > 0)
            .then(|| crate::CdTrayStatus::new(self.ejected(), count, self.image_index()))
            .flatten()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::NesSession::set_integrity_mode(self, enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.take_save_write()?;
        Some((write.id(), write.into_bytes()))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }
}

impl RuntimeRewind for top_session::NesSession {
    fn integrity_mode(&self) -> bool {
        top_session::NesSession::integrity_mode(self)
    }

    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.configure_rewind_runtime(bytes, fields)
    }

    fn disable_rewind(&mut self) {
        top_session::NesSession::disable_rewind(self);
    }

    fn rewind_available(&self) -> usize {
        top_session::NesSession::rewind_available(self)
    }

    fn rewind_storage(&self) -> (usize, usize, bool) {
        top_session::NesSession::rewind_storage(self)
    }

    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        self.capture_rewind_for_worker()
    }

    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        top_session::NesSession::accept_rewind(self, result)
    }

    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        top_session::NesSession::rewind(self, fields)
    }
}

pub(crate) struct LinkedGbSession {
    pair: top_session::gb_pair::GbPairSession,
    saves: [Option<PathBuf>; 2],
    mobile: Option<crate::gb_mobile::MemoryFile>,
}

impl LinkedGbSession {
    pub(crate) fn into_pair(self) -> top_session::gb_pair::GbPairSession {
        self.pair
    }
}

/// A pair that writes no save files.
pub(crate) const fn linked_gb(pair: top_session::gb_pair::GbPairSession) -> LinkedGbSession {
    LinkedGbSession {
        pair,
        saves: [None, None],
        mobile: None,
    }
}

impl crate::Runtime {
    /// Start a paused pair with an independent durable worker for each battery
    /// slot and for the memory of an attached Mobile Adapter GB. The receiver
    /// reports failures of the last one.
    ///
    /// # Errors
    /// Returns runtime startup or battery-slot errors.
    pub fn spawn_gb_pair(
        clock: impl crate::Clock + Send + 'static,
        pair: top_session::gb_pair::GbPairSession,
        folder: &Path,
        options: crate::RuntimeOptions,
    ) -> io::Result<(
        Self,
        crate::FrameReceiver,
        std::sync::mpsc::Receiver<io::Error>,
    )> {
        use top_core::gb::pair::GbSeat;
        let saves = GbSeat::ALL.map(|seat| {
            pair.battery_save_filename(seat)
                .map(|name| folder.join(name))
        });
        let mobile = pair.mobile_save_filename().map(|name| folder.join(name));
        let (failures, notices) = std::sync::mpsc::channel();
        let (runtime, frames) = Self::spawn_with(clock, None, options, move |_| {
            let mobile = mobile
                .map(|path| crate::gb_mobile::MemoryFile::open(path, failures))
                .transpose()?;
            Ok(LinkedGbSession {
                pair,
                saves,
                mobile,
            })
        })?;
        Ok((runtime, frames, notices))
    }
}

impl RuntimeSession for LinkedGbSession {
    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.pair.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(crate::launch::gb::link::pair_law(&self.pair))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        crate::launch::gb::link::pair_consoles(&self.pair)
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        self.pair.clock_readings()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.pair)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.pair
    }

    fn cut(&self) -> Time {
        self.pair.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.pair.ticks_per_second()
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(1)
    }

    fn port_two_device(&self) -> Option<u32> {
        Some(1)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.pair.session_identity().behaviour_epoch)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        Some(self.pair.picture())
    }

    fn linked_save_path(&self, seat: GgSeat) -> Option<&Path> {
        self.saves[seat as usize].as_deref()
    }

    fn save_ram_write_at(&mut self, seat: GgSeat) -> Option<(u64, Vec<u8>)> {
        if let Some(utc) = crate::launch::gb::now_unix_seconds() {
            self.pair.set_save_epoch(utc);
        }
        let write = self.pair.take_save_write(gb_seat(seat))?;
        Some((write.id, write.bytes))
    }

    fn save_clock_at(&mut self, seat: GgSeat) {
        if let Some(utc) = crate::launch::gb::now_unix_seconds() {
            self.pair.set_save_epoch(utc);
        }
        self.pair.save_clock(gb_seat(seat));
    }

    fn acknowledge_save_ram_at(&mut self, seat: GgSeat, id: u64, ack: WriteAck) {
        self.pair.acknowledge_save(gb_seat(seat), id, ack);
    }

    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut top_session::EffectJournal,
        index: u64,
        control: top_host_api::RunControl,
        out: &mut top_host_api::FrameOutputs<'_, 'frame>,
    ) -> top_host_api::RunOutcome {
        if let Some(mobile) = &mut self.mobile {
            mobile.poll(&mut self.pair);
        }
        journal.run_frame(index, &mut self.pair, control, out)
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        self.mobile
            .as_mut()
            .map_or(Ok(()), |mobile| mobile.flush(&mut self.pair))
    }

    fn finish_console(&mut self) -> io::Result<()> {
        let result = self.commit_durable();
        result.and(
            self.mobile
                .take()
                .map_or(Ok(()), crate::gb_mobile::MemoryFile::close),
        )
    }
}

const fn gb_seat(seat: GgSeat) -> top_core::gb::pair::GbSeat {
    use top_core::gb::pair::GbSeat;
    match seat {
        GgSeat::A => GbSeat::A,
        GgSeat::B => GbSeat::B,
    }
}

pub(crate) struct LinkedLynxSession {
    link: top_session::LynxLinkSession,
    saves: Vec<(top_session::LynxSeat, top_session::LynxSaveStore, PathBuf)>,
}

impl LinkedLynxSession {
    pub(crate) fn into_link(self) -> top_session::LynxLinkSession {
        self.link
    }
}

pub(crate) fn linked_lynx(link: top_session::LynxLinkSession) -> LinkedLynxSession {
    LinkedLynxSession {
        link,
        saves: Vec::new(),
    }
}

impl crate::Runtime {
    /// Start a paused ComLynx link session (`2..=8` seats) with independent
    /// durable writers for every seat's EEPROM and Bank-1 NVRAM save slots.
    ///
    /// # Errors
    /// Returns runtime startup or durable save worker errors.
    pub fn spawn_lynx_link(
        clock: impl crate::Clock + Send + 'static,
        link: top_session::LynxLinkSession,
        folder: &Path,
        options: crate::RuntimeOptions,
    ) -> io::Result<(Self, crate::FrameReceiver)> {
        use top_session::{LynxSaveStore, LynxSeat};
        let mut saves = Vec::new();
        for seat in LynxSeat::ALL.into_iter().take(link.seat_count()) {
            for store in [LynxSaveStore::Eeprom, LynxSaveStore::Nvram] {
                if let Some(name) = link.save_filename(seat, store) {
                    saves.push((seat, store, folder.join(name)));
                }
            }
        }
        Self::spawn_with(clock, None, options, move |_| {
            Ok(LinkedLynxSession { link, saves })
        })
    }
}

impl RuntimeSession for LinkedLynxSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.link
    }

    fn cut(&self) -> Time {
        self.link.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::LynxLinkSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.link.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(crate::launch::lynx::link_replay_law(&self.link))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(crate::launch::lynx::link_manifest_consoles(&self.link))
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(&mut self.link)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.link.active_integrity_claim().is_some(), false)
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(1)
    }

    fn port_two_device(&self) -> Option<u32> {
        Some(1)
    }

    fn lynx_audio_focus(&self) -> Option<top_session::LynxSeat> {
        Some(self.link.audio_focus())
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        Some(self.link.composite_picture())
    }

    fn lynx_link_save_paths(
        &self,
    ) -> Vec<(top_session::LynxSeat, top_session::LynxSaveStore, PathBuf)> {
        self.saves.clone()
    }

    fn lynx_link_save_write(
        &mut self,
        seat: top_session::LynxSeat,
        store: top_session::LynxSaveStore,
    ) -> Option<(u64, Vec<u8>)> {
        let write = self.link.save_write(seat, store)?.clone();
        let persisted = self.link.persisted_save(seat, store)?;
        Some(save_image(&write, persisted))
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.link.take_save_notice()
    }

    fn acknowledge_lynx_link_save(
        &mut self,
        seat: top_session::LynxSeat,
        store: top_session::LynxSaveStore,
        id: u64,
        ack: WriteAck,
    ) {
        let _ = self.link.acknowledge_save(seat, store, id, ack);
    }
}

impl RuntimeRewind for top_session::PceSession {
    fn integrity_mode(&self) -> bool {
        top_session::PceSession::integrity_mode(self)
    }
    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.configure_rewind(bytes, fields)
    }
    fn disable_rewind(&mut self) {
        self.disable_rewind();
    }
    fn rewind_available(&self) -> usize {
        self.rewind_available()
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind_storage()
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        self.capture_rewind()
    }
    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        self.accept_rewind(result)
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.rewind(fields)
    }
}

impl RuntimeSession for top_session::PceSession {
    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(self)
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        self.set_pce_integrity_mode(enabled);
        Ok(())
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (top_session::PceSession::integrity_mode(self), false)
    }

    fn pce_session(&mut self) -> Option<&mut top_session::PceSession> {
        Some(self)
    }
    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.take_save_notice()
    }
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }
    fn cut(&self) -> Time {
        top_session::PceSession::cut(self)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        top_session::PceSession::ticks_per_second()
    }
    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }
    fn state_hash(&mut self) -> Result<u64, StateError> {
        top_session::PceSession::state_hash(self)
    }
    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(crate::launch::pce::replay_law(self))
    }
    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        crate::launch::pce::console(self).map(|console| vec![console])
    }
    fn slot_ready(&self) -> bool {
        top_session::PceSession::slot_ready(self)
    }
    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(top_session::PceSession::pause_handle(self))
    }
    fn port_one_device(&self) -> Option<u32> {
        Some(top_session::PceSession::port_device(self))
    }
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }
    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }
    fn native_capture(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        self.retained_picture()
    }
    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: self.field_ticks(),
            tolerance: 0,
        })
    }
    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = top_session::PceSession::take_field_cadence(self)?;
        Some(FieldCadence { ticks, aligned })
    }
    fn performance_root(&self) -> crate::performance::Stage {
        crate::performance::Stage::PceBoard
    }
    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        // The machine leaves them out in integrity mode.
        (!top_session::PceSession::integrity_mode(self)).then(|| self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if top_session::PceSession::integrity_mode(self) {
            return top_cheats::Support::NONE;
        }
        // HuCards are ROM: only work RAM codes apply.
        let mut patches = patches;
        let support = top_cheats::Support {
            rom: false,
            ram: true,
        };
        patches.retain_supported(support);
        if top_session::PceSession::set_cheats(self, patches).is_ok() {
            support
        } else {
            top_cheats::Support::NONE
        }
    }
    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::PceSession::set_profiling(self, hooks);
    }
}
