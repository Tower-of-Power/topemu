// SPDX-License-Identifier: MPL-2.0
//! 32X CD launch and runtime integration.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_core::{PcbCapacity, PcbConfig, PcbSlot, S32xCd, S32xCdFirmware, S32xFirmware};
use top_host_api::{CoreSession, DebugError, MediaControl, PortSet, StateError, Time};
use top_session::{FrameDigests, MdSettings, NativeSession, WriteAck};

use crate::{
    CdTrayStatus, RuntimeSession,
    firmware::Dump,
    launch::mcd::{self, McdMedia, ReplayLaunchError},
    mdcd::{NoDiscMedia, bram_image},
    movie::BenchMovie,
    session::RuntimeRewind,
};

#[derive(Clone)]
struct ProMedia {
    board: top_core::ProMount,
    path: PathBuf,
}

impl ProMedia {
    fn capacity(&self) -> usize {
        match self.board.battery {
            top_core::ProBattery::PerGame => crate::pro::PER_GAME_BYTES,
            top_core::ProBattery::Shared(_) => crate::pro::SHARED_BYTES,
        }
    }
}

#[derive(Clone)]
pub struct X32CdMedia {
    pub cd: NoDiscMedia,
    adapter: S32xFirmware,
    pcb: Option<(PcbConfig, PathBuf)>,
    pro: Option<ProMedia>,
}

impl X32CdMedia {
    #[must_use]
    pub fn new(settings: &MdSettings, firmware: S32xCdFirmware, dump: &Dump) -> Self {
        Self {
            cd: NoDiscMedia::from_bios(settings, firmware.cd, dump, false),
            adapter: firmware.adapter,
            pcb: None,
            pro: None,
        }
    }

    #[must_use]
    pub fn with_pcb(mut self, config: PcbConfig, saves: &Path) -> Self {
        self.pcb = Some((config, pcb_slot_path(saves, config.capacity, config.slot)));
        self
    }

    #[must_use]
    pub fn with_pro(mut self, board: top_core::ProMount, path: PathBuf) -> Self {
        self.pcb = None;
        self.pro = Some(ProMedia { board, path });
        self
    }

    #[must_use]
    pub fn uses_pro(&self) -> bool {
        self.pro.is_some()
    }

    #[must_use]
    pub fn pcb_path(&self) -> Option<&Path> {
        self.pcb
            .as_ref()
            .map(|(_, path)| path.as_path())
            .or_else(|| self.pro.as_ref().map(|p| p.path.as_path()))
    }

    #[must_use]
    pub fn pcb_slot(&self) -> Option<PcbSlot> {
        self.pcb.as_ref().map(|(pcb, _)| pcb.slot)
    }

    /// Start the runtime with independent regional BRAM and PCB battery stores.
    ///
    /// # Errors
    /// Returns save I/O, audio or machine construction errors.
    pub fn spawn(
        self,
        clock: impl crate::Clock + Send + 'static,
        bram_path: PathBuf,
        options: crate::RuntimeOptions,
    ) -> io::Result<(crate::Runtime, crate::FrameReceiver)> {
        let save = self
            .pcb
            .as_ref()
            .map(|(pcb, path)| crate::driver::SavePath::Pcb(path.clone(), pcb.capacity.len_bytes()))
            .or_else(|| {
                self.pro
                    .as_ref()
                    .map(|p| crate::driver::SavePath::Pcb(p.path.clone(), p.capacity()))
            });
        crate::Runtime::spawn_with_auxiliary(
            clock,
            save,
            Some((bram_path, crate::driver::AuxiliarySave::CdBram)),
            options,
            move |battery, bram| self.session_with_battery(bram, battery),
        )
    }

