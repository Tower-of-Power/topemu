// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance family (M-GBA, epic #458).
//!
//! The submodule headers are the hardware specification. `System<Gba>` lands with
//! C-BOARD1 (issue #484). The PPU is `top-agb-ppu`, the CPU is `top-arm` and the PSG is
//! the AGB variant of `top-gb-apu`.

pub mod board;
pub mod cart;
pub mod dma;
pub mod firmware;
pub mod identity;
pub mod irq;
pub mod ports;
pub mod sio;
pub mod sound;
pub mod timers;

pub use identity::{
    BiosImage, CardId, CartInput, FlashId, GbaBoot, GbaConsole, GbaContent, GbaIdentity, GbaInput,
    GbaInputEvent, KeyMask, MediaId, SaveHardware, SeatId, SensorSample, Sha256, U12,
};
pub use ports::{
    ByteOp, CartAccess, CartSignals, DmaChannel, DmaFraming, DmaRequest, FifoRequests, PakBeat,
    PakInitiator, PakSequence, PakWindow, RomOp, RumbleTransition, SioDrive, SioPins, SioSignals,
    TimerId,
};
pub use sound::{DirectFifo, PcmSample, Sound, SoundState, SoundStems};
pub use top_time::gba::{CutError, GbaCut, GbaTimebase, MasterCycle};

/// Canonical native LCD and PCM source tags.
pub const GBA_VIDEO_SOURCE: top_bus::av::SourceId = top_bus::av::SourceId::GbaLcd;
pub const GBA_AUDIO_SOURCE: top_bus::av::SourceId = top_bus::av::SourceId::GbaSound;
