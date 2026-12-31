// SPDX-License-Identifier: MPL-2.0
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    format,
    vec::Vec,
};
use top_core::{Md, MdCd};
use top_state::PAGE;

use crate::NativeSession;

mod pcfx;
pub(crate) use pcfx::PcfxBackups;
pub use pcfx::pcfx_backup_filename;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavePage {
    pub offset: usize,
    pub bytes: Vec<u8>,
}

/// An immutable batch for the I/O worker. Only one batch is outstanding per battery slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveWrite {
    id: u64,
    pages: Vec<SavePage>,
    backup: bool,
}

type BramRefusal = top_core::EditError<top_core::CdBramError>;

fn bram_error(error: BramRefusal) -> top_host_api::DebugError {
    match error {
        BramRefusal::State(_) => top_host_api::DebugError::Unavailable,
        BramRefusal::Rejected(_) => top_host_api::DebugError::InvalidTarget,
    }
}

fn bram_load_error(error: BramRefusal) -> top_host_api::StateError {
    match error {
        BramRefusal::State(_) => top_host_api::StateError::Refused,
        BramRefusal::Rejected(_) => top_host_api::StateError::Invalid,
    }
}

impl SaveWrite {
    /// Preserve a differing regional file before publishing this restored image.
    #[must_use]
    pub const fn backup_before_write(&self) -> bool {
        self.backup
    }

    #[must_use]
    pub fn pages(&self) -> &[SavePage] {
        &self.pages
    }

    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteAck {
    Complete,
    /// The store has not acknowledged the image. Retry on the next offer.
    Incomplete,
}

pub(crate) struct SaveRam {
    pub(crate) persisted: Vec<u8>,
    pub(crate) confirmed: Vec<u8>,
    pending: Option<SaveWrite>,
    next_id: u64,
    create_on_confirmation: bool,
    create_pending: bool,
    backup: bool,
}

impl SaveRam {
    pub(crate) fn new(initial: &[u8]) -> Self {
        Self {
            persisted: initial.to_vec(),
            confirmed: initial.to_vec(),
            pending: None,
            next_id: 0,
            create_on_confirmation: false,
            create_pending: false,
            backup: false,
        }
    }

    /// Publish every page on the next offer, for a store with no file yet.
    pub(crate) const fn create_all(&mut self) {
        self.create_pending = true;
    }

    /// Ask the host to preserve the existing file before the next write.
    pub(crate) const fn request_backup(&mut self) {
        self.backup = true;
    }

    pub(crate) fn confirm(&mut self, image: &[u8]) {
        self.confirmed.copy_from_slice(image);
        self.create_pending |= self.create_on_confirmation;
        self.create_on_confirmation = false;
    }

    pub(crate) fn reset_to_persisted(&mut self) {
        self.confirmed.copy_from_slice(&self.persisted);
    }

    pub(crate) fn offer(&mut self) -> Option<&SaveWrite> {
        if self.pending.is_none() {
            let pages: Vec<_> = self
                .confirmed
                .chunks(PAGE)
                .zip(self.persisted.chunks(PAGE))
                .enumerate()
                .filter(|(_, (a, b))| self.create_pending || a != b)
                .map(|(i, (bytes, _))| SavePage {
                    offset: i * PAGE,
                    bytes: bytes.to_vec(),
                })
                .collect();
            if pages.is_empty() {
                self.backup = false;
                return None;
            }
            self.pending = Some(SaveWrite {
                id: self.next_id,
                pages,
                backup: core::mem::take(&mut self.backup),
            });
            self.next_id = self.next_id.wrapping_add(1);
        }
        self.pending.as_ref()
    }

    pub(crate) fn offer_with_base(&mut self) -> Option<(&SaveWrite, &[u8])> {
        self.offer()?;
        Some((self.pending.as_ref()?, &self.persisted))
    }

    pub(crate) fn acknowledge(&mut self, id: u64, ack: WriteAck) -> bool {
        let Some(write) = self.pending.take_if(|write| write.id == id) else {
            return false;
        };
        if ack == WriteAck::Incomplete {
            self.backup |= write.backup;
        }
        if ack == WriteAck::Complete {
            self.create_pending = false;
            for page in write.pages {
                self.persisted[page.offset..page.offset + page.bytes.len()]
                    .copy_from_slice(&page.bytes);
            }
        }
        true
    }
}

/// Independent persistent stores in a Mega CD composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveStoreId {
    Cartridge,
    CdBram,
}