    /// Start a Mode 1 session with separate cartridge and regional BRAM files.
    ///
    /// # Errors
    /// Returns save I/O, audio or machine construction errors.
    pub fn spawn_mode1(
        self,
        clock: impl crate::Clock + Send + 'static,
        paths: (Option<PathBuf>, PathBuf),
        cartridge: Vec<u8>,
        tmss: Box<[u8]>,
        options: crate::RuntimeOptions,
    ) -> io::Result<(crate::Runtime, crate::FrameReceiver)> {
        if let Some(pro) = &self.pro {
            let save = paths
                .0
                .map(|path| crate::driver::SavePath::Pcb(path, pro.capacity()));
            return crate::Runtime::spawn_with_auxiliary(
                clock,
                save,
                Some((paths.1, crate::driver::AuxiliarySave::CdBram)),
                options,
                move |save, bram| self.mode1_session(&cartridge, tmss, save, bram),
            );
        }
        crate::Runtime::spawn_with_bram(
            clock,
            paths.0,
            Some(paths.1),
            options,
            move |save, bram| self.mode1_session(&cartridge, tmss, save, bram),
        )
    }

    /// Preflight the paired launch with the same inputs the runtime uses.
    ///
    /// # Errors
    /// Reports incompatible firmware, media, save data or machine options.
    pub fn mode1_session(
        &self,
        cartridge: &[u8],
        tmss: Box<[u8]>,
        save: Option<&[u8]>,
        bram: Option<&[u8]>,
    ) -> io::Result<NativeSession<S32xCd>> {
        if self.pcb.is_some() {
            return Err(io::Error::other(
                "The 32X cartridge and the RAM cartridge need the same slot.",
            ));
        }
        if let Some(pro) = &self.pro {
            let image =
                top_core::cartridge::Image::load(cartridge, top_core::cartridge::Format::Auto)
                    .map_err(|error| {
                        io::Error::other(format!("Invalid 32X cartridge ({error:?})."))
                    })?;
            return self.start(self.pro_session(pro, Some(image), tmss, save)?, bram);
        }
        let session = self
            .cd
            .settings
            .load_x32cd_mode1(top_session::X32CdMode1Content {
                bytes: cartridge,
                tmss,
                firmware: self.firmware(),
                discs: self.cd.discs.clone(),
                inserted: self.cd.inserted,
                instance: NonZeroU64::MIN,
                save,
            })
            .map_err(|error| {
                let profile = self.execution_profile();
                io::Error::other(format!(
                    "32X CD Mode 1 could not start in {profile:?} ({error:?})."
                ))
            })?;
        self.start(session, bram)
    }

    #[must_use]
    pub fn profile(&self) -> top_core::S32xCdProfile {
        self.cd.settings.x32cd_profile()
    }

    #[must_use]
    pub fn execution_profile(&self) -> top_host_api::ExecutionProfile {
        match self.profile() {
            top_core::S32xCdProfile::Exact => top_host_api::ExecutionProfile::Exact,
            top_core::S32xCdProfile::Play => top_host_api::ExecutionProfile::Fast,
        }
    }

    #[must_use]
    pub fn status(&self) -> String {
        self.status_with_profile_label(&format!("{:?}", self.execution_profile()))
    }

    /// The desktop supplies the same translated name as the profile selector.
    #[must_use]
    pub fn status_with_profile_label(&self, profile: &str) -> String {
        let mut status = format!(
            "{}\n{profile} · Disc acceptance unverified",
            self.cd.status_for("32X CD")
        );
        if let Some((pcb, _)) = self.pcb.as_ref() {
            use std::fmt::Write as _;
            let lock = if pcb.write_protected {
                " · Write protected"
            } else {
                ""
            };
            let _ = write!(
                status,
                "\n16MB-PCB-CD32X · {} MiB · Battery {} · Emulator-only{lock}",
                pcb.capacity.mib(),
                pcb.slot.number(),
            );
        }
        if self.pro.is_some() {
            status.push_str("\nMega EverDrive PRO · Emulator-only");
        }
        status
    }

