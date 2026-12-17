// SPDX-License-Identifier: MPL-2.0
//! Right-jack 24LC256 used by `SaveKey` and `AtariVox`.
//!
//! SWCHA D2 is open-drain SDA and D3 is SCL. R-IO §11 specifies falling-edge
//! sampling and drive changes, clock-first pairing, and page wrap on STOP.
//! The durable image is separate from the protocol continuation. `AtariVox`
//! speech has no state and its READY pin is externally high.
//!
//! # Behaviour and quirks
//!
//! 1. The first SCL fall after START is not a data clock. Reception
//!    begins with the fall following the first rising data clock.
//!
//! # Known unknowns
//! See U-1453 for simultaneous clock/data changes on hardware.
//!
//! # References
//! R-IO §11 in `io.rs`, including Microchip DS20001203 §§4–8.

use alloc::{boxed::Box, vec};
use top_state::{MemBlock, MemClass, MemId, Pod};

pub(super) const fn busy_cycles(config: super::Config) -> u64 {
    config.ticks_per_second().div_ceil(200 * super::CPU_TICKS)
}

pub const EEPROM_LEN: usize = 32 * 1024;
pub(super) const PATH: [u8; 4] = [7, 0, 0, 0];
const PAGE_MASK: u16 = 63;
const ADDRESS_MASK: u16 = 0x7fff;
const SDA: u8 = 4;
const SCL: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    Idle = 0,
    Device = 1,
    AddressHigh = 2,
    AddressLow = 3,
    Write = 4,
    Read = 5,
    MasterAck = 6,
}

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
pub(super) struct Serial {
    #[id(1)]
    lines: u8,
    #[id(2)]
    pull_low: bool,
    #[id(3)]
    armed: bool,
    #[id(4)]
    phase: Phase,
    #[id(5)]
    ack: bool,
    #[id(6)]
    bits: u8,
    #[id(7)]
    shift: u8,
    #[id(8)]
    pointer: u16,
    #[id(9)]
    address_high: u8,
    #[id(10)]
    original: u16,
    #[id(11)]
    page: [u8; 64],
    #[id(12)]
    pending: u64,
    #[id(13)]
    busy_until: u64,
}

impl Serial {
    pub const COLD: Self = Self {
        lines: SDA | SCL,
        pull_low: false,
        armed: false,
        phase: Phase::Idle,
        ack: false,
        bits: 0,
        shift: 0,
        pointer: 0,
        address_high: 0,
        original: 0,
        page: [0; 64],
        pending: 0,
        busy_until: 0,
    };

    /// A device that just woke on lines the guest already presents. It sees
    /// no edge, so no START.
    pub const fn attached(outputs: u8) -> Self {
        Self {
            lines: outputs & (SDA | SCL),
            ..Self::COLD
        }
    }

    pub const fn pins(self) -> u8 {
        if self.pull_low { 0xff ^ SDA } else { 0xff }
    }

    pub const fn valid(self, outputs: u8, at: u64, busy_cycles: u64) -> bool {
        self.lines == outputs & (SDA | SCL)
            && self.pointer <= ADDRESS_MASK
            && self.original <= ADDRESS_MASK
            && self.address_high <= 0x7f
            && self.bits < 8
            && (self.pending == 0 || matches!(self.phase, Phase::Write))
            && (!self.ack
                || (self.pull_low
                    && self.bits == 0
                    && matches!(
                        self.phase,
                        Phase::AddressHigh | Phase::AddressLow | Phase::Write | Phase::Read
                    )))
            && (!self.pull_low || self.ack || matches!(self.phase, Phase::Read))
            && (!matches!(self.phase, Phase::Idle | Phase::MasterAck) || self.bits == 0)
            && self.busy_until <= at.saturating_add(busy_cycles)
    }

    pub fn publish(&mut self, outputs: u8, cycle: u64, busy_cycles: u64, image: &mut MemBlock) {
        let old = self.lines;
        self.lines = outputs & (SDA | SCL);
        if (old ^ self.lines) & SCL != 0 {
            if self.lines & SCL != 0 {
                self.armed = true;
            } else if self.armed {
                self.fall(old & SDA != 0, image);
            }
        }
        if self.lines & SCL == 0 || self.pull_low || (old ^ self.lines) & SDA == 0 {
            return;
        }
        if self.lines & SDA == 0 {
            if cycle >= self.busy_until {
                self.start();
            }
        } else {
            self.stop(cycle, busy_cycles, image);
        }
    }

