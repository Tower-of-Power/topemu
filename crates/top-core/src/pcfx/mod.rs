// SPDX-License-Identifier: MPL-2.0
//! NEC PC-FX (`pcfx`) — M-PCFX, epic #856.
//!
//! [Board map](board) and [video timing](huc6261) specify retail wiring.
//! ADR-0037 specifies the scheduler, compatibility identity and state paths.
//!
//! # Physical units
//!
//! Everything lives in this module until boards can compile outside `top-core`.
//!
//! | Unit | Module | Joined through |
//! |---|---|---|
//! | Console board: gate array, DRAM, BIOS, bus | [`board`], `bus`, `interrupt`, `timer` | Owns the slots below |
//! | V810 CPU | `top-v810` | `top_v810::Bus`, `top_v810::Memory` |
//! | Two `HuC6270` VDCs | `top-huc6270`, `vdc` | Board ports, dots into the encoder |
//! | `HuC6261` encoder and mixer | [`huc6261`], `video` | Board ports, layer lines |
//! | `HuC6272` KING | `top-huc6272`, `king` | Board ports, `ScsiBus`, `RainbowPort` |
//! | `HuC6271` Rainbow | `top-huc6271`, `rainbow` | `RainbowPort` |
//! | `HuC6230` `SoundBox` with its PSG | [`soundbox`], `top-hucpsg` | Board ports, ADPCM from KING |
//! | CD drive | `cd`, `top-scsi-cdrom` target | `ScsiBus` |
//! | Internal backup memory and FX-BMP card | `backup` | Backup window, card slot |
//! | Pads and mouse | `input` | Two controller ports |
//! | PC-FXGA card: `HuC6273` Aurora | `fxga`, `huexe`, `top-huc6273` | Bus claim, encoder lower input |
//!
//! `machine`, `state`, `frame`, `host`, `debug`, `events` and the store half
//! of `backup` are the assembly: they use `System` and the execution kernel.

mod backup;
pub mod board;
mod bus;
mod cd;
pub mod debug;
mod events;
mod frame;
mod fxga;
mod host;
pub mod huc6261;
mod huexe;
mod input;
mod interrupt;
mod king;
mod machine;
mod rainbow;
pub mod soundbox;
mod state;
mod timer;
mod vdc;
mod video;

pub use backup::PcfxSaveStore;
pub use cd::{
    BUFFER_ID as CD_BUFFER_ID, DriveState as PcfxDriveState, DriveView, Playback,
    SCHEMA as CD_SCHEMA, SECTOR_CLOCKS as CD_SECTOR_CLOCKS,
};
pub use debug::{
    CPU_EXCEPTION, FIELD_WRAP, IO, IRQ_LINES, MEMORY, PCFX_CPU_MASTER, PcfxRegisterEdit, PcfxTrace,
    PcfxTraceItem, PcfxVdc, PcfxVdcSpace, STRING_PROGRESS, VIDEO_TIMING,
};
pub use frame::{PcfxField, PcfxOutput};
pub use host::PcfxHostEvent;
pub use huexe::{HuExeError, HuExeProgram};
pub use input::PcfxPortDevice;
pub use machine::{
    Pcfx, PcfxBios, PcfxBiosError, PcfxBiosQualification, PcfxBiosRevision, PcfxBoard, PcfxMachine,
    PcfxProfile,
};
pub use state::{PcfxFileTools, PcfxScalars};
pub use top_bus::{PcfxBusRegion, PcfxProbeContext, PcfxRetirement, PcfxStorage, PcfxStorageWrite};
pub use top_huc6271::Pixel as PcfxRainbowPixel;
pub use top_huc6272::{
    BgPixel as PcfxKingPixel, FIRST_ACTIVE_RASTER as KING_FIRST_RASTER,
    LAST_ACTIVE_RASTER as KING_LAST_RASTER, LINE_PIXELS as KING_LINE_PIXELS,
};
pub use top_huc6273::DebugPlane as AuroraDebugPlane;
pub use top_scsi::bus::ScsiPhase;
pub use top_v810::{
    BusState as PcfxBusState, Cpu as PcfxCpu, Space as PcfxSpace, Width as PcfxWidth,
};

pub use top_time::PcfxTimebase;

const Q: u64 = PcfxTimebase::CLOCK;
// Reserve the longest possible board deadline past an admitted tick. A run
// refused here has not admitted inputs, granted a beat or opened a field.
const RUN_HORIZON: u64 = PcfxTimebase::HORIZON - timer::MAX_PERIOD;

fn valid_clock_deadline(edge: u64, cut: u64, window: u64) -> bool {
    edge >= cut && edge < PcfxTimebase::HORIZON && edge - cut <= window && edge % Q == 0
}
