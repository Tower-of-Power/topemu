// SPDX-License-Identifier: MPL-2.0
//! Board-facing DMA, timer, Game Pak and serial seams (ADR-0034).

pub use top_agb_ppu::ports::{CaptureControl, Mmio, MmioReply};
use top_bus::Size;
use top_time::GbaCut;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaRequest {
    VBlank,
    HBlank,
    CaptureLine,
    FifoA,
    FifoB,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TimerId {
    Timer0 = 0,
    Timer1 = 1,
    Timer2 = 2,
    Timer3 = 3,
}

/// Independent logical refill request bits from one timer edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FifoRequests {
    pub a: bool,
    pub b: bool,
}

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
}

/// Pin levels resolved for one seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "The four serial pins are independent"
)]
pub struct SioPins {
    pub sc: bool,
    pub sd: bool,
    pub si: bool,
    pub so: bool,
}

impl SioPins {
    pub(super) fn bits(self) -> u8 {
        u8::from(self.sc) | u8::from(self.sd) << 1 | u8::from(self.si) << 2 | u8::from(self.so) << 3
    }

    pub(super) const fn from_bits(bits: u8) -> Self {
        Self {
            sc: bits & 1 != 0,
            sd: bits & 2 != 0,
            si: bits & 4 != 0,
            so: bits & 8 != 0,
        }
    }
}

/// A seat's proposed levels and the corresponding driven pins.
/// A true bit in the mask means the seat drives that pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SioDrive {
    pub mask: SioPins,
    pub levels: SioPins,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SioSignals {
    pub serial_irq: bool,
    pub gpio_si_wake: bool,
}
