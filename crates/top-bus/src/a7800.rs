// SPDX-License-Identifier: MPL-2.0
//! Passive observations shared by Atari 7800 debugger clients.

/// Atari 7800 debugger device sources, local to an Atari 7800 session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum A7800Device {
    Sally = 0,
    Maria = 1,
    Tia = 2,
    Riot = 3,
    Pokey = 4,
    Cartridge = 5,
    Expansion = 6,
}

/// Independent capture subscriptions for the Atari 7800 workspace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800Page {
    CpuBus,
    DisplayList,
    DmaBudget,
    Graphics,
    Audio,
    Memory,
    Symbols,
    Guest,
}

/// Read-only storage and raster inspection at a captured Atari 7800 cut.
pub trait A7800Probe {
    /// Returns a captured device byte in the device's inspection address space.
    /// A missing device or byte returns `None`. Inspection has no bus effects.
    fn byte(&self, device: A7800Device, address: u32) -> Option<u8>;

    /// Horizontal and vertical position in native clocks and lines.
    fn beam(&self) -> Option<(u16, u16)>;

    /// The current MARIA display list list entry address, when DMA is enabled.
    fn zone(&self) -> Option<u16>;

    /// Borrow the active page's capture. The family session exports the
    /// matching typed accessor for each page.
    fn page(&self, _page: A7800Page) -> Option<&dyn core::any::Any> {
        None
    }
}
