// SPDX-License-Identifier: MPL-2.0
//! Bus phases and the board side of a machine cycle.

use top_state::Pod;

/// The purpose of one machine cycle, as signalled on BDIR, BC1 and BC2 \[1].
///
/// The discriminant is `BDIR << 2 | BC2 << 1 | BC1`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Phase {
    /// No action. Nothing drives the bus.
    Nact = 0,
    /// The addressed device drives data and every device takes it as the
    /// new address (direct addressing).
    Adar = 1,
    /// The board drives the reset or interrupt address.
    Iab = 2,
    /// The addressed device drives data and the processor reads it.
    Dtb = 3,
    /// The processor drives an address and every device latches it.
    Bar = 4,
    /// The processor drives write data.
    Dw = 5,
    /// The processor still drives write data and the addressed device stores it.
    Dws = 6,
    /// The processor drives the stack address of an interrupt entry.
    Intak = 7,
}

impl Phase {
    /// The phase for the three control outputs.
    #[must_use]
    pub const fn from_pins(bdir: bool, bc1: bool, bc2: bool) -> Self {
        match (bdir, bc2, bc1) {
            (false, false, false) => Self::Nact,
            (false, false, true) => Self::Adar,
            (false, true, false) => Self::Iab,
            (false, true, true) => Self::Dtb,
            (true, false, false) => Self::Bar,
            (true, false, true) => Self::Dw,
            (true, true, false) => Self::Dws,
            (true, true, true) => Self::Intak,
        }
    }

    /// Level of BDIR in this phase.
    #[must_use]
    pub const fn bdir(self) -> bool {
        self as u8 & 4 != 0
    }

    /// Level of BC1 in this phase.
    #[must_use]
    pub const fn bc1(self) -> bool {
        self as u8 & 1 != 0
    }

    /// Level of BC2 in this phase.
    #[must_use]
    pub const fn bc2(self) -> bool {
        self as u8 & 2 != 0
    }

    /// Whether the processor drives the bus in this phase.
    #[must_use]
    pub const fn cpu_drives(self) -> bool {
        self.bdir()
    }

    /// Whether a device or the board drives the bus in this phase.
    #[must_use]
    pub const fn device_drives(self) -> bool {
        matches!(self, Self::Adar | Self::Iab | Self::Dtb)
    }
}

/// The board as the processor sees it: one call per machine cycle.
///
/// The board keeps the address latch. `Bar` and `Intak` load it with the
/// driven value. `Adar` loads it with the value the addressed device drives.
/// `Dtb` reads the latched address. `Dw` presents data and `Dws` stores it at
/// the latched address. `Iab` returns the reset or interrupt address. The
/// board advances its own time by one machine cycle per call.
pub trait Bus {
    /// Runs one machine cycle.
    ///
    /// `driven` is the value the processor puts on the bus in a phase it
    /// drives, and is ignored otherwise. The return value is the bus value in
    /// a phase a device drives (for `Adar`, the new address), and is ignored
    /// otherwise.
    fn cycle(&mut self, phase: Phase, driven: u16) -> u16;

    /// The processor releases the bus: BUSAK asserts at the start of the
    /// cycle that follows. The processor takes the bus back after the request
    /// ends.
    fn bus_granted(&mut self) {}

    /// Level of the external branch condition `code` (0..=15), tested by the
    /// `BEXT` form of a branch. Boards without the condition multiplexer keep
    /// the default.
    fn external_condition(&mut self, _code: u8) -> bool {
        false
    }
}

/// Request inputs, at the start of a machine cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Lines {
    /// Maskable interrupt request (`INTRM`) asserted.
    #[id(1)]
    pub intrm: bool,
    /// Non-maskable interrupt request (`INTR`) asserted.
    #[id(2)]
    pub intr: bool,
    /// Bus request (`BUSRQ`) asserted.
    #[id(3)]
    pub busrq: bool,
}
