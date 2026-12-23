// SPDX-License-Identifier: MPL-2.0
//! Confirmed profile images and the host write boundary (ADR-0026 D6).

use alloc::{string::String, vec};
use core::num::NonZeroU64;
use top_core::{
    System,
    tdo::{
        NVRAM_LEN, Tdo, TdoBootError, TdoConfig, TdoDisc, TdoFirmware, TdoFrameDisposition,
        TdoProfile, prelude::*,
    },
};
use top_host_api::{EventError, StateError};

use super::TdoSession;
use crate::{SaveWrite, WriteAck, persistence::SaveRam, state::positional_error};

pub use top_core::tdo::TdoNvramProfiles;

/// Canonical name of the raw profile-wide `LinkedMem` disk.
#[must_use]
pub fn tdo_nvram_filename(profile: TdoProfile) -> String {
    let model = match profile {
        TdoProfile::Fz1Usa => "fz1-usa",
        TdoProfile::Fz1Japan => "fz1-japan",
        TdoProfile::Fz1Europe => "fz1-europe",
        TdoProfile::Fz10UsaEarly => "fz10-usa-early",
        TdoProfile::Fz10EuropeAnvil => "fz10-europe-anvil",
        TdoProfile::Fz10JapanAnvil => "fz10-japan-anvil",
        TdoProfile::GoldStarGdo101mUsa => "gdo101m-usa",
        TdoProfile::SanyoTryJapan => "sanyo-try-japan",
    };
    alloc::format!("tdo-{model}.nvram")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoNvramStatus {
    Attached,
    Detached,
    Conflict,
}

/// Launch failures, reported before a runtime session can take writes.
#[derive(Debug)]
pub enum TdoLaunchError {
    Boot(TdoBootError),
    Nvram(StateError),
}

impl core::fmt::Display for TdoLaunchError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Boot(error) => error.fmt(out),
            Self::Nvram(error) => write!(out, "Could not seed 32 KiB of 3DO NVRAM: {error:?}"),
        }
    }
}

impl core::error::Error for TdoLaunchError {}

pub(super) fn power_on(
    config: TdoConfig,
    firmware: TdoFirmware,
    disc: Option<TdoDisc>,
    instance: NonZeroU64,
    profiles: &TdoNvramProfiles,
) -> Result<System<Tdo>, TdoLaunchError> {
    let Some(disc) = disc else {
        return profiles
            .power_on(config, firmware, instance)
            .map_err(TdoLaunchError::Boot);
    };
    let mut system = System::<Tdo>::tdo_power_on_with_disc(config, firmware, disc, instance)
        .map_err(TdoLaunchError::Boot)?;
    if let Some(image) = profiles.image(config.profile) {
        seed_mounted(&mut system, image).map_err(TdoLaunchError::Nvram)?;
    }
    Ok(system)
}

fn seed_mounted(system: &mut System<Tdo>, image: &[u8]) -> Result<(), StateError> {
    // TDOB's Positional raw blocks end with NVRAM, MADAM SAM and the drive
    // buffer, in that order. The disc-bound constructor owns the backing;
    // seed the SRAM via the native decoder so writes receive memory stamps.
    let mut scratch = system.state_scratch();
    let mut bytes = vec![0; system.tdo_positional_len()];
    system
        .tdo_save_positional(&mut bytes, &mut scratch)
        .map_err(positional_error)?;
    let end = bytes
        .len()
        .checked_sub(system.tdo_sam().len() + system.tdo_drive_buffer().len())
        .ok_or(StateError::Incompatible)?;
    let start = end.checked_sub(NVRAM_LEN).ok_or(StateError::Incompatible)?;
    let stored = bytes.get_mut(start..end).ok_or(StateError::Incompatible)?;
    if *stored != *system.tdo_nvram() || image.len() != NVRAM_LEN {
        return Err(StateError::Incompatible);
    }
    stored.copy_from_slice(image);
    system
        .tdo_load_positional(&bytes, &mut scratch)
        .map_err(positional_error)
}

pub(super) struct Nvram {
    profiles: TdoNvramProfiles,
    writer: SaveRam,
    status: TdoNvramStatus,
}

impl Nvram {
    pub(super) fn new(system: &System<Tdo>, mut profiles: TdoNvramProfiles) -> Self {
        let _ = profiles.finish_frame(system, TdoFrameDisposition::Confirmed);
        Self {
            profiles,
            writer: SaveRam::new(system.tdo_nvram()),
            status: TdoNvramStatus::Attached,
        }
    }

    pub(super) fn finish_frame(&mut self, system: &System<Tdo>, disposition: TdoFrameDisposition) {
        if self.status == TdoNvramStatus::Attached
            && self.profiles.finish_frame(system, disposition)
        {
            self.writer.confirm(system.tdo_nvram());
        }
    }

    pub(super) fn restore(&mut self, system: &System<Tdo>) {
        if self.status == TdoNvramStatus::Attached
            && self.profiles.image(system.tdo_config().profile) != Some(system.tdo_nvram())
        {
            self.status = TdoNvramStatus::Detached;
        }
    }

    pub(super) fn detach(&mut self) {
        if self.status == TdoNvramStatus::Attached {
            self.status = TdoNvramStatus::Detached;
        }
    }
}

impl TdoSession {
    #[must_use]
    pub const fn nvram_status(&self) -> TdoNvramStatus {
        self.nvram.status
    }

    /// Export the current working copy, including a detached timeline.
    #[must_use]
    pub fn export_nvram(&self) -> &[u8] {
        self.system.tdo_nvram()
    }

    /// The latest logical image acknowledged by the durable writer.
    #[must_use]
    pub fn persisted_nvram(&self) -> &[u8] {
        &self.nvram.writer.persisted
    }

    /// Offer confirmed bytes, including confirmed work predating a detach.
    pub fn nvram_write(&mut self) -> Option<&SaveWrite> {
        if self.nvram.status == TdoNvramStatus::Conflict {
            return None;
        }
        self.nvram.writer.offer()
    }

    /// Acknowledge the offered generation, or leave its bytes eligible for retry.
    pub fn acknowledge_nvram(&mut self, id: u64, ack: WriteAck) -> bool {
        self.nvram.writer.acknowledge(id, ack)
    }

    /// Close the durable writer after a host-side generation conflict.
    pub fn nvram_conflict(&mut self) {
        self.nvram.status = TdoNvramStatus::Conflict;
    }

    /// Cold boots the same console with its current profile's working image
    /// (or its confirmed image when attached). A detached writer stays detached.
    pub(super) fn reboot(&mut self) -> Result<(), EventError> {
        let config = self.system.tdo_config();
        let instance =
            NonZeroU64::new(self.instance.get().wrapping_add(1)).unwrap_or(NonZeroU64::MIN);
        let mut working = TdoNvramProfiles::default();
        let profiles = if self.nvram.status == TdoNvramStatus::Attached && !self.private {
            &self.nvram.profiles
        } else {
            let _ = working.import(config.profile, self.system.tdo_nvram());
            &working
        };
        let system = power_on(
            config,
            self.firmware.clone(),
            self.disc.clone(),
            instance,
            profiles,
        )
        .map_err(|_| EventError::Unsupported)?;
        self.install_reboot(system, instance);
        Ok(())
    }
}
