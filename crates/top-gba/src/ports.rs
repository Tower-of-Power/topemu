// SPDX-License-Identifier: MPL-2.0
//! Board-facing DMA, timer, Game Pak and serial seams (ADR-0034).

pub use top_agb_ppu::ports::{CaptureControl, Mmio, MmioReply};
pub use top_cart::gba::ports::{
    ByteOp, CartAccess, CartSignals, DmaChannel, DmaFraming, PakBeat, PakInitiator, PakSequence,
    PakWindow, RomOp, RumbleTransition,
};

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
    pub fn bits(self) -> u8 {
        u8::from(self.sc) | u8::from(self.sd) << 1 | u8::from(self.si) << 2 | u8::from(self.so) << 3
    }

    pub const fn from_bits(bits: u8) -> Self {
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
