// SPDX-License-Identifier: MPL-2.0
//! Native PC-FX runtime. The session holds no durable writer: backup memory
//! persistence plugs into the runtime session.

use std::{io, num::NonZeroU64, path::Path};

use top_content::{PcfxBoard, ResidentDisc, firmware, pcfx};
use top_core::pcfx::PcfxSaveStore;
use top_host_api::{CoreSession, DebugError, FrameRef, MediaControl, PortSet, StateError, Time};
use top_session::{
    FrameDigests, IntegrityClaim, PcfxBoot, PcfxSession, WriteAck, pcfx_backup_filename,
};
use top_workbench::{Console, ReplayLaw};

use crate::{
    AudioFamily, Clock, FieldCadence, FixedVsyncField, FrameReceiver, Runtime, RuntimeOptions,
    RuntimeSession,
    driver::{AuxiliarySave, SavePath},
    launch::pcfx as replay,
    performance::{Callbacks, Stage},
    session::RuntimeRewind,
};

/// Resolved PC-FX launch parameters.
pub struct PcfxLaunch {
    pub boot: PcfxBoot,
    pub instance: NonZeroU64,
}

impl PcfxLaunch {
    /// Resolve a disc set and its firmware. The first disc selects the board.
    ///
    /// # Errors
    /// Reports disc identification or selected firmware errors.
    pub fn from_discs(
        discs: Vec<ResidentDisc>,
        console_bios: Option<&Path>,
        fxga_bios: Option<&Path>,
        fxbmp: bool,
        instance: NonZeroU64,
    ) -> io::Result<Self> {
        let board = pcfx::disc_board(discs.first()).map_err(io::Error::other)?;
        let path = match board {
            PcfxBoard::Console => console_bios,
            PcfxBoard::Fxga => fxga_bios,
        };
        let bios = firmware::pcfx::load_for_board(board, path).map_err(io::Error::other)?;
        let discs = discs.into_iter().map(|disc| disc.into_parts().0).collect();
        Ok(Self {
            boot: PcfxBoot::disc(bios, fxbmp, discs),
            instance,
        })
    }

    /// Resolve ordered `HuEXE` files and the required card firmware.
    ///
    /// # Errors
    /// Reports an invalid upload or missing or invalid card firmware.
    pub fn from_huexe(
        paths: &[impl AsRef<Path>],
        fxga_bios: Option<&Path>,
        fxbmp: bool,
        instance: NonZeroU64,
    ) -> io::Result<Self> {
        let bios =
            firmware::pcfx::load_for_board(PcfxBoard::Fxga, fxga_bios).map_err(io::Error::other)?;
        let program = pcfx::load_huexe(paths)?;
        Ok(Self {
            boot: PcfxBoot::huexe(bios, fxbmp, program),
            instance,
        })
    }
}

impl Runtime {
    /// Start a paused PC-FX runtime with session-local backup RAM.
    /// Use [`Self::spawn_pcfx_with_backups`] for a shared save directory.
    ///
    /// # Errors
    /// Returns audio, thread-start or machine boot errors.
    pub fn spawn_pcfx(
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        launch: PcfxLaunch,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with(clock, None, options, move |_| {
            PcfxRuntimeSession::open(launch)
        })
    }

    /// Start a native PC-FX session with the shared internal backup and, when
    /// fitted, FX-BMP. An unreadable or malformed store is reported as a save
    /// failure and runs privately for this session.
    ///
    /// # Errors
    /// Returns audio, thread-start or machine boot errors.
    pub fn spawn_pcfx_with_backups(
        clock: impl Clock + Send + 'static,
        save_dir: &Path,
        options: RuntimeOptions,
        launch: PcfxLaunch,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_pcfx_arranged(clock, save_dir, options, launch, |_| Ok(()))
    }

    /// [`Self::spawn_pcfx_with_backups`], with the session arranged before the
    /// first field, for example with the symbols of an upload. The seats and the
    /// disc in the tray are part of [`PcfxBoot`], because a movie starts with them.
    ///
    /// # Errors
    /// Returns audio, thread-start or machine boot errors, and `arrange`'s.
    pub fn spawn_pcfx_arranged(
        clock: impl Clock + Send + 'static,
        save_dir: &Path,
        options: RuntimeOptions,
        launch: PcfxLaunch,
        arrange: impl FnOnce(&mut PcfxSession) -> io::Result<()> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_pcfx_backup_runtime(
            clock,
            save_dir,
            launch.boot.fxbmp,
            options,
            move |internal, card| {
                let mut session =
                    PcfxSession::boot_with_backups(launch.boot, launch.instance, internal, card)
                        .map_err(io::Error::other)?;
                arrange(&mut session)?;
                Ok(session)
            },
        )
    }