pub(crate) struct CdBramSave {
    image: SaveRam,
    generation: u64,
    missing: bool,
}

impl CdBramSave {
    pub(crate) fn new(image: &[u8], generation: u64, missing: bool) -> Self {
        Self {
            image: SaveRam::new(image),
            generation,
            missing,
        }
    }

    pub(crate) fn confirm(&mut self, image: &[u8], generation: u64) {
        if self.missing && generation != self.generation {
            self.image.create_pending = true;
            self.missing = false;
        }
        self.generation = generation;
        self.image.confirm(image);
    }

    pub(crate) fn restore(&mut self, image: &[u8], generation: u64) {
        if self.missing && image.iter().any(|&byte| byte != 0) {
            self.image.create_pending = true;
            self.missing = false;
        }
        self.generation = generation;
        self.image.backup = true;
        self.image.confirm(image);
    }

    fn import(&mut self, image: &[u8], generation: u64) {
        self.image.create_on_confirmation = true;
        self.confirm(image, generation);
    }
}

impl crate::system::MdCdStaging {
    pub(crate) fn confirm_cd_bram(&mut self, system: &top_core::System<MdCd>) {
        self.bram
            .confirm(system.export_cd_bram(), system.cd_bram_generation());
    }

    pub(crate) fn restore_cd_bram(&mut self, system: &top_core::System<MdCd>) {
        self.bram
            .restore(system.export_cd_bram(), system.cd_bram_generation());
    }
}

impl NativeSession<MdCd> {
    #[must_use]
    pub fn persisted_save_store(&self, store: SaveStoreId) -> &[u8] {
        match store {
            SaveStoreId::Cartridge => self.persisted_save(),
            SaveStoreId::CdBram => &self.staging.bram.image.persisted,
        }
    }

    pub fn save_store_write(&mut self, store: SaveStoreId) -> Option<&SaveWrite> {
        match store {
            SaveStoreId::Cartridge => self.save_write(),
            SaveStoreId::CdBram => self.staging.bram.image.offer(),
        }
    }

