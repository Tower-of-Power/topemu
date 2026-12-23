// SPDX-License-Identifier: MPL-2.0
//! Passive diagnostics for the PC Engine family.

use alloc::vec::Vec;

use super::ProfileAddress;
use crate::Time;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceFaultKind {
    /// Controller read earlier than the typical settling interval in board quirk 10.
    PadSelectInterval,
    /// CPU palette write during active output. `HuC6260` quirk 2 and U-1631
    /// describe the possible palette contention; this does not predict snow.
    ActivePaletteWrite,
    /// An eligible external IRQ was sampled then withdrawn within a block
    /// transfer. `HuC6280` §§7–8 define the deferred acceptance and level pins.
    BlockIrqWithdrawn,
    /// CPU write to a VRAM word the board does not populate. `HuC6270` quirk 1:
    /// one PC Engine VDC has $8000 words and drops writes above them.
    UnpopulatedVramWrite,
    /// CPU data access to a physical bank that is open on every board. Board
    /// quirk 3: such a read has a fixed fill in the emulator only.
    EmptyBank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceFault {
    pub kind: PceFaultKind,
    pub first: Time,
    pub last: Time,
    pub count: u64,
    pub instruction: Option<ProfileAddress>,
    /// Master clocks since the pin selection for a pad read, or from the
    /// first eligible sample to the first sample of withdrawal for IRQ.
    pub interval: Option<u64>,
    /// IRQ2 or IRQ1 in bits 0 or 1 for an external IRQ finding.
    pub source: Option<u8>,
    /// VRAM word address of the latest dropped write.
    pub vram: Option<u16>,
    /// Physical address of the latest access to an empty bank.
    pub physical: Option<u32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PceFaultsView {
    pub findings: Vec<PceFault>,
}
