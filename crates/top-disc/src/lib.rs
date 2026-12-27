// SPDX-License-Identifier: MPL-2.0
//! Normalized CD media contract, shared by every CD-based machine.
//!
//! The host's disc importer builds these types and the emulated drives read
//! them. The crate sits below machine assembly: it knows no console, no
//! scheduler and no container format, and it performs no I/O itself.
//!
//! - [`CdMedia`]: immutable timeline, identity and frame provider of one disc.
//!   A host provider implements [`FrameSource`].
//! - [`CdLayout`]: optional session, track and index extents, and an optional
//!   density map.
//! - [`cdrom`]: Mode 1 error detection and correction, and the sector
//!   provenance used for disc protection ([`SectorEvidence`]).
//! - [`mode2`]: Mode 2 sectors, their forms, detection, correction and
//!   scrambling, read from the raw bytes of a data frame.
//! - [`subchannel`]: the Q channel and the SBI and LSD sidecar files.
//! - [`LeadIn`] and [`DensityMap`]: lead-in properties and density areas.
//! - [`DiscSet`] and [`Lid`]: the discs of one title and changing them.
//! - [`iso9660`]: primary volume, root-file discovery and directory tree.
//! - [`open_gdi`] and [`open_chd`]: in-memory GD-ROM import. The crate still
//!   performs no I/O. Compressed CHD is refused.
//!
//! [`MediaFault`] describes a host failure. It is never guest data and never
//! part of serialized machine state.
//!
//! Positions are absolute 75 Hz frames that include the 150-frame MSF bias.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cdrom;
mod chd;
mod gdi;
pub mod hfs;
mod import;
pub mod iso9660;
mod layout;
mod lead_in;
mod media;
pub mod mode2;
mod set;
pub mod subchannel;

#[cfg(test)]
mod gdrom_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;

pub use cdrom::{
    EvidenceHasher, IndexEvidence, MainChannelEvidence, SectorEvidence, SectorEvidenceSource,
    SubcodeEvidence, q_position_index,
};
pub use chd::{GdChdTrack, gdrom_chd_layout, open_chd};
pub use gdi::{GdiTrack, gdi_layout, gdi_sector, open_gdi, parse_gdi};
pub use import::ImportError;
pub use import::{cook_mode1 as cook_gdrom_mode1, frames_to_msf as gdrom_msf};
pub use layout::{
    AreaToc, CD_LEAD_OUT_LIMIT, CdIndex, CdLayout, CdRawStatus, CdSession, CdTrackExtent,
    FAD_OFFSET, GD_LEAD_OUT_LIMIT, HIGH_DENSITY_START_FAD, MediaKind,
};
pub use lead_in::{Density, DensityArea, DensityMap, DiscType, LeadIn};
pub use media::{CdMedia, CdSector, CdToc, CdTrack, Frame, FrameSource, MediaFault, SectorKind};
pub use set::{DiscSet, Lid, LidAction, LidError};