    pub fn acknowledge_save_store(&mut self, store: SaveStoreId, id: u64, ack: WriteAck) -> bool {
        match store {
            SaveStoreId::Cartridge => self.acknowledge_save(id, ack),
            SaveStoreId::CdBram => self.staging.bram.image.acknowledge(id, ack),
        }
    }

    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.system.export_cd_bram()
    }

    /// Install an already persisted regional image before the first run.
    /// # Errors
    /// Refuses a wrong length or a session that has left the power-on cut.
    pub fn load_initial_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        if self.next_index != 0 || self.cut() != top_core::Time::md(0) {
            return Err(top_host_api::StateError::Refused);
        }
        self.system.import_cd_bram(bytes).map_err(bram_load_error)?;
        self.staging.bram = CdBramSave::new(bytes, self.system.cd_bram_generation(), false);
        Ok(())
    }

    /// Import the whole store at a cut; an outside write for the integrity gate.
    /// # Errors
    /// Refuses integrity mode or a length other than 8,192 bytes without changing the store.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        self.admit_debug().map_err(|_| {
            top_host_api::DebugError::IntegrityOption(
                "Backup RAM import is unavailable in integrity mode.",
            )
        })?;
        self.system.import_cd_bram(bytes).map_err(bram_error)?;
        self.integrity_gate.record_outside_write();
        self.staging
            .bram
            .import(bytes, self.system.cd_bram_generation());
        Ok(())
    }

    #[must_use]
    pub fn persisted_save(&self) -> &[u8] {
        &self.staging.saves.persisted
    }

    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        self.staging.saves.offer()
    }

    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.staging.saves.acknowledge(id, ack)
    }

    /// Replace the cartridge's persistent image, whole.
    /// # Errors
    /// Refuses integrity mode after the initial load, or an image whose
    /// length is not the save device's. A machine inside an
    /// unfinished run answers `EditError::State`; import again after the run.
    pub fn import_save(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), top_core::EditError<top_core::cartridge::CartError>> {
        if self.integrity_gate.forced && self.next_index != 0 {
            return Err(top_core::EditError::Rejected(
                top_core::cartridge::CartError::NoNativeInterface,
            ));
        }
        self.system.import_save(bytes)?;
        if self.next_index != 0 {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    fn admit_debug(&self) -> Result<(), top_host_api::DebugError> {
        self.integrity_gate
            .check()
            .map_err(|_| top_host_api::DebugError::Refused)
    }

    /// The active ADR-0005 integrity claim, if one is currently held.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<crate::IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Admit an ADR-0005 integrity claim from a clean cold boot.
    ///
    /// # Errors
    /// Refuses machine-altering or informed-presentation options, active
    /// cheats, and any timeline tainted since power-on.
    pub fn enter_integrity_claim(
        &mut self,
        claim: crate::IntegrityClaim,
    ) -> Result<(), top_host_api::DebugError> {
        if self
            .system
            .video_hacks()
            .used(top_core::HackId::SvpClockMultiplier)
        {
            return Err(top_host_api::DebugError::IntegrityOption(
                "SVP clock multiplier requires a new load at 1× (hardware).",
            ));
        }
        if self.settings.enhanced_mix() {
            return Err(top_host_api::DebugError::IntegrityOption(
                "Audio enhancements must be off for an integrity claim.",
            ));
        }
        if !self.cheats.is_empty() {
            return Err(top_host_api::DebugError::IntegrityOption(
                "Cheats must be disabled for an integrity claim.",
            ));
        }
        self.integrity_gate.check_entry(self.cut().edge)?;
        crate::execution::check_session(self, claim)?;
        self.clear_cheats_for_integrity();
        self.disable_rewind();
        self.palette = None;
        self.staging.debug = None;
        self.integrity_gate.enter(claim);
        self.system.set_audio_mix(top_core::MdAudioMix::VA3);
        self.system
            .set_board_filter(top_core::MdBoardFilter::COMMON);
        Ok(())
    }

    /// End the active integrity claim immediately. Re-entering requires a
    /// fresh cold boot so no claim spans a gap.
    pub fn leave_integrity_claim(&mut self) {
        self.integrity_gate.leave();
        self.system.set_audio_mix(self.settings.audio_mix());
        self.system.set_board_filter(self.settings.board_filter());
    }

    /// Close or open the integrity gate. Delegates to
    /// [`Self::enter_integrity_claim`] on a clean cold boot; on a tainted or
    /// ineligible timeline, closes the mutation gate without minting a claim.
    ///
    /// # Errors
    /// Refuses integrity mode with an accelerated SVP clock.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled
            && self
                .system
                .video_hacks()
                .used(top_core::HackId::SvpClockMultiplier)
        {
            return Err(top_host_api::DebugError::IntegrityOption(
                "SVP clock multiplier requires a new load at 1× (hardware).",
            ));
        }
        if enabled {
            if self.integrity_gate.active_claim().is_some() {
                return Ok(());
            }
            if self
                .enter_integrity_claim(crate::IntegrityClaim::Hardcore)
                .is_err()
            {
                self.clear_cheats_for_integrity();
                self.disable_rewind();
                self.palette = None;
                self.staging.debug = None;
                self.integrity_gate.force_without_claim();
                self.system.set_audio_mix(top_core::MdAudioMix::VA3);
                self.system
                    .set_board_filter(top_core::MdBoardFilter::COMMON);
            }
        } else {
            self.leave_integrity_claim();
        }
        Ok(())
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_gate.forced
    }

    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
    }
}

/// Pages move to the battery worker, which owns the full file image.
pub struct PcbBatteryWrite {
    pub id: u64,
    pub pages: Vec<SavePage>,
}

#[derive(Default)]
pub(crate) struct PcbBatterySave {
    /// The whole image at power-on, for the manifest of a movie. Empty for a
    /// Mega `EverDrive` PRO, which has none.
    pub(crate) initial: Box<[u8]>,
    pub(crate) live: BTreeSet<usize>,
    staged: BTreeMap<usize, Vec<u8>>,
    needs_write: bool,
    in_flight: Option<u64>,
    next_id: u64,
}

impl PcbBatterySave {
    pub(crate) fn starting_with(bytes: &[u8]) -> Self {
        Self {
            initial: bytes.into(),
            ..Self::default()
        }
    }

    fn stage(&mut self, bytes: &[u8]) {
        for page in core::mem::take(&mut self.live) {
            let offset = page * PAGE;
            self.staged
                .insert(offset, bytes[offset..offset + PAGE].to_vec());
        }
    }

