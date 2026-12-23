// SPDX-License-Identifier: MPL-2.0
//! NEC PC Engine family.
//!
//! `top_pce::ld` holds the `LaserActive` NEC PAC (LD-ROM²) contract.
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
//! | Rear expansion connector | `top_pce::expansion` | console | No, holds the CD drive |
//! | CD units, System Cards, backup and Super RAM | `top_pce::cd` | rear expansion, card slot | No |
//! | CD drive, CD-DA and ADPCM | `top_pce::cd`, with the disc types of `top_disc` | CD unit | No |
//! | Tennokoe 2 | `top_pce::tennokoe2` | rear expansion | No |
//! | Controller port, pads, mouse and tap | `top_pce::input` | console | No |
//! | Memory Base 128 | `top_pce::input::memory_base` | controller port, pass-through | No |
//! | `LaserActive` NEC PAC | `top_pce::ld`, with the player of `top_laseractive`; firmware rows in `ld` | `LaserActive` player | No |
//!
//! The kernel (`System`, `Execution`, `Composition`) is used by `board`,
//! `run`, `state`, `debug` and `debug::storage`, through its public interface
//! only: the methods of `System<Pce>` are the traits of [`prelude`], and
//! `board::owner` holds the key that changes a machine. No other
//! family's machine is used. The disc types (`CdMedia`, `CdToc`, `Frame`) are
//! those of `top_disc`, and the player that the NEC PAC shares with the Sega
//! PAC is `top_laseractive`. The one name from another family is `CdRegion` of
//! `top_mcd`, which the firmware rows in [`ld`] use.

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
mod ext;
mod run;
mod state;

// The units outside this crate, under the names the assembly uses.
use top_cart::pce::card as mapper;
use top_pce::{expansion, input, profile, sound, video};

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