    pub(crate) fn spawn_pcfx_backup_runtime(
        clock: impl Clock + Send + 'static,
        save_dir: &Path,
        fxbmp: bool,
        options: RuntimeOptions,
        create: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> io::Result<PcfxSession> + Send + 'static,
    ) -> io::Result<(Self, FrameReceiver)> {
        let internal = PcfxSaveStore::Internal;
        let card = PcfxSaveStore::FxBmp;
        Self::spawn_with_auxiliary(
            clock,
            Some(SavePath::PcfxInternal(
                save_dir.join(pcfx_backup_filename(internal)),
            )),
            fxbmp.then(|| {
                (
                    save_dir.join(pcfx_backup_filename(card)),
                    AuxiliarySave::PcfxBackup(card),
                )
            }),
            options,
            move |internal_image, card_image| {
                create(internal_image, card_image).map(PcfxRuntimeSession::from)
            },
        )
    }
}

/// A PC-FX session on the core thread.
pub struct PcfxRuntimeSession {
    session: PcfxSession,
}

impl From<PcfxSession> for PcfxRuntimeSession {
    fn from(session: PcfxSession) -> Self {
        Self { session }
    }
}

impl PcfxRuntimeSession {
    /// Boot a resolved PC-FX board.
    ///
    /// # Errors
    /// Refuses firmware or a disc the session cannot boot.
    pub fn open(launch: PcfxLaunch) -> io::Result<Self> {
        PcfxSession::boot(launch.boot, launch.instance)
            .map(Self::from)
            .map_err(|error| io::Error::other(error.to_string()))
    }

    /// Access native input submission, run-ahead and checkpoint controls.
    pub fn session(&mut self) -> &mut PcfxSession {
        &mut self.session
    }
}

impl RuntimeSession for PcfxRuntimeSession {
    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(&mut self.session)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        PcfxSession::ticks_per_second()
    }

    fn audio_family(&self) -> AudioFamily {
        AudioFamily::PCFX
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.behaviour_epoch())
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(replay::replay_law(&self.session))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        replay::console(&self.session).map(|console| vec![console])
    }

    fn unrecordable_part(&self) -> Option<&'static str> {
        self.session.unrecordable_part()
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        let count = self.session.image_count();
        (count > 0)
            .then(|| {
                crate::CdTrayStatus::new(self.session.ejected(), count, self.session.image_index())
            })
            .flatten()
    }

    fn export_cd_bram(&self) -> Option<&[u8]> {
        self.session
            .backup(PcfxSaveStore::Internal)
            .map(|(image, _)| image)
    }

    fn export_pcfx_card(&self) -> Option<&[u8]> {
        self.session
            .backup(PcfxSaveStore::FxBmp)
            .map(|(image, _)| image)
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: self.session.fixed_field_ticks(),
            tolerance: PcfxSession::cadence_tolerance(),
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = self.session.take_field_cadence()?;
        Some(FieldCadence { ticks, aligned })
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.restored_picture()
    }

    fn pcfx_backup_write(&mut self, store: PcfxSaveStore) -> Option<(u64, Vec<u8>)> {
        self.session.take_backup_write(store)
    }

    fn acknowledge_pcfx_backup(&mut self, store: PcfxSaveStore, id: u64, ack: WriteAck) {
        self.session.acknowledge_backup_write(store, id, ack);
    }

    fn detach_pcfx_backup(&mut self, store: PcfxSaveStore) {
        self.session.detach_backup(store);
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.session.take_backup_notice()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        PortSet::device(&self.session, 1)
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn performance_root(&self) -> Stage {
        Stage::Scheduler
    }

    fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.session.set_profiling(hooks);
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.session.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.session.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.session.integrity_mode(),
            self.session.outside_writes() != 0,
        )
    }
}

impl AudioFamily {
    /// The canonical PC-FX stream uses the reference unity-gain runtime path.
    pub const PCFX: Self = Self::MegaDrive;
}