    fn pending(&self) -> bool {
        self.needs_write || !self.live.is_empty() || !self.staged.is_empty()
    }
}

impl NativeSession<top_core::S32xCd> {
    pub(crate) fn confirm_cartridge_save(&mut self) {
        if let Some(save) = &mut self.staging.cartridge_save {
            save.confirm(self.system.export_save());
        }
    }

    #[must_use]
    pub fn persisted_cartridge_save(&self) -> &[u8] {
        self.staging
            .cartridge_save
            .as_ref()
            .map_or(&[], |save| &save.persisted)
    }

    pub fn cartridge_save_write(&mut self) -> Option<&SaveWrite> {
        self.staging.cartridge_save.as_mut()?.offer()
    }

    pub fn acknowledge_cartridge_save(&mut self, id: u64, ack: WriteAck) {
        if let Some(save) = &mut self.staging.cartridge_save {
            save.acknowledge(id, ack);
        }
    }

    pub(crate) fn stage_initial_pcb_battery(&mut self) {
        if let Some(save) = &mut self.staging.pcb {
            save.needs_write = true;
            if let Some(bytes) = self.system.x32cd_pro_battery() {
                save.live.extend(0..bytes.len() / PAGE);
                save.stage(bytes);
            }
        }
    }

    // Before any state replacement or speculative run, preserve the
    // retained bytes without treating the new timeline as a guest write.
    pub(crate) fn stage_live_pcb_battery(&mut self) {
        if let Some(save) = &mut self.staging.pcb
            && !save.live.is_empty()
            && let Some(bytes) = self
                .system
                .x32cd_pcb_battery()
                .or_else(|| self.system.x32cd_pro_battery())
        {
            save.stage(bytes);
        }
    }

    #[must_use]
    pub fn pcb_battery_pending(&self) -> bool {
        self.staging
            .pcb
            .as_ref()
            .is_some_and(PcbBatterySave::pending)
    }

    pub fn pcb_battery_write(&mut self) -> Option<PcbBatteryWrite> {
        let save = self.staging.pcb.as_ref()?;
        if save.in_flight.is_some() || !save.pending() {
            return None;
        }
        self.stage_live_pcb_battery();
        let save = self.staging.pcb.as_mut()?;
        let id = save.next_id;
        save.in_flight = Some(id);
        save.next_id = id.wrapping_add(1);
        save.needs_write = false;
        let pages = core::mem::take(&mut save.staged)
            .into_iter()
            .map(|(offset, bytes)| SavePage { offset, bytes })
            .collect();
        Some(PcbBatteryWrite { id, pages })
    }

    pub fn acknowledge_pcb_battery(&mut self, id: u64, ack: WriteAck) {
        if let Some(save) = &mut self.staging.pcb
            && save.in_flight == Some(id)
        {
            // The worker has already applied the pages to its image. A retry
            // republishes that image with any newly retained pages.
            save.needs_write = ack == WriteAck::Incomplete;
            save.in_flight = None;
        }
    }

    /// Seed the regional store before executing the first field.
    ///
    /// # Errors
    /// Refuses a wrong length or a session that has left the power-on cut.
    pub fn load_initial_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        if self.cut() != top_core::Time::md(0) {
            return Err(top_host_api::StateError::Refused);
        }
        self.system.import_cd_bram(bytes).map_err(bram_load_error)?;
        self.staging.bram = CdBramSave::new(bytes, self.system.cd_bram_generation(), false);
        Ok(())
    }

    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.system.export_cd_bram()
    }

    /// # Errors
    /// Refuses a length other than 8,192 bytes.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        self.integrity_gate
            .check()
            .map_err(|_| top_host_api::DebugError::Refused)?;
        self.system.import_cd_bram(bytes).map_err(bram_error)?;
        self.integrity_gate.record_outside_write();
        self.staging
            .bram
            .import(bytes, self.system.cd_bram_generation());
        Ok(())
    }

    #[must_use]
    pub fn persisted_cd_bram(&self) -> &[u8] {
        &self.staging.bram.image.persisted
    }

    pub fn cd_bram_write(&mut self) -> Option<&SaveWrite> {
        self.staging.bram.image.offer()
    }

    pub fn acknowledge_cd_bram(&mut self, id: u64, ack: WriteAck) -> bool {
        self.staging.bram.image.acknowledge(id, ack)
    }
}

