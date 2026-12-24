// SPDX-License-Identifier: MPL-2.0
//! Fairchild 3853 static memory interface (SMI; Mostek MK3853).
//!
//! # Used in
//!
//! Channel F cartridges that carry ordinary ROM or static RAM instead of
//! 3851 chips, such as the chess board with 6 KiB of ROM and 2 KiB of RAM.
//!
//! # Overview
//!
//! The 3853 puts ordinary memory on the ROMC bus. It keeps PC0, PC1, DC0
//! and DC1, presents the address of each memory access on a 16-bit address
//! output with read and write strobes, and leaves the choice of which
//! memory chip answers to decoding outside it. It has the timer and the
//! interrupt logic of the 3851, an interrupt vector that the program can
//! write, no ROM and no general I/O ports. It has no priority output, so it
//! sits last in the interrupt chain. \[1] §5 (official-doc).
//!
//! # Register / port map
//!
//! ```text
//! Port   write                       read
//! 0C     interrupt vector, high      the same byte
//! 0D     interrupt vector, low       the same byte
//! 0E     interrupt control           not readable
//! 0F     timer                       not readable
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Memory accesses: [`Smi3853::bus_use`] gives the address the device
//!    presents for a ROMC state; the board's decode decides whether a chip
//!    answers. The device itself drives only its vector, its two vector
//!    ports and register read-backs.
//! 2. A register read-back (ROMC 06, 07, 09, 0B) is driven when the board
//!    reports that the register's value lies in the memory this device
//!    serves.
//! 3. It has DC1, unlike the 3851: after `XDC` its DC0 differs from the
//!    console firmware chips' (crate header §2.4, U-4063).
//! 4. Bit 7 of the vector is replaced by the source, as in the 3851: 0 for
//!    the timer, 1 for the external input. \[1] §5.1.3.
//! 5. Timer, control port and latches behave as in the 3851 (`psu` module
//!    header, quirks 3 to 6).
//!
//! # Known unknowns
//!
//! - U-4065 — the shared timer and interrupt details.
//! - U-4064 — power-on contents; the vector register starts at zero here.
//!
//! # References
//!
//! 1. Fairchild, *F8 User's Guide*, 67095665 (1976),
//!    <https://archive.org/details/bitsavers_fairchildf_10195648>: §5 (3853),
//!    §5.1.3 (ports `0C` to `0F`), §3.5 and §3.6 (timer and interrupt logic
//!    shared with the 3851).

use top_state::Pod;

use crate::{
    backplane::{AddressRegisters, BusUse},
    interrupt::{InterruptLogic, SOURCE_NONE},
    romc::Romc,
};

const PORT_VECTOR_HIGH: u8 = 0x0c;
const PORT_VECTOR_LOW: u8 = 0x0d;
const PORT_CONTROL: u8 = 0x0e;
const PORT_TIMER: u8 = 0x0f;

/// Levels at the device's pins during one cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct SmiPins {
    /// EXT INT is asserted (low at the pin).
    pub ext_int: bool,
    /// PRI IN is asserted: no device earlier in the chain is requesting.
    pub priority_in: bool,
}

/// Everything a 3853 holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SmiState {
    /// The device's copy of PC0, PC1, DC0 and DC1.
    #[id(1)]
    pub address: AddressRegisters,
    /// The programmable interrupt vector.
    #[id(2)]
    pub vector: u16,
    /// The data bus byte of the previous cycle: the pending port address.
    #[id(3)]
    pub bus_latch: u8,
    /// Timer, control port and interrupt latches.
    #[id(4)]
    pub interrupt: InterruptLogic,
}

/// One 3853.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Smi3853 {
    state: SmiState,
}

impl Default for Smi3853 {
    fn default() -> Self {
        Self::new()
    }
}

impl Smi3853 {
    /// A device at power-on (U-4064, U-4065).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: SmiState {
                address: AddressRegisters::new(true),
                vector: 0,
                bus_latch: 0,
                interrupt: InterruptLogic::POWER_ON,
            },
        }
    }

    #[must_use]
    pub const fn state(&self) -> &SmiState {
        &self.state
    }

    /// Savestate and debugger access.
    pub fn state_mut(&mut self) -> &mut SmiState {
        &mut self.state
    }

    /// The device pulls INT REQ.
    #[must_use]
    pub const fn int_req(&self) -> bool {
        self.state.interrupt.int_req()
    }

    /// What the device asks of the bus in a cycle with this ROMC state. For
    /// [`BusUse::MemoryRead`] and [`BusUse::MemoryWrite`] the board performs
    /// the access on the memory its decode selects.
    #[must_use]
    pub const fn bus_use(&self, romc: Romc) -> BusUse {
        self.state.address.bus_use(romc)
    }

    /// The byte the device itself puts on the data bus, or `None`. `serves`
    /// is the board's decode: true for an address inside the memory behind
    /// this device.
    #[must_use]
    pub fn drive(&self, romc: Romc, pins: SmiPins, serves: impl Fn(u16) -> bool) -> Option<u8> {
        let interrupt = &self.state.interrupt;
        let [vector_high, vector_low] = self.state.vector.to_be_bytes();
        match self.state.address.bus_use(romc) {
            BusUse::Register { value, selected_by } => serves(selected_by).then_some(value),
            BusUse::VectorLow => {
                let source = interrupt.pending();
                (pins.priority_in && source != SOURCE_NONE)
                    .then(|| InterruptLogic::vector(self.state.vector, source).to_be_bytes()[1])
            }
            BusUse::VectorHigh => (interrupt.acknowledged != SOURCE_NONE).then(|| {
                InterruptLogic::vector(self.state.vector, interrupt.acknowledged).to_be_bytes()[0]
            }),
            BusUse::PortRead => match self.state.bus_latch {
                PORT_VECTOR_HIGH => Some(vector_high),
                PORT_VECTOR_LOW => Some(vector_low),
                _ => None,
            },
            BusUse::None | BusUse::MemoryRead(_) | BusUse::MemoryWrite(_) | BusUse::PortWrite => {
                None
            }
        }
    }

    /// Ends the cycle: `data` is the settled data bus byte and `phi` the
    /// cycle's length in periods of Φ.
    pub fn commit(&mut self, romc: Romc, phi: u8, data: u8, pins: SmiPins) {
        let port = self.state.bus_latch;
        let [vector_high, vector_low] = self.state.vector.to_be_bytes();
        self.state.interrupt.run_timer(phi);
        self.state.address.commit(romc, data);
        match romc {
            Romc::PortWrite => match port {
                PORT_VECTOR_HIGH => self.state.vector = u16::from_be_bytes([data, vector_low]),
                PORT_VECTOR_LOW => self.state.vector = u16::from_be_bytes([vector_high, data]),
                PORT_CONTROL => self.state.interrupt.write_control(data),
                PORT_TIMER => self.state.interrupt.load_timer(data),
                _ => {}
            },
            Romc::InterruptVectorLow => self.state.interrupt.begin_acknowledge(pins.priority_in),
            Romc::InterruptVectorHigh => self.state.interrupt.end_acknowledge(),
            _ => {}
        }
        self.state.bus_latch = data;
        self.state.interrupt.sample_external(pins.ext_int);
    }
}
