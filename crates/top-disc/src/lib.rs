// SPDX-License-Identifier: MPL-2.0
//! Normalized CD media contract, shared by every CD-based machine.
//!
//! The host's disc importer builds these types and the emulated drives read
//! them. The crate sits below machine assembly: it knows no console, no
//! scheduler and no container format, and it performs no I/O itself.
//!
//! - [`CdMedia`]: immutable timeline, identity and frame provider of one disc.
//!   A host provider implements [`FrameSource`].
//! - [`CdLayout`]: optional session, track and index extents.
//! - [`cdrom`]: Mode 1 error detection and correction, and the sector
//!   provenance used for disc protection ([`SectorEvidence`]).
//! - [`iso9660`]: primary volume, root-file discovery and directory tree.
//!
//! [`MediaFault`] describes a host failure. It is never guest data and never
//! part of serialized machine state.
//!
//! Positions are absolute 75 Hz frames that include the 150-frame MSF bias.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cdrom;
pub mod iso9660;
mod layout;
mod media;

pub use cdrom::{
    EvidenceHasher, IndexEvidence, MainChannelEvidence, SectorEvidence, SectorEvidenceSource,
    SubcodeEvidence, q_position_index,
};
pub use layout::{CdIndex, CdLayout, CdRawStatus, CdSession, CdTrackExtent};
pub use media::{CdMedia, CdSector, CdToc, CdTrack, Frame, FrameSource, MediaFault, SectorKind};