    fn start(&mut self) {
        // A complete address-only setup is retained for a random read.
        if self.phase == Phase::Write && (self.pending != 0 || self.bits != 0) {
            self.pointer = self.original;
        }
        self.original = self.pointer;
        self.phase = Phase::Device;
        self.pending = 0;
        self.bits = 0;
        self.shift = 0;
        self.armed = false;
    }

    fn stop(&mut self, cycle: u64, busy_cycles: u64, image: &mut MemBlock) {
        if self.phase == Phase::Write {
            if self.pending != 0 && self.bits == 0 && !self.ack {
                let base = usize::from(self.pointer & !PAGE_MASK);
                for (offset, &value) in self.page.iter().enumerate() {
                    if self.pending & (1 << offset) != 0 {
                        assert!(image.set(base + offset, value));
                    }
                }
                self.busy_until = cycle + busy_cycles;
            } else {
                self.pointer = self.original;
            }
        }
        self.idle();
    }

    fn idle(&mut self) {
        self.phase = Phase::Idle;
        self.pending = 0;
        self.bits = 0;
        self.shift = 0;
    }

    fn fall(&mut self, sda: bool, image: &MemBlock) {
        if self.ack {
            self.ack = false;
            self.pull_low = false;
            if self.phase == Phase::Read {
                self.read_bit(image);
            }
            return;
        }
        match self.phase {
            Phase::Idle => {}
            Phase::Read if self.bits == 0 => {
                self.pull_low = false;
                self.pointer = (self.pointer + 1) & ADDRESS_MASK;
                self.phase = Phase::MasterAck;
            }
            Phase::Read => self.read_bit(image),
            Phase::MasterAck if sda => self.idle(),
            Phase::MasterAck => {
                self.phase = Phase::Read;
                self.read_bit(image);
            }
            _ => self.receive(sda),
        }
    }

    fn read_bit(&mut self, image: &MemBlock) {
        self.pull_low = image.bytes()[usize::from(self.pointer)] & (0x80 >> self.bits) == 0;
        self.bits = (self.bits + 1) & 7;
    }

    fn receive(&mut self, sda: bool) {
        self.shift = (self.shift << 1) | u8::from(sda);
        self.bits = (self.bits + 1) & 7;
        if self.bits != 0 {
            return;
        }
        self.phase = match self.phase {
            Phase::Device => match self.shift {
                0xa0 => Phase::AddressHigh,
                0xa1 => Phase::Read,
                _ => Phase::Idle,
            },
            Phase::AddressHigh => {
                self.address_high = self.shift & 0x7f;
                Phase::AddressLow
            }
            Phase::AddressLow => {
                self.pointer = u16::from_be_bytes([self.address_high, self.shift]);
                Phase::Write
            }
            Phase::Write => {
                let offset = self.pointer & PAGE_MASK;
                self.page[usize::from(offset)] = self.shift;
                self.pending |= 1 << offset;
                self.pointer = (self.pointer & !PAGE_MASK) | ((offset + 1) & PAGE_MASK);
                Phase::Write
            }
            _ => unreachable!("receive phase"),
        };
        self.shift = 0;
        self.ack = self.phase != Phase::Idle;
        self.pull_low = self.ack;
    }
}

pub(super) struct Image {
    pub working: MemBlock,
    pub initial_hash: [u8; 32],
    // Side-effect acknowledgement lives outside rollback. Compare bytes so
    // a rewound branch cannot alias a generation reused by a different branch.
    confirmed: Box<[u8]>,
}

impl Image {
    pub fn new(initial: Option<Box<[u8]>>) -> Self {
        use sha2::{Digest, Sha256};
        let confirmed = initial.unwrap_or_else(|| vec![0xff; EEPROM_LEN].into_boxed_slice());
        let initial_hash = Sha256::digest(&confirmed).into();
        let mut working =
            MemBlock::new(MemId { path: PATH, key: 1 }, MemClass::Volatile, EEPROM_LEN);
        assert!(working.write(0, &confirmed));
        Self {
            working,
            initial_hash,
            confirmed,
        }
    }

    pub fn dirty(&self) -> Option<&[u8]> {
        let bytes = self.working.bytes();
        (bytes != self.confirmed.as_ref()).then_some(bytes)
    }

    pub fn confirm(&mut self, bytes: &[u8]) {
        self.confirmed.copy_from_slice(bytes);
    }
}