impl NativeSession<Md> {
    /// Last acknowledged cartridge image. At construction the configured
    /// system supplies the initial baseline (including any imported save).
    #[must_use]
    pub fn persisted_save(&self) -> &[u8] {
        &self.staging.saves.persisted
    }

    /// Live bytes for the game fitted to XBAND, independent of the modem save.
    #[must_use]
    pub fn xband_game_save(&self) -> Option<&[u8]> {
        self.system.xband_game_save()
    }

    /// # Errors
    /// Refuses a missing game battery device or the wrong byte count. A machine inside an
    /// unfinished run answers `EditError::State`; import again after the run.
    pub fn import_xband_game_save(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), top_core::EditError<top_core::cartridge::CartError>> {
        if self.integrity_gate.forced && self.next_index != 0 {
            return Err(top_core::EditError::Rejected(
                top_core::cartridge::CartError::NoNativeInterface,
            ));
        }
        self.system.import_xband_game_save(bytes)?;
        if self.next_index != 0 {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    /// Last acknowledged game image, or the game's initial battery image.
    #[must_use]
    pub fn persisted_xband_game_save(&self) -> Option<&[u8]> {
        Some(&self.staging.xband_game_saves.as_ref()?.persisted)
    }

    /// Offer confirmed game bytes to the worker for the game's own save file.
    pub fn xband_game_save_write(&mut self) -> Option<&SaveWrite> {
        self.staging.xband_game_saves.as_mut()?.offer()
    }

    /// Acknowledge a write to the game's save independently of the modem save.
    pub fn acknowledge_xband_game_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.staging
            .xband_game_saves
            .as_mut()
            .is_some_and(|save| save.acknowledge(id, ack))
    }

    /// Filename shared by a PBC cartridge and its native SMS battery RAM.
    #[must_use]
    pub fn battery_save_filename(&self) -> Option<alloc::string::String> {
        Some(crate::SmsSession::battery_filename(self.battery_ram()?.key))
    }

    /// Clone the offer to hand it to a worker while the session keeps running.
    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        self.staging.saves.offer()
    }

    /// Returns false for a stale acknowledgement. Completion always applies
    /// the offered bytes, even if a newer field has since been confirmed.
    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.staging.saves.acknowledge(id, ack)
    }
}

impl crate::SmsSession {
    /// Stable filename for this system, complete payload SHA-256 and SRAM geometry.
    #[must_use]
    pub fn battery_save_filename(&self) -> Option<alloc::string::String> {
        Some(Self::battery_filename(self.battery_ram()?.key))
    }

    fn battery_filename(key: crate::SmsSaveKey) -> alloc::string::String {
        use core::fmt::Write;
        use top_core::cartridge::sms::{SramGeometry, System};
        let mut stem = alloc::string::String::from(match key.system {
            System::MasterSystem => "sms-",
            System::GameGear => "gg-",
            System::Sg1000 => "sg-",
            System::Sc3000 => "sc-",
        });
        for byte in key.sha256 {
            let _ = write!(stem, "{byte:02x}");
        }
        match key.geometry {
            SramGeometry::Sega(size) => {
                let _ = write!(stem, "-sega-{}k.srm", size as u8);
            }
            SramGeometry::Codemasters => stem.push_str("-codemasters-8k.srm"),
            SramGeometry::Sg(wiring) => {
                let (start, bytes, aperture) = wiring.ram();
                let _ = write!(stem, "-{start:04x}-{aperture:x}-{bytes:x}.srm");
            }
        }
        stem
    }

    #[must_use]
    pub fn persisted_save(&self) -> &[u8] {
        &self.staging.saves.persisted
    }

    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        self.staging.saves.offer()
    }

    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.staging.saves.acknowledge(id, ack)
    }
}

use alloc::string::String;
use core::num::NonZeroU64;
use top_core::{
    System,
    lynx::LynxExt,
    sms::{GgPair, GgPairExt},
};

use crate::{GgLinkOptions, GgPairBoard, GgPairSession, GgSeat};

pub(crate) struct PairSaves([SaveRam; 2]);

impl PairSaves {
    pub(crate) fn new(system: &System<GgPair>, create_b: bool) -> Self {
        let mut saves = GgSeat::ALL.map(|seat| SaveRam::new(pair_bytes(system, seat)));
        saves[GgSeat::B as usize].create_on_confirmation = create_b;
        Self(saves)
    }