    #[must_use]
    pub fn adapter_bios(&self) -> [&[u8]; 3] {
        [
            self.adapter.overlay.as_slice(),
            self.adapter.master.as_slice(),
            self.adapter.slave.as_slice(),
        ]
    }

    /// # Errors
    /// Reports incompatible machine options, media or BRAM.
    pub fn session(&self, bram: Option<&[u8]>) -> io::Result<NativeSession<S32xCd>> {
        self.session_with_battery(bram, None)
    }

    fn session_with_battery(
        &self,
        bram: Option<&[u8]>,
        battery: Option<&[u8]>,
    ) -> io::Result<NativeSession<S32xCd>> {
        if let Some(pro) = &self.pro {
            return self.start(self.pro_session(pro, None, Box::default(), battery)?, bram);
        }
        let session = self
            .cd
            .settings
            .load_x32cd_disc_with_pcb(
                self.firmware(),
                self.cd.discs.clone(),
                self.cd.inserted,
                NonZeroU64::MIN,
                self.pcb
                    .as_ref()
                    .map(|(config, _)| (*config, battery.unwrap_or_default())),
            )
            .map_err(|error| {
                let profile = self.execution_profile();
                io::Error::other(format!(
                    "32X CD could not start in {profile:?} ({error:?})."
                ))
            })?;
        self.start(session, bram)
    }

    fn pro_session(
        &self,
        pro: &ProMedia,
        image: Option<top_core::cartridge::Image>,
        tmss: Box<[u8]>,
        battery: Option<&[u8]>,
    ) -> io::Result<NativeSession<S32xCd>> {
        self.cd
            .settings
            .load_x32cd_pro(top_session::ProCdContent {
                image,
                tmss,
                firmware: self.firmware(),
                discs: self.cd.discs.clone(),
                inserted: self.cd.inserted,
                board: pro.board.clone(),
                battery,
            })
            .map_err(|error| {
                if let top_core::CdLoadError::Md(top_core::MdLoadError::MegaEverDrivePro(e)) = error
                {
                    return io::Error::other(e);
                }
                io::Error::other(format!(
                    "32X CD PRO could not start in {:?} ({error:?}).",
                    self.execution_profile()
                ))
            })
    }

    /// Power on the machine of `movie` with this firmware and these discs.
    /// The disc in the tray and every save come from the movie. `cartridge`
    /// and `tmss` are empty for a console that boots from the disc.
    ///
    /// # Errors
    /// Refuses what [`mcd::from_x32_movie`] refuses.
    pub fn replay(
        &self,
        movie: &BenchMovie,
        cartridge: &[u8],
        tmss: &[u8],
    ) -> Result<NativeSession<S32xCd>, ReplayLaunchError> {
        let media = McdMedia {
            adapter: Some(&self.adapter),
            ..self.cd.movie_media(cartridge, tmss)
        };
        mcd::from_x32_movie(movie, media, &self.cd.settings)
    }

    fn firmware(&self) -> S32xCdFirmware {
        S32xCdFirmware {
            cd: self.cd.bios.clone(),
            adapter: self.adapter.clone(),
        }
    }

    /// Load the backup RAM, and give Fastest the host code of its SH-2s.
    fn start(
        &self,
        mut session: NativeSession<S32xCd>,
        bram: Option<&[u8]>,
    ) -> io::Result<NativeSession<S32xCd>> {
        if let Some(bram) = bram {
            session
                .load_initial_cd_bram(bram)
                .map_err(|error| io::Error::other(format!("Invalid backup RAM ({error:?}).")))?;
        }
        if self.profile() == top_core::S32xCdProfile::Play {
            session.set_sh2_engines(crate::launch::sh2::engines());
        }
        Ok(session)
    }
}

