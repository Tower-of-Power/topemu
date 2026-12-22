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

/// Physical backing or device shadow used by the Atari 7800 debugger.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MemoryRegion {
    ConsoleRam,
    RiotRam,
    RiotIo,
    Maria,
    TiaShadow,
    CartridgeRom,
    CartridgeRam,
    Bios,
    HscRom,
    HscSram,
    /// Reserved inspection seam for the XM backing store (#719).
    XmRam,
}

/// Read-only storage and raster inspection at a captured Atari 7800 cut.
pub trait A7800Probe {
    /// Returns a captured device byte in the device's inspection address space.
    /// A missing device or byte returns `None`. Inspection has no bus effects.
    fn byte(&self, device: A7800Device, address: u32) -> Option<u8>;

    /// Cut at which passive memory evidence was acquired.
    fn memory_cut(&self) -> Option<top_time::Time> {
        None
    }

    /// Number of bytes in the selected inspection region, if present.
    fn region_len(&self, _region: MemoryRegion) -> Option<usize> {
        None
    }

    /// Passive bytes in a physical storage or device inspection region.
    /// Holes and unsupported register shadows are returned as absent bytes.
    fn region_byte(&self, _region: MemoryRegion, _offset: usize) -> Option<u8> {
        None
    }

    /// Horizontal and vertical position in native clocks and lines.
    fn beam(&self) -> Option<(u16, u16)>;

    /// Completed MARIA fields at the inspected tick, when available.
    fn frame(&self) -> Option<u64> {
        None
    }

    /// The current MARIA display list list entry address, when DMA is enabled.
    fn zone(&self) -> Option<u16>;

    /// Borrow the active page's capture. The family session exports the
    /// matching typed accessor for each page.
    fn page(&self, _page: A7800Page) -> Option<&dyn core::any::Any> {
        None
    }
}