    pub(crate) fn confirm(&mut self, system: &System<GgPair>) {
        for seat in GgSeat::ALL {
            self.0[seat as usize].confirm(pair_bytes(system, seat));
        }
    }
}

fn pair_bytes(system: &System<GgPair>, seat: GgSeat) -> &[u8] {
    system.gg_battery_save(seat).map_or(&[], |save| save.bytes)
}

fn pair_filename(key: crate::SmsSaveKey, seat: GgSeat) -> String {
    let name = crate::SmsSession::battery_filename(key);
    match seat {
        GgSeat::A => name,
        GgSeat::B => format!("{}-link-b.srm", name.strip_suffix(".srm").unwrap_or(&name)),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GgPairBootError<E> {
    Machine(top_core::StateError),
    Read {
        seat: GgSeat,
        filename: String,
        error: E,
    },
    Save {
        seat: GgSeat,
        filename: String,
        error: top_core::StateError,
    },
}

impl GgPairSession {
    /// Boot with the host's read-only battery store. B inherits its own cart's
    /// standalone image only when the derived slot is absent.
    ///
    /// # Errors
    /// Refuses incompatible boards, unreadable store entries or invalid save lengths.
    pub fn boot<E>(
        [a, b]: [GgPairBoard<'_>; 2],
        options: GgLinkOptions,
        instance: NonZeroU64,
        mut read: impl FnMut(&str) -> Result<Option<Vec<u8>>, E>,
    ) -> Result<Self, GgPairBootError<E>> {
        // Explicit initial images can also be supplied by a fixture or a host
        // with preloaded storage. They take the place of reading that seat.
        let supplied = [a.save.is_some(), b.save.is_some()];
        let mut system =
            System::gg_pair_boot([a, b], options, instance).map_err(GgPairBootError::Machine)?;
        let keys = GgSeat::ALL.map(|seat| system.gg_battery_save(seat).map(|save| save.key));
        let mut create_b = false;
        for seat in GgSeat::ALL {
            let i = seat as usize;
            let Some(key) = keys[i].filter(|_| !supplied[i]) else {
                continue;
            };
            let name = pair_filename(key, seat);
            let mut load = |name: &str| {
                read(name).map_err(|error| GgPairBootError::Read {
                    seat,
                    filename: name.into(),
                    error,
                })
            };
            let data = load(&name)?;
            let (filename, seed) = if seat == GgSeat::B && data.is_none() {
                create_b = true;
                let normal = pair_filename(key, GgSeat::A);
                let seed = if keys[0] == Some(key) {
                    Some(pair_bytes(&system, GgSeat::A).to_vec())
                } else {
                    load(&normal)?
                };
                (normal, seed)
            } else {
                (name, data)
            };
            if let Some(seed) = seed {
                system
                    .gg_import_initial_save(seat, &seed)
                    .map_err(|error| GgPairBootError::Save {
                        seat,
                        filename,
                        error,
                    })?;
            }
        }
        Ok(Self::with_pair_system(system, create_b))
    }

    /// Stable filename for a seat's writable slot.
    #[must_use]
    pub fn battery_save_filename(&self, seat: GgSeat) -> Option<String> {
        Some(pair_filename(self.system.gg_battery_save(seat)?.key, seat))
    }

    /// Last acknowledged image for this slot, or its initial in-memory seed.
    #[must_use]
    pub fn persisted_save(&self, seat: GgSeat) -> &[u8] {
        &self.saves.0[seat as usize].persisted
    }

    pub fn save_write(&mut self, seat: GgSeat) -> Option<&SaveWrite> {
        self.saves.0[seat as usize].offer()
    }

    pub fn acknowledge_save(&mut self, seat: GgSeat, id: u64, ack: WriteAck) -> bool {
        self.saves.0[seat as usize].acknowledge(id, ack)
    }

    /// Confirm both battery images at the most recently completed retained
    /// or replayed cut. A rollback host calls this after accepting a replay.
    pub fn confirm_battery(&mut self) -> bool {
        if self.presentation.confirmable_cut.take() != Some(self.cut()) {
            return false;
        }
        self.saves.confirm(&self.system);
        true
    }
}
impl<const PEER: bool> NativeSession<top_core::S32xProfile<false, true, PEER>> {
    #[must_use]
    pub fn persisted_save(&self) -> &[u8] {
        &self.staging.saves.persisted
    }

    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        self.staging.saves.offer()
    }

    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.staging.saves.acknowledge(id, ack)
    }

    /// Replace the cartridge's persistent image, whole.
    /// # Errors
    /// Refuses integrity mode after the initial load, or an image whose
    /// length is not the save device's. A machine inside an
    /// unfinished run answers `EditError::State`; import again after the run.
    pub fn import_save(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), top_core::EditError<top_core::cartridge::CartError>> {
        if self.integrity_gate.forced && self.next_index != 0 {
            return Err(top_core::EditError::Rejected(
                top_core::cartridge::CartError::NoNativeInterface,
            ));
        }
        self.system.import_save(bytes)?;
        if self.next_index != 0 {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_gate.forced
    }

    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
    }
}

#[cfg(test)]
#[path = "../tests/support/cd_bram.rs"]
mod cd_bram_tests;

/// Independent raw save files of a Lynx cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxSaveStore {
    Eeprom,
    Nvram,
}

