// SPDX-License-Identifier: MPL-2.0
//! # Apple Pippin physical bus observation
//!
//! ## Overview
//!
//! The 603 and the eleven DMA channels share the board's address space.
//! A debugger sees the transfers these masters make, including descriptor
//! traffic. There is no second read of a device and no trace in saved state.
//!
//! ## Register / port map
//!
//! Each event carries the physical address and its decode at that access
//! (\[1], reference). In particular, the I/O controller moves with its PCI
//! base. A RAM offset identifies the backing byte even through an alias.
//! The processor's PC is effective. DMA has no originating instruction.
//!
//! ## Behaviour and quirks
//!
//! 1. The stamp is the start of the part, in Pippin ticks (\[2], choice).
//!    Ties are in completion order. Channels run in ascending order before
//!    the processor. A control write can itself flush a channel, whose
//!    status and residual stores complete before the control write returns
//!    (\[3], reference).
//! 2. Data is in bus order, lowest address most significant, even for
//!    little-endian registers and descriptors. A doubleword within a page is
//!    one transfer. A page crossing split by the 603 gives one event per
//!    byte (\[4], model).
//! 3. A transfer error reaches the master and is observable. A refusal
//!    stops before the part, so none of its transfers survive the cut.
//!    See [`crate::PippinExt::pippin_refused`] for the refused operation.
//!    Internal activity such as scan-out does not use this bus interface.
//!
//! ## Known unknowns
//!
//! - U-5025: unanswered cycles and writes to ROM.
//! - U-5058: bus occupancy and arbitration of DMA channels.
//!
//! ## References
//!
//! - \[1] `crates/top-pippin/src/lib.rs:22-68`, memory map and sources.
//! - \[2] `docs/adr/0058-pippin-family.md:156-192`, tie revision 1.
//! - \[3] `crates/top-pippin/src/dma.rs:35-68,279-324,367-437`.
//! - \[4] `crates/top-ppc/src/bus.rs:2-25`, `crates/top-ppc/src/exec.rs:659-763`.

pub use top_awacs::Register as AwacsRegister;
pub use top_mesh::Direction as MeshDirection;
pub use top_pippin::{
    dma::{Direction as DmaDirection, register as dma_register},
    interrupt,
    map::{Region, Unit},
    video::Timing as VideoTiming,
};
pub use top_ppc::{
    Access, BusFault, Cpu, Exception, Fault, Size, disassemble,
    exception::isi,
    mmu::bat_lookup,
    reg::{PVR_603_VERSION, msr},
};
use top_time::Time;

use crate::Master;

mod history;
pub use history::{Event, EventKind, History};

#[cfg(test)]
#[path = "observe_tests.rs"]
mod tests;

/// Last transaction dispatched by Cuda, including auto-polls. The data
/// crossed the bus in either direction. Observing it issues no new Talk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdbTransaction {
    pub at: Time,
    pub command: u8,
    pub(crate) data: Option<top_adb::Data>,
    pub service_request: bool,
}

impl AdbTransaction {
    /// Talk reply or Listen payload, empty if the transaction had no data.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.data.as_ref().map_or(&[], top_adb::Data::as_slice)
    }
}

/// One transfer as seen on the physical bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusEvent {
    pub at: Time,
    pub master: Master,
    /// Effective instruction address for the processor, absent for DMA.
    pub pc: Option<u32>,
    pub address: u32,
    pub region: Region,
    pub size: Size,
    pub transfer: Transfer,
}

/// Data on the selected lanes, right justified. A failed read has no data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transfer {
    Fetch(Result<u32, BusFault>),
    Read(Result<u64, BusFault>),
    Write {
        value: u64,
        result: Result<(), BusFault>,
    },
}

impl Transfer {
    pub(crate) fn read(kind: Access, result: Result<u64, BusFault>) -> Self {
        if kind == Access::Fetch {
            Self::Fetch(result.map(|word| word as u32))
        } else {
            Self::Read(result)
        }
    }

    pub(crate) fn write(size: Size, value: u64, result: Result<(), BusFault>) -> Self {
        let mask = u64::MAX >> (64 - 8 * size.bytes());
        Self::Write {
            value: value & mask,
            result,
        }
    }
}

/// Use one callback type for every unobserved run so the 603 and DMA loops
/// have a single unobserved instantiation.
pub(crate) fn ignore(_: BusEvent) {}

/// A board accessed directly has no processor part to report.
pub(crate) trait Trace {
    fn push(&mut self, _: Master, _: u32, _: Region, _: Size, _: Transfer) {}
}

impl Trace for () {}

/// All masters use the same stamp, even for stores inside a control write.
pub(crate) struct Part<F> {
    pub at: Time,
    pub pc: u32,
    pub record: F,
}

impl<F: FnMut(BusEvent)> Trace for Part<F> {
    fn push(
        &mut self,
        master: Master,
        address: u32,
        region: Region,
        size: Size,
        transfer: Transfer,
    ) {
        (self.record)(BusEvent {
            at: self.at,
            master,
            pc: (master == Master::Processor).then_some(self.pc),
            address,
            region,
            size,
            transfer,
        });
    }
}
