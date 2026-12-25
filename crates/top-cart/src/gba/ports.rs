// SPDX-License-Identifier: MPL-2.0
//! The Game Pak slot connector: committed bus beats, the signals a pak
//! returns, and the host inputs of its devices (ADR-0034).

use top_bus::Size;
use top_time::GbaCut;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PakWindow {
    Ws0,
    Ws1,
    Ws2,
}

/// Hardware DMA channel in arbitration priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DmaChannel {
    Dma0 = 0,
    Dma1 = 1,
    Dma2 = 2,
    Dma3 = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PakInitiator {
    Arm,
    Dma(DmaChannel),
    Prefetch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PakSequence {
    NonSequential,
    Sequential,
}

/// DMA framing of the logical access that owns this beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaFraming {
    pub burst_count: u32,
    pub first_unit: bool,
    pub last_unit: bool,
}

/// A committed 16-bit Game Pak bus beat and the logical access that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PakBeat {
    pub raw_addr: u32,
    pub window: PakWindow,
    /// Latched Game Pak address in halfword units.
    pub halfword_addr: u32,
    pub sequence: PakSequence,
    pub initiator: PakInitiator,
    pub logical_addr: u32,
    pub logical_size: Size,
    /// Original right-justified write payload, if this is a write.
    pub logical_write: Option<u32>,
    /// Zero-based index within the logical access.
    pub beat_index: u8,
    pub beat_count: u8,
    pub dma: Option<DmaFraming>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RomOp {
    Read,
    Write(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteOp {
    Read,
    Write(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CartAccess<T> {
    pub data: T,
    pub signals: CartSignals,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RumbleTransition {
    pub at: GbaCut,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CartSignals {
    pub game_pak_irq: bool,
    pub rumble: Option<RumbleTransition>,
    /// Output pin levels written to an RTC-wired GPIO overlay (`SCK=1, SIO=2, CS=4`).
    pub rtc_pins: Option<u8>,
}

pub type Sha256 = [u8; 32];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, top_state::Pod)]
pub struct MediaId {
    #[id(1)]
    pub len: u64,
    #[id(2)]
    pub sha256: Sha256,
}

/// Identity of a validated canonical swipe raster.
pub type CardId = MediaId;

/// Checked 12-bit sensor code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct U12(u16);

impl U12 {
    #[must_use]
    pub const fn new(code: u16) -> Option<Self> {
        if code <= 0x0fff {
            Some(Self(code))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensorSample {
    pub solar: u8,
    pub gyro_z: U12,
    pub tilt_x: U12,
    pub tilt_y: U12,
}

impl Default for SensorSample {
    fn default() -> Self {
        Self {
            solar: 0,
            gyro_z: U12(0x6c0),
            tilt_x: U12(0x392),
            tilt_y: U12(0x3a0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CartInput {
    Sensors(SensorSample),
    CardScan(CardId),
}

/// Why a machine refuses an admitted host input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputError {
    WrongSeat,
    OutsideTimeline,
    OutOfOrder,
    QueueFull,
    UnsupportedInput,
}
