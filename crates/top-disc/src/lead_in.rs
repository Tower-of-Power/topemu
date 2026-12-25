// SPDX-License-Identifier: MPL-2.0
//! What a console learns from the lead-in, and the density areas of a disc.
//!
//! ## Overview
//!
//! The timeline of [`CdMedia`](crate::CdMedia) starts at absolute frame 0,
//! so it cannot hold the lead-in. [`LeadIn`] carries the two properties of
//! that area a console checks. [`DensityMap`] describes a disc whose areas
//! differ in recording density.
//!
//! ## Behaviour and quirks
//!
//! 1. **Disc type.** The table of contents entry with point `$A0` has the
//!    type in its seconds field: `$00` audio, CD-ROM and CD-i Ready, `$10`
//!    CD-i, `$20` CD-ROM XA and bridge discs. High confidence: \[1], and
//!    \[2] for the ready disc.
//! 2. **Wobble.** The groove of a `PlayStation` disc's lead-in is modulated
//!    with four characters. High confidence, \[1]. No image format records
//!    it. An importer that supplies one derives it from the disc's contents;
//!    how is the console family's matter.
//! 3. **Not part of the identity.** The identity and the digest of a
//!    `CdMedia` come from its sectors. A property here must follow from
//!    those sectors, so equal identities have equal lead-ins. A user's choice
//!    to accept any disc belongs to the machine's options.
//! 4. **Density.** A GD-ROM has a single-density area, a gap, and a
//!    high-density area. The map holds any ordered areas; addresses between
//!    them have no density.
//!
//! [`DensityMap`] attaches to [`CdLayout`](crate::CdLayout). A layout
//! without one still refuses a lead-out at or past frame 450,000. A layout
//! that declares a high-density area may reach the bound named on that type.
//!
//! ## References
//!
//! - \[1] psx-spx, "CDROM Subchannels" and "CDROM Protection -
//!   `SCEx` Strings". <https://psx-spx.consoledev.net/cdromformat/>
//! - \[2] *CD-i Ready* application note, Philips and Sony, October 1991
//!   (tentative). <https://icdia.co.uk/docs/>

use alloc::boxed::Box;

/// The disc type of the table of contents (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscType {
    /// Audio, CD-ROM, and CD-i Ready.
    Standard,
    Cdi,
    /// CD-ROM XA and bridge discs.
    Xa,
    /// An undefined value.
    Other(u8),
}

impl DiscType {
    #[must_use]
    pub const fn from_byte(value: u8) -> Self {
        match value {
            0x00 => Self::Standard,
            0x10 => Self::Cdi,
            0x20 => Self::Xa,
            _ => Self::Other(value),
        }
    }

    /// The seconds field of point `$A0`.
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        match self {
            Self::Standard => 0x00,
            Self::Cdi => 0x10,
            Self::Xa => 0x20,
            Self::Other(value) => value,
        }
    }
}

/// Properties of the lead-in. `None` means the importer does not know.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LeadIn {
    pub disc_type: Option<DiscType>,
    /// The four characters in the groove (quirk 2).
    pub wobble: Option<[u8; 4]>,
}

/// Recording density of an area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Density {
    Single,
    High,
}

/// One area, from `start` up to and without `end`, in absolute frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DensityArea {
    pub start: u32,
    pub end: u32,
    pub density: Density,
}

/// The density areas of a disc in ascending order (quirk 4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DensityMap(Box<[DensityArea]>);

impl DensityMap {
    /// Builds a map. `None` if there is no area, an area is empty, or two
    /// areas overlap or are out of order.
    #[must_use]
    pub fn new(areas: Box<[DensityArea]>) -> Option<Self> {
        let valid = !areas.is_empty()
            && areas.iter().all(|area| area.start < area.end)
            && areas.windows(2).all(|pair| pair[0].end <= pair[1].start);
        valid.then_some(Self(areas))
    }

    #[must_use]
    pub fn areas(&self) -> &[DensityArea] {
        &self.0
    }

    /// The area that holds an absolute frame, or `None` between areas.
    #[must_use]
    pub fn area_at(&self, frame: u32) -> Option<DensityArea> {
        let after = self.0.partition_point(|area| area.start <= frame);
        let area = self.0[..after].last()?;
        (frame < area.end).then_some(*area)
    }
}
