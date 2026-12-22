// SPDX-License-Identifier: MPL-2.0
//! NEC PC Engine family.
//!
//! [`ld`] holds the `LaserActive` NEC PAC (LD-ROM²) contract.
//!
//! # Physical units
//!
//! | Unit | Module | Attaches to |
//! |---|---|---|
//! | Console: CPU bus, work RAM, decode | `board`, `cpu_bus`, `decode` | |
//! | Video (VDC, VCE; SuperGrafx second VDC and VPC) | `video` | console |
//! | Sound (PSG and mixer) | `sound` | console |
//! | HuCard and its mappers | `mapper` | card slot |
//! | Arcade Card | `mapper::arcade` | card slot, with a CD unit |
//! | CD-ROM² units, System Cards, work and Super RAM | `cd`, `expansion` | rear expansion, card slot |
//! | Tennokoe 2 | `expansion::tennokoe2` | rear expansion |
//! | Pads, mouse, tap | `input` | controller port |
//! | Memory Base 128 | `input::memory_base` | controller port, pass-through |
//! | `LaserActive` NEC PAC | `ld` | Mega LD player |
//!
//! The kernel (`System`, `Execution`, `Composition`) is used by `board`,
//! `run`, `state`, `debug`, `debug::storage` and `input::view`. The only
//! other family used is `mld`, for the player that the NEC PAC shares with
//! the Sega PAC.

pub mod board;
pub mod cd;
pub mod ld;

pub use top_huc6280::{
    IRQ1_VECTOR, IRQ2_VECTOR, Mode as CpuMode, NMI_VECTOR, Opcode as CpuOpcode, Read as PceRead,
    Registers as PceRegisters, TIMER_VECTOR, opcode as cpu_opcode, translate as cpu_translate,
};
pub use top_hucpsg::{ChannelView as PcePsgChannel, NoiseView as PcePsgNoise};

mod cpu_bus;
mod debug;
mod decode;
mod expansion;
mod input;
mod mapper;
mod profile;
mod run;
mod sound;
mod state;
mod video;

pub use board::{Machine, Pce, PceAccessories, PceError, PceHostInput, PceSaveStore};
pub use debug::{
    PceCpuView, PcePeek, PcePsgView, PceRasterView, PceResolvedAddress, PceSpaceInfo, PceVideoByte,
    PceVideoView, PceVpcView,
};
pub use decode::PceSpace;
pub use input::view::{PceControllerView, PceMouseView, PceSlotView};
pub use input::{
    PceButtons, PceController, PceDevice, PceDeviceInput, PcePad3Switch, PcePad6Mode, PceTurbo,
};
pub use mapper::arcade::{PceArcadePort, PceArcadeView};
pub use profile::{PceBase, PceMapper, PceProfile, PceRegion, PceRevision};
pub use run::PceInspectExt;
pub use state::PceFileTools;
pub use top_bus::pce_observe::{
    AccessSample as PceAccessSample, Address as PceAddress, BankAddress as PceBankAddress,
    CaptureDetail as PceCaptureDetail, CpuSample as PceCpuSample, PceFact, PceObservation,
    StorageByte, TransferPhase, VdcLine, VideoOwner,
};
pub use video::PCE_BLANK;

#[cfg(test)]
mod tests;
