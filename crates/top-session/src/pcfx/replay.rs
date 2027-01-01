// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a PC-FX session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing.

use alloc::{boxed::Box, vec::Vec};
use top_core::pcfx::PcfxPortDevice;

use super::PcfxSession;
use crate::MediumIdentity;

/// What the console was switched on with, apart from its media. A power cycle
/// does not change it: a movie holds the power cycle itself.
pub(super) struct Start {
    pub(super) ports: [PcfxPortDevice; 2],
    pub(super) first: u8,
    /// The backup memories that did not start freshly formatted, in the order
    /// of [`PcfxSaveStore::ALL`](top_core::pcfx::PcfxSaveStore::ALL).
    pub(super) saves: [Option<Box<[u8]>>; 2],
}

/// What a session was started from, enough to start it again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PcfxMovieMedia {
    pub bios: MediumIdentity,
    /// The fingerprint and the last sector of each disc, in tray order.
    pub discs: Vec<([u8; 32], u32)>,
    /// The files of a direct upload, in order.
    pub program: Vec<MediumIdentity>,
    /// The disc in the tray at power-on, not the one there now. `None` without
    /// discs.
    pub first: Option<u8>,
    /// The devices in the ports at power-on, not those there now.
    pub ports: [PcfxPortDevice; 2],
    /// The backup memories at power-on, in the order of
    /// [`PcfxSaveStore::ALL`](top_core::pcfx::PcfxSaveStore::ALL). `None` for a
    /// memory that was freshly formatted or is not fitted.
    pub saves: [Option<Box<[u8]>>; 2],
}

impl PcfxSession {
    /// Digest of the layout of the saved state.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// `None` for a board that the caller built, and for a disc without a
    /// fingerprint, which no file can be checked against.
    #[must_use]
    pub fn movie_media(&self) -> Option<PcfxMovieMedia> {
        let start = self.start.as_ref()?;
        let identity = |(sha256, bytes)| MediumIdentity { sha256, bytes };
        let discs = self
            .discs
            .iter()
            .map(|disc| Some((disc.fingerprint()?, disc.lead_out())))
            .collect::<Option<Vec<_>>>()?;
        let program = self.system.pcfx_program();
        Some(PcfxMovieMedia {
            bios: identity(self.system.pcfx_bios_identity()),
            first: (!discs.is_empty()).then_some(start.first),
            discs,
            program: program.map_or_else(Vec::new, |program| {
                program.files().iter().copied().map(identity).collect()
            }),
            ports: start.ports,
            saves: start.saves.clone(),
        })
    }

    /// The part of this machine that no movie can describe, by its name.
    #[must_use]
    pub fn unrecordable_part(&self) -> Option<&'static str> {
        let unnamed = self.discs.iter().any(|disc| disc.fingerprint().is_none());
        unnamed.then_some("a disc without a fingerprint")
    }
}
