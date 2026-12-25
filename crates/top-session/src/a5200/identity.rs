// SPDX-License-Identifier: MPL-2.0
//! Cold-start Atari 5200 identity and seed values (ADR-0036 §§6–8, ADR-0042 §2.13).

use top_core::{
    a5200::{Config, FirmwareRole, prelude::*},
    cartridge::a5200::Provenance,
};
use top_host_api::StateError;
use top_state::file::{DEFAULT_SEED, FillProfile, PowerOn};

use super::A5200Session;
use crate::state::positional_error;

/// Field-cut convention for Atari 5200 movies and peer identities.
pub const A5200_FRAME_CUT: u8 = 1;
const INPUT_FORMAT: u8 = 1;

/// Power-on seed source recorded in a cold boot identity or movie manifest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A5200Seed {
    #[default]
    Default,
    Host(u64),
    User(u64),
}

impl A5200Seed {
    #[must_use]
    pub const fn value(self) -> u64 {
        match self {
            Self::Default => DEFAULT_SEED,
            Self::Host(seed) | Self::User(seed) => seed,
        }
    }

    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Host(_) => 1,
            Self::User(_) => 2,
        }
    }

    #[must_use]
    pub const fn from_parts(tag: u8, value: u64) -> Option<Self> {
        match (tag, value) {
            (0, DEFAULT_SEED) => Some(Self::Default),
            (1, seed) => Some(Self::Host(seed)),
            (2, seed) => Some(Self::User(seed)),
            _ => None,
        }
    }

    /// Decode the ten-byte `power` boot value into `config.power` and the seed source.
    #[must_use]
    pub fn decode_power(config: &mut Config, bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 10 {
            return None;
        }
        let profile = if bytes[0] == FillProfile::Seeded as u8 {
            FillProfile::Seeded
        } else if bytes[0] == FillProfile::Zeros as u8 {
            FillProfile::Zeros
        } else if bytes[0] == FillProfile::Ones as u8 {
            FillProfile::Ones
        } else {
            return None;
        };
        let value = u64::from_be_bytes([
            bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9],
        ]);
        let seed = Self::from_parts(bytes[1], value)?;
        config.power = PowerOn {
            profile,
            seed: seed.value(),
        };
        Some(seed)
    }

    pub(super) const fn is_user(self) -> bool {
        matches!(self, Self::User(_))
    }
}

/// Machine fingerprint, initial state and protocol conventions for peers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A5200Identity {
    pub fingerprint: [u8; 16],
    pub initial_digest: u64,
    /// Absent in legacy v1 peer identities, whose fingerprint still pins role and BIOS bytes.
    pub firmware: Option<(FirmwareRole, [u8; 32])>,
    pub provenance: Provenance,
    pub seed: A5200Seed,
    pub frame_cut: u8,
    pub input_format: u8,
}

impl A5200Session {
    /// # Errors
    /// Refuses a non-cold or already modified state.
    pub fn boot_identity(&mut self) -> Result<A5200Identity, StateError> {
        self.integrity_gate
            .check_entry(self.cut().edge)
            .map_err(|_| StateError::Refused)?;
        let initial_digest = self
            .system
            .state_hash(&mut self.staging.hash_scratch, &mut self.staging.hash_cache)
            .map_err(positional_error)?;
        Ok(A5200Identity {
            fingerprint: self.system.a5200_fingerprint(),
            initial_digest,
            firmware: Some((self.staging.firmware, self.system.a5200_bios_sha256())),
            provenance: self.staging.provenance,
            seed: self.staging.seed,
            frame_cut: A5200_FRAME_CUT,
            input_format: INPUT_FORMAT,
        })
    }

    #[must_use]
    pub const fn config(&self) -> Config {
        self.staging.config
    }

    #[must_use]
    pub const fn firmware_role(&self) -> FirmwareRole {
        self.staging.firmware
    }

    #[must_use]
    pub const fn provenance(&self) -> Provenance {
        self.staging.provenance
    }

    #[must_use]
    pub const fn catalogued(&self) -> bool {
        self.staging.catalogued
    }

    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// Ten-byte `power` boot value: `FillProfile as u8`, seed tag, and big-endian seed.
    #[must_use]
    pub const fn power_bytes(&self) -> [u8; 10] {
        let seed = self.staging.seed.value().to_be_bytes();
        [
            self.staging.config.power.profile as u8,
            self.staging.seed.tag(),
            seed[0],
            seed[1],
            seed[2],
            seed[3],
            seed[4],
            seed[5],
            seed[6],
            seed[7],
        ]
    }
}