impl LynxSaveStore {
    const fn index(self) -> usize {
        match self {
            Self::Eeprom => 0,
            Self::Nvram => 1,
        }
    }
}

pub(crate) struct LynxSaves {
    stores: [SaveRam; 2],
    staged_generation: Option<u64>,
}

impl LynxSaves {
    pub(crate) fn new(system: &top_core::System<top_core::lynx::Lynx>) -> Self {
        Self {
            stores: [
                SaveRam::new(system.lynx_eeprom_bytes().unwrap_or_default()),
                SaveRam::new(&system.lynx_nvram_bytes()),
            ],
            staged_generation: None,
        }
    }

    pub(crate) fn stage(&mut self, system: &mut top_core::System<top_core::lynx::Lynx>) {
        if system.lynx_dirty_generation() != self.staged_generation
            && let Some(snapshot) = system.lynx_durable_snapshot()
        {
            if let Some(eeprom) = snapshot.eeprom {
                self.stores[0].confirm(&eeprom);
            }
            if let Some(nvram) = snapshot.nvram {
                self.stores[1].confirm(&nvram);
            }
            self.staged_generation = Some(snapshot.generation);
        }
        self.confirm_flushed(system);
    }

    pub(crate) fn matches(&self, system: &top_core::System<top_core::lynx::Lynx>) -> bool {
        self.stores[0].confirmed == system.lynx_eeprom_bytes().unwrap_or_default()
            && self.stores[1].confirmed.as_slice() == system.lynx_nvram_bytes().as_ref()
    }

    /// After a rewind inside one launch, align the host's images with the
    /// restored cartridge state and keep saves attached.
    pub(crate) fn confirm_restored(&mut self, system: &mut top_core::System<top_core::lynx::Lynx>) {
        self.stores[0].confirm(system.lynx_eeprom_bytes().unwrap_or_default());
        self.stores[1].confirm(&system.lynx_nvram_bytes());
        self.staged_generation = system.lynx_dirty_generation();
        self.confirm_flushed(system);
    }

    fn confirm_flushed(&mut self, system: &mut top_core::System<top_core::lynx::Lynx>) {
        if let Some(generation) = self.staged_generation
            && self
                .stores
                .iter()
                .all(|store| store.pending.is_none() && store.persisted == store.confirmed)
            && system.lynx_confirm_saved(generation)
        {
            self.staged_generation = None;
        }
    }
}

impl crate::LynxSession {
    /// Last acknowledged on-disk bytes for this store.
    #[must_use]
    pub fn persisted_save(&self, store: LynxSaveStore) -> &[u8] {
        &self.saves.stores[store.index()].persisted
    }

    /// An immutable write offer staged by a completed, retained field.
    pub fn save_write(&mut self, store: LynxSaveStore) -> Option<&SaveWrite> {
        self.saves.stores[store.index()].offer()
    }

    /// Acknowledge one file independently. Failed offers remain retryable even
    /// after an external state load detaches the live cartridge.
    pub fn acknowledge_save(&mut self, store: LynxSaveStore, id: u64, ack: WriteAck) -> bool {
        let accepted = self.saves.stores[store.index()].acknowledge(id, ack);
        if accepted && !self.detached && !self.speculative {
            self.saves.confirm_flushed(&mut self.system);
        }
        accepted
    }
}
