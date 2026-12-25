// SPDX-License-Identifier: MPL-2.0
//! Host-owned PC Engine save stores (ADR-0033, Shared save ownership).

use alloc::{format, string::String};

use top_core::pce::{PceBase, PceError, PceRegion, PceSaveStore, cd::CdUnit, prelude::*};
use top_host_api::{
    Effect, EffectKind, Message, MessageLevel, MessageTarget, MessageType, SourceId,
};

use crate::{SaveWrite, WriteAck, persistence::SaveRam};

use super::PceSession;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceSaveDetachReason {
    UserRestore,
    CompetingWriter,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceSaveDetach {
    pub store: PceSaveStore,
    pub reason: PceSaveDetachReason,
    pub cut: top_host_api::Time,
}

pub(super) struct Store {
    pub image: SaveRam,
    pub detached: Option<PceSaveDetach>,
    notice_pending: bool,
}

impl Store {
    pub fn new(bytes: &[u8]) -> Self {
        Self {
            image: SaveRam::new(bytes),
            detached: None,
            notice_pending: false,
        }
    }
}

/// The file a store of this hardware is named after. `unit` is the CD drive,
/// or `None` for a `HuCard` machine, whose backup RAM is the Tennokoe 2.
#[must_use]
pub fn pce_save_filename(
    base: PceBase,
    region: PceRegion,
    unit: Option<CdUnit>,
    store: PceSaveStore,
) -> String {
    match store {
        PceSaveStore::TennokoeBank => "pce-tennokoe-bank.srm".into(),
        PceSaveStore::MemoryBase => "pce-memory-base-128.srm".into(),
        PceSaveStore::Bram => {
            let console = match base {
                PceBase::PcEngine => "pce",
                PceBase::TurboGrafx16 => "tg16",
                PceBase::SuperGrafx => "sgx",
            };
            let region = match region {
                PceRegion::Japan => "jp",
                PceRegion::UnitedStates => "us",
            };
            let provider = match unit {
                None => "tennokoe2",
                Some(CdUnit::Ifu30) => "ifu30",
                Some(CdUnit::TurboGrafxCd) => "tg-cd",
                Some(CdUnit::SuperCd) => "super-cd",
                Some(CdUnit::Duo) => "duo",
            };
            format!("pce-bram-{console}-{provider}-{region}.srm")
        }
    }
}

/// Backup RAM belongs to the NEC PAC rather than a standalone Duo.
#[must_use]
pub fn pce_ld_bram_filename(region: PceRegion) -> String {
    let region = if region == PceRegion::Japan {
        "jp"
    } else {
        "us"
    };
    format!("pce-bram-laseractive-nec-{region}.srm")
}

impl PceSession {
    /// Filename for an installed physical store. The CD firmware and loaded
    /// media do not participate in this key.
    #[must_use]
    pub fn save_filename(&self, store: PceSaveStore) -> Option<String> {
        self.system.pce_save_image(store)?;
        let profile = self.profile();
        let board = self.system.pce_cd_board();
        if store == PceSaveStore::Bram
            && board.is_some_and(|board| board.firmware == top_core::pce::cd::FirmwareRole::NecPac)
        {
            return Some(pce_ld_bram_filename(profile.region));
        }
        let unit = board.map(|board| board.unit);
        Some(pce_save_filename(profile.base, profile.region, unit, store))
    }

    /// The current guest working bytes, including any private restored progress.
    #[must_use]
    pub fn export_save(&self, store: PceSaveStore) -> Option<&[u8]> {
        self.system.pce_save_image(store)
    }

    /// Import bytes at the current cut. A subsequent retained field can
    /// confirm them. Detached stores keep imported bytes private.
    ///
    /// # Errors
    /// Rejects absent devices and incorrect image lengths.
    pub fn import_save(&mut self, store: PceSaveStore, bytes: &[u8]) -> Result<(), PceError> {
        self.system.pce_import_save(store, bytes)?;
        self.save_confirmable = None;
        Ok(())
    }

    /// Replace a store with a file the player chose. The guest sees it at
    /// once and it is offered for writing without waiting for a field. A
    /// detached store refuses, since nothing of it reaches the file.
    ///
    /// # Errors
    /// Rejects absent devices, wrong lengths and detached stores.
    pub fn replace_save(&mut self, store: PceSaveStore, bytes: &[u8]) -> Result<(), PceError> {
        if self.save_detach(store).is_some() {
            return Err(PceError::SaveImage);
        }
        self.import_save(store, bytes)?;
        if let Some(save) = &mut self.saves[store as usize] {
            save.image.confirm(bytes);
        }
        Ok(())
    }

    /// Seed the guest and persistence baseline from a cold-opened image.
    ///
    /// # Errors
    /// Rejects absent devices, wrong lengths or a session past cold power.
    pub fn load_initial_save(&mut self, store: PceSaveStore, bytes: &[u8]) -> Result<(), PceError> {
        if self.cut().edge != 0
            || self.saves[store as usize]
                .as_ref()
                .is_some_and(|s| s.detached.is_some())
        {
            return Err(PceError::SaveImage);
        }
        self.import_save(store, bytes)?;
        self.saves[store as usize] = Some(Store::new(bytes));
        self.initial_saves[store as usize] = Some(bytes.to_vec());
        Ok(())
    }

    /// Primary mirror for a frontend `SAVE_RAM` export. The private working
    /// image is available separately through [`Self::export_save`].
    #[must_use]
    pub fn primary_save(&self, store: PceSaveStore) -> Option<&[u8]> {
        Some(&self.saves[store as usize].as_ref()?.image.confirmed)
    }

    /// Import the host-managed `SAVE_RAM` mirror before retained guest execution.
    /// For hosts that own durable storage. Detached sessions ignore updates.
    ///
    /// # Errors
    /// Rejects absent devices and wrong lengths.
    pub fn import_primary_save(
        &mut self,
        store: PceSaveStore,
        bytes: &[u8],
    ) -> Result<(), PceError> {
        if self.save_detach(store).is_some() || self.primary_save(store) == Some(bytes) {
            return Ok(());
        }
        self.import_save(store, bytes)?;
        self.saves[store as usize] = Some(Store::new(bytes));
        if self.cut().edge == 0 {
            self.initial_saves[store as usize] = Some(bytes.to_vec());
        }
        Ok(())
    }

    /// Confirm only a complete retained field or a replay the caller accepts.
    pub fn confirm_saves(&mut self) -> bool {
        if self.save_confirmable.take() != Some(self.cut()) {
            return false;
        }
        for store in PceSaveStore::ALL {
            if let Some(save) = &mut self.saves[store as usize]
                && save.detached.is_none()
                && let Some(bytes) = self.system.pce_save_image(store)
            {
                save.image.confirm(bytes);
            }
        }
        true
    }

    /// Immutable offer paired with its acknowledged base image.
    pub fn save_write(&mut self, store: PceSaveStore) -> Option<(&SaveWrite, &[u8])> {
        let save = self.saves[store as usize].as_mut()?;
        if save.detached.is_some() {
            return None;
        }
        save.image.offer_with_base()
    }

    pub fn acknowledge_save(&mut self, store: PceSaveStore, id: u64, ack: WriteAck) -> bool {
        self.saves[store as usize]
            .as_mut()
            .is_some_and(|save| save.image.acknowledge(id, ack))
    }

    #[must_use]
    pub fn save_detach(&self, store: PceSaveStore) -> Option<PceSaveDetach> {
        self.saves[store as usize].as_ref()?.detached
    }

    /// Keep a private working image when a different writer has taken over.
    pub fn detach_save_conflict(&mut self, store: PceSaveStore, primary: Option<&[u8]>) {
        if let Some(save) = &mut self.saves[store as usize] {
            let bytes = primary
                .filter(|bytes| bytes.len() == store.byte_len())
                .unwrap_or(&save.image.persisted);
            save.image.confirmed.copy_from_slice(bytes);
        }
        self.detach_save(store, PceSaveDetachReason::CompetingWriter);
    }

    fn detach_save(&mut self, store: PceSaveStore, reason: PceSaveDetachReason) {
        let cut = self.cut();
        if let Some(save) = &mut self.saves[store as usize]
            && save.detached.is_none()
        {
            save.detached = Some(PceSaveDetach { store, reason, cut });
            save.notice_pending = true;
        }
    }

    pub(super) fn check_restored_saves(&mut self, primary: [Option<&[u8]>; 3]) {
        for (store, primary) in PceSaveStore::ALL.into_iter().zip(primary) {
            if let Some(bytes) = primary
                && let Some(save) = &mut self.saves[store as usize]
            {
                save.image.confirmed.copy_from_slice(bytes);
                save.image.persisted.copy_from_slice(bytes);
            }
            if self.export_save(store) != self.primary_save(store) {
                self.detach_save(store, PceSaveDetachReason::UserRestore);
            }
        }
    }

    /// Take one pending notification for a UI, including while paused.
    pub fn take_save_detach(&mut self) -> Option<PceSaveDetach> {
        self.saves.iter_mut().flatten().find_map(|save| {
            if core::mem::take(&mut save.notice_pending) {
                save.detached
            } else {
                None
            }
        })
    }

    /// Take one notification rendered as a host effect.
    pub fn take_save_notice(&mut self) -> Option<Effect> {
        let detach = self.take_save_detach()?;
        let name = match detach.store {
            PceSaveStore::Bram => "Backup RAM",
            PceSaveStore::TennokoeBank => "Tennokoe Bank",
            PceSaveStore::MemoryBase => "Memory Base 128",
        };
        Some(Effect {
            time: detach.cut,
            source: SourceId(0),
            ordinal: detach.store as u16,
            kind: EffectKind::Message(Message {
                text: format!(
                    "{name} is private to this session. Its progress is kept in savestates. Reopen the console to resume the shared save."
                ),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        })
    }
}