/// Battery paths follow the physical board and slot across discs.
#[must_use]
pub fn pcb_slot_path(saves: &Path, capacity: PcbCapacity, slot: PcbSlot) -> PathBuf {
    saves.join(format!(
        "RAM Cart {} MB-{}.ram",
        capacity.mib(),
        slot.number()
    ))
}

/// Create an erased slot, or replace its contents after the caller confirms.
///
/// # Errors
/// Refuses a mounted slot, an existing file on create, or a missing file on clear.
pub fn erase_pcb_slot(
    saves: &Path,
    capacity: PcbCapacity,
    slot: PcbSlot,
    clear: bool,
) -> io::Result<()> {
    let path = pcb_slot_path(saves, capacity, slot);
    let _lock = crate::io_worker::lock_pcb(&path)?;
    match std::fs::metadata(&path) {
        Ok(_) if !clear => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "This RAM cartridge battery already exists.",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound && !clear => {}
        Err(error) => return Err(error),
    }
    crate::atomic_replace(&path, &vec![0xff; capacity.len_bytes()])
}

impl RuntimeSession for NativeSession<S32xCd> {
    fn state_hash(&mut self) -> Result<u64, StateError> {
        NativeSession::<S32xCd>::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<top_workbench::ReplayLaw> {
        Some(crate::launch::mcd::x32_replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<top_workbench::Console>> {
        crate::launch::mcd::x32_console(self).map(|console| vec![console])
    }

    fn content_id(&self) -> Option<top_content::ContentId> {
        crate::launch::tower::cd("sega.32xcd", self.cd_mounts())
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        if self.has_graphics_board() {
            None
        } else {
            Some(self)
        }
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.frame()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        top_session::NativeSession::<S32xCd>::set_cheats(self, patches)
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

    fn native_capture(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        self.native_composite()
    }

    fn video_view_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.frame()
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        NativeSession::<S32xCd>::set_profiling(self, hooks);
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.digests()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), top_session::GuardError> {
        self.load_slot(bytes).map_err(top_session::GuardError::Load)
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.undo_load()
    }

    fn fired_hypotheses(&mut self) -> u32 {
        NativeSession::<S32xCd>::fired_hypotheses(self)
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled && self.has_graphics_board() {
            return Err(DebugError::IntegrityOption(
                "CartFX-HUR requires Fastest with strict video off.",
            ));
        }
        NativeSession::<S32xCd>::set_integrity_mode(self, enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.device(1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(u32::from(self.active_video_lines()))
    }

    fn cd_tray(&mut self) -> Option<CdTrayStatus> {
        CdTrayStatus::new(self.ejected(), self.image_count(), self.image_index())
    }

    fn export_cd_bram(&self) -> Option<&[u8]> {
        Some(NativeSession::<S32xCd>::export_cd_bram(self))
    }

    fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        NativeSession::<S32xCd>::import_cd_bram(self, bytes)
    }

    fn pcb_battery_pending(&self) -> bool {
        NativeSession::<S32xCd>::pcb_battery_pending(self)
    }

    fn pcb_battery_write(&mut self) -> Option<top_session::PcbBatteryWrite> {
        NativeSession::<S32xCd>::pcb_battery_write(self)
    }

    fn acknowledge_pcb_battery(&mut self, id: u64, ack: WriteAck) {
        NativeSession::<S32xCd>::acknowledge_pcb_battery(self, id, ack);
    }

    fn cd_bram_write(&mut self) -> Option<(u64, Vec<u8>, bool)> {
        let write = NativeSession::<S32xCd>::cd_bram_write(self)?.clone();
        Some(bram_image(&write, self.persisted_cd_bram()))
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.cartridge_save_write()?.clone();
        Some(crate::session::save_image(
            &write,
            self.persisted_cartridge_save(),
        ))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_cartridge_save(id, ack);
    }

    fn acknowledge_cd_bram(&mut self, id: u64, ack: WriteAck) {
        NativeSession::<S32xCd>::acknowledge_cd_bram(self, id, ack);
    }
}
