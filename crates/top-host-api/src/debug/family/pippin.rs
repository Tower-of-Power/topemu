// SPDX-License-Identifier: MPL-2.0
//! Pippin processor views (P-6). All three address spaces span 32 bits.
//! The program counter and listing use the instruction space. Data loads
//! and stores have their own translation enable, BAT pairs and TLB.

use crate::{AccessKind, AddressSpace, DebugError, Probe, SourceId};

pub const PIPPIN_CPU: SourceId = SourceId(0);
/// Effective instruction addresses, including execute protection.
pub const PIPPIN_INSTRUCTION: AddressSpace = AddressSpace(0);
/// Effective addresses as seen by a load.
pub const PIPPIN_DATA: AddressSpace = AddressSpace(1);
/// Physical bus addresses after translation.
pub const PIPPIN_PHYSICAL: AddressSpace = AddressSpace(2);

/// How the processor looked up this address, even on a fault.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinPath {
    Real,
    /// A valid block matched before the segment lookup.
    Block,
    /// Raw segment register, including the protection keys and VSID.
    Segment(u32),
}

/// Why an effective address has no usable physical translation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PippinFault {
    Protection,
    NoExecute,
    DirectStore,
    /// The software refill handler's vector offset, replacement way,
    /// comparison word and primary and secondary page table addresses.
    Miss {
        vector: u32,
        way: bool,
        compare: u32,
        hashes: [u32; 2],
    },
}

/// The result of translation alone. A mapped address can still be a hole
/// or a device for which the probe has no safe memory view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PippinTranslation {
    pub effective: u32,
    pub access: AccessKind,
    pub path: PippinPath,
    pub physical: Result<u32, PippinFault>,
}

pub trait PippinProbeExt: Probe {
    /// Inspect an instruction fetch, load or store at the current privilege.
    /// No bus access, exception entry or change of TLB replacement state.
    fn pippin_translation(&self, effective: u32, access: AccessKind) -> PippinTranslation;
}

/// The translation view is read-only. CPU rules use the shared probe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PippinCommand {}

impl PippinCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// # Errors
    /// No family-specific commands are defined.
    pub fn apply(self, _probe: &mut dyn PippinProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
