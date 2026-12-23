// SPDX-License-Identifier: MPL-2.0
//! Fairchild 3851 program storage unit (PSU; Mostek MK3851).
//!
//! # Used in
//!
//! The two firmware chips of the Fairchild Channel F and the chips of its
//! standard cartridges.
//!
//! # Overview
//!
//! A mask-programmed device on the ROMC bus: 1024 bytes of ROM, its own PC0,
//! PC1 and DC0 (no DC1), two 8-bit I/O ports, an 8-bit polynomial timer and
//! one interrupt source with a priority chain. The mask fixes the 1 KiB page
//! the ROM answers, the group of four port addresses, the interrupt vector
//! and the electrical type of the port outputs. \[1] §3 (official-doc).
//!
//! # Register / port map
//!
//! ```text
//! Port address (bits 7..2 = mask group)   write               read
//! group:00                                I/O port A latch    latch OR outside
//! group:01                                I/O port B latch    latch OR outside
//! group:10                                interrupt control   not readable
//! group:11                                timer               not readable
//!
//! Interrupt control bits 1..0
//! 00, 10   no interrupt source enabled
//! 01       external interrupt enabled
//! 11       timer interrupt enabled
//!
//! Interrupt vector: 15 mask bits; bit 7 is 0 for the timer, 1 for external.
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Memory: the device answers a read when the upper six bits of its own
//!    PC0 or DC0 equal its mask page (crate header §2). Writes are ignored.
//! 2. Ports: the port is chosen by the byte that was on the data bus in the
//!    cycle before ROMC 1A or 1B. Values are in program terms; a read gives
//!    the latch OR what the outside asserts (crate header §7.1).
//! 3. Timer: an 8-bit shift register clocked once every 31 periods of Φ. It
//!    shifts towards bit 7 and takes `NOT (b7 XOR b5 XOR b4 XOR b3)` into
//!    bit 0. The sequence has 255 states; `FF` is outside it and stops the
//!    timer. The time-out is decoded in state `FE`. \[1] §3.5, Fig. 3-8
//!    (official-doc; checked against 134 of the 137 pairs of Table 3-5 that
//!    could be read).
//! 4. Loading the timer restarts the divider so that the first shift comes
//!    two periods later (single-source (our reading of the table), U-4065).
//! 5. Latches: a time-out sets the timer latch even while the timer source
//!    is disabled; a timer load or its acknowledge clears it. A falling edge
//!    of EXT INT sets the external latch only while that source is enabled;
//!    any write to the control port or its acknowledge clears it. \[1] §3.6.
//! 6. Acknowledge: on ROMC 0F the requesting device whose PRI IN is asserted
//!    drives the low vector byte; on 13 it drives the high byte and clears
//!    the latch that was served.
//!
//! # Known unknowns
//!
//! - U-4065 — 3851 details: divider phase after a load, which latch is served
//!   when both are set, what a read of the two write-only ports returns, and
//!   the state after power-on. Use the choices in the code.
//!
//! # References
//!
//! 1. Fairchild, *F8 User's Guide*, 67095665 (1976),
//!    <https://archive.org/details/bitsavers_fairchildf_10195648>: §3.1.10 and
//!    §3.2.2 (ports and addresses), §3.5 with Fig. 3-8 and Table 3-5 (timer),
//!    §3.6 with Figs. 3-11 and 3-12 (interrupt logic).

use top_state::Pod;

use crate::{
    backplane::{AddressRegisters, BusUse},
    interrupt::{InterruptLogic, SOURCE_NONE},
    romc::Romc,
};

/// Bytes of ROM in one 3851.
pub const ROM_LEN: usize = 1024;
const ROM_MASK: usize = ROM_LEN - 1;
const _: () = assert!(ROM_LEN.is_power_of_two());

/// The mask options of one 3851 that emulation needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PsuMask {
    /// Address bits 15..10 of the 1 KiB page the ROM answers.
    pub page: u8,
    /// Port address bits 7..2 of the four ports.
    pub port_group: u8,
    /// Interrupt vector. Bit 7 is replaced by the source.
    pub vector: u16,
}

/// Levels at the device's pins during one cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct PsuPins {
    /// What the outside asserts on ports A and B, in program terms.
    pub port: [u8; 2],
    /// EXT INT is asserted (low at the pin).
    pub ext_int: bool,
    /// PRI IN is asserted: no device earlier in the chain is requesting.
    pub priority_in: bool,
}

