// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 host cartridge launch and seed selection.

use std::{io, num::NonZeroU64};

use top_core::{
    a5200::{Config, Error, FirmwareRole},
    cartridge::a5200::{ResolveError, Scheme, resolve},
};
use top_session::{A5200Seed, A5200Session};

#[derive(Debug)]
pub enum LaunchError {
    Cartridge(ResolveError),
    Machine(Error),
}

/// Resolve once, then mount the normalized payload with its concrete mapper.
///
/// # Errors
/// Returns typed cartridge, firmware or core errors before publishing a session.
pub fn boot_session(
    image: &[u8],
    scheme: Option<Scheme>,
    config: Config,
    role: FirmwareRole,
    firmware: Option<&[u8]>,
    seed: A5200Seed,
    instance: NonZeroU64,
) -> Result<A5200Session, LaunchError> {
    let resolved = resolve(image, scheme).map_err(LaunchError::Cartridge)?;
    A5200Session::boot(&resolved, config, role, firmware, seed, instance)
        .map_err(LaunchError::Machine)
}

/// Draw a seed before constructing or advancing the machine.
///
/// # Errors
/// Returns an error if the operating system cannot provide entropy.
pub fn fresh_seed() -> io::Result<A5200Seed> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(A5200Seed::Host(u64::from_le_bytes(bytes)))
}
