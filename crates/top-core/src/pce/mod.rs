// SPDX-License-Identifier: MPL-2.0
//! NEC PC Engine family.
//!
//! [`ld`] holds the `LaserActive` NEC PAC (LD-ROM²) contract.
//!
//! # Physical units
//!
//! | Unit or connector | Implementation | Attaches to | Kernel needed |
//! |---|---|---|---|
//! | Console board: CPU bus, work RAM, routing | `board`, `cpu_bus`, `decode`; `top_huc6280`, `top_pce::{decode, port, profile}` | | Assembly |
//! | Video (VDC, VCE; SuperGrafx second VDC and VPC) | `top_pce::video`, `top_huc6270` | console | No |
//! | Sound (PSG and mixer) | `top_pce::sound`, `top_hucpsg`, `top_audio::pce` | console | No |
//! | Card slot, `HuCard` and its mappers | `top_cart::pce::card` | console | No |
//! | Arcade Card | `top_cart::pce::card::arcade` | card slot, with a CD unit | No |
//! | Rear expansion connector | `expansion` | console | No, holds the CD drive |
//! | CD units, System Cards, backup and Super RAM | `top_pce::cd` | rear expansion, card slot | No |
//! | CD drive, CD-DA and ADPCM | `cd::{transport, playback, adpcm}` | CD unit | No, uses the disc types of `top_core` |
//! | Tennokoe 2 | `top_pce::tennokoe2` | rear expansion | No |
//! | Controller port, pads, mouse and tap | `top_pce::input` | console | No |
//! | Memory Base 128 | `top_pce::input::memory_base` | controller port, pass-through | No |
//! | `LaserActive` NEC PAC | `ld` | Mega LD player | No, uses the player and disc types of `top_core` |
//!
//! The kernel (`System`, `Execution`, `Composition`) is used by `board`,
//! `run`, `state`, `debug` and `debug::storage`, through its public interface
//! only: the methods of `System<Pce>` are the traits of [`prelude`], and
//! `board::owner` holds the key that changes a machine. The only other family used
//! is `mld`, for the player that the NEC PAC shares with the Sega PAC. The
//! disc types (`CdMedia`, `CdToc`, `Frame`, `CdRegion`) come from `mcd`
//! through the crate root.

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
mod ext;
mod run;
mod state;

// The units outside this crate, under the names the assembly uses.
use top_cart::pce::card as mapper;
use top_pce::{input, profile, sound, video};

pub use board::{Machine, Pce, PceAccessories, PceError, PceHostInput, PceSaveStore};
pub use debug::{
    PceCpuView, PcePeek, PcePsgView, PceRasterView, PceResolvedAddress, PceSpaceInfo, PceVideoByte,
    PceVideoView, PceVpcView,
};
pub use ext::{PceDebugExt, PceExt, PceRunExt, PceStateExt, PceStorageExt};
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
pub use top_pce::decode::PceSpace;
pub use video::PCE_BLANK;

/// The extension traits of `System<Pce>`, for a glob import.
pub mod prelude {
    pub use super::{PceDebugExt, PceExt, PceRunExt, PceStateExt, PceStorageExt};
}

#[cfg(test)]
mod tests;