/// Everything a 3851 holds besides its ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct PsuState {
    /// The device's copy of PC0, PC1 and DC0.
    #[id(1)]
    pub address: AddressRegisters,
    /// Output latches of ports A and B, in program terms.
    #[id(2)]
    pub port: [u8; 2],
    /// The data bus byte of the previous cycle: the pending port address.
    #[id(3)]
    pub bus_latch: u8,
    /// Timer, control port and interrupt latches.
    #[id(4)]
    pub interrupt: InterruptLogic,
}

/// One 3851. The ROM contents are media and stay with the board, which
/// passes them to [`Psu3851::drive`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Psu3851 {
    mask: PsuMask,
    state: PsuState,
}

impl Psu3851 {
    /// A device at power-on. The real contents are not specified (U-4065):
    /// latches are clear, the control port disables both sources and the
    /// timer is stopped.
    #[must_use]
    pub const fn new(mask: PsuMask) -> Self {
        Self {
            mask,
            state: PsuState {
                address: AddressRegisters::new(false),
                port: [0; 2],
                bus_latch: 0,
                interrupt: InterruptLogic::POWER_ON,
            },
        }
    }

    #[must_use]
    pub const fn mask(&self) -> PsuMask {
        self.mask
    }

    #[must_use]
    pub const fn state(&self) -> &PsuState {
        &self.state
    }

    /// Savestate and debugger access.
    pub fn state_mut(&mut self) -> &mut PsuState {
        &mut self.state
    }

    /// True when the address is inside the device's ROM page.
    #[must_use]
    pub const fn selects(&self, address: u16) -> bool {
        address.to_be_bytes()[0] >> 2 == self.mask.page & 0x3f
    }

    /// The device pulls INT REQ.
    #[must_use]
    pub const fn int_req(&self) -> bool {
        self.state.interrupt.int_req()
    }

    /// Which of the device's four ports the previous cycle addressed.
    const fn addressed_port(&self) -> Option<u8> {
        if self.state.bus_latch >> 2 == self.mask.port_group & 0x3f {
            Some(self.state.bus_latch & 3)
        } else {
            None
        }
    }

    /// The byte the device puts on the data bus in this cycle, or `None`
    /// when it does not drive.
    #[must_use]
    pub fn drive(&self, romc: Romc, rom: &[u8; ROM_LEN], pins: PsuPins) -> Option<u8> {
        let interrupt = &self.state.interrupt;
        match self.state.address.bus_use(romc) {
            BusUse::MemoryRead(address) => self
                .selects(address)
                .then(|| rom[usize::from(address) & ROM_MASK]),
            BusUse::Register { value, selected_by } => self.selects(selected_by).then_some(value),
            BusUse::VectorLow => {
                let source = interrupt.pending();
                (pins.priority_in && source != SOURCE_NONE)
                    .then(|| InterruptLogic::vector(self.mask.vector, source).to_be_bytes()[1])
            }
            BusUse::VectorHigh => (interrupt.acknowledged != SOURCE_NONE).then(|| {
                InterruptLogic::vector(self.mask.vector, interrupt.acknowledged).to_be_bytes()[0]
            }),
            BusUse::PortRead => match self.addressed_port() {
                Some(index @ 0..=1) => {
                    let index = usize::from(index);
                    Some(self.state.port[index] | pins.port[index])
                }
                // The control port and the timer cannot be read (U-4065).
                _ => None,
            },
            BusUse::None | BusUse::MemoryWrite(_) | BusUse::PortWrite => None,
        }
    }

    /// Ends the cycle: `data` is the settled data bus byte and `phi` the
    /// cycle's length in periods of Φ.
    pub fn commit(&mut self, romc: Romc, phi: u8, data: u8, pins: PsuPins) {
        let port = self.addressed_port();
        self.state.interrupt.run_timer(phi);
        self.state.address.commit(romc, data);
        match romc {
            Romc::PortWrite => match port {
                Some(index @ 0..=1) => self.state.port[usize::from(index)] = data,
                Some(2) => self.state.interrupt.write_control(data),
                Some(_) => self.state.interrupt.load_timer(data),
                None => {}
            },
            Romc::InterruptVectorLow => self.state.interrupt.begin_acknowledge(pins.priority_in),
            Romc::InterruptVectorHigh => self.state.interrupt.end_acknowledge(),
            _ => {}
        }
        self.state.bus_latch = data;
        self.state.interrupt.sample_external(pins.ext_int);
    }
}
