// SPDX-License-Identifier: MPL-2.0
//! MCU §§1–6. Array order follows INTE nibbles, not vector priority.
use super::{Offer, Pod};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Source {
    Int0,
    Ad,
    Int4,
    Int5,
    Int6,
    Int7,
    T0,
    T1,
    T2,
    T3,
    Tr4,
    Tr5,
    Tr6,
    Tr7,
    Rx0,
    Tx0,
    Rx1,
    Tx1,
    Tc0,
    Tc1,
    Tc2,
    Tc3,
    Nmi,
    Watchdog,
}
use Source::{Int0, Nmi, Watchdog};
const VECTORS: [u8; 24] = [
    0x28, 0x70, 0x2c, 0x30, 0x34, 0x38, 0x40, 0x44, 0x48, 0x4c, 0x50, 0x54, 0x58, 0x5c, 0x60, 0x64,
    0x68, 0x6c, 0x74, 0x78, 0x7c, 0x80, 0x20, 0x24,
];
impl Source {
    #[must_use]
    pub const fn vector(self) -> u8 {
        VECTORS[self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Interrupts {
    #[id(1)]
    pending: [u64; 24],
    #[id(2)]
    priority: [u8; 22],
    #[id(3)]
    serial: u64,
    #[id(4)]
    pub iimc: u8,
    #[id(5)]
    pub selectors: [u8; 4],
    #[id(6)]
    pub sampled_channel: u8,
    #[id(7)]
    pub pins: u32,
}
impl Interrupts {
    /// The register map resets the INTE levels, IIMC and the DMA start
    /// selectors to zero. The MCU sets the idle pin levels itself.
    pub const RESET: Self = Self {
        // No request is pending, so no request number has been given out.
        pending: [0; 24],
        serial: 0,
        priority: [0; 22],
        iimc: 0,
        selectors: [0; 4],
        // No DMA start has been sampled.
        sampled_channel: 0,
        pins: 0,
    };

    pub fn valid(&self) -> bool {
        self.priority.iter().all(|&p| p <= 7)
            && self.iimc <= 7
            && self.selectors.iter().all(|&s| s < 32)
            && self.sampled_channel < 4
            && self.pending.iter().all(|&id| id <= self.serial)
    }
    pub fn request(&mut self, source: Source) {
        let id = &mut self.pending[source as usize];
        if *id == 0 {
            self.serial = self.serial.wrapping_add(1).max(1);
            *id = self.serial;
        }
    }
    pub fn clear(&mut self, source: Source) {
        self.pending[source as usize] = 0;
    }
    pub fn id(&self, source: Source) -> u64 {
        self.pending[source as usize]
    }
    pub fn pending(&self, source: Source) -> bool {
        self.pending[source as usize] != 0
    }
    pub fn read(&self, addr: u8) -> u8 {
        let i = usize::from(addr - 0x70) * 2;
        (u8::from(self.pending[i] != 0) << 3) | (u8::from(self.pending[i + 1] != 0) << 7)
    }
    pub fn write(&mut self, addr: u8, value: u8) {
        for n in 0..2 {
            let i = usize::from(addr - 0x70) * 2 + n;
            let nibble = value >> (n * 4);
            self.priority[i] = nibble & 7;
            if nibble & 8 == 0 {
                self.pending[i] = 0;
            }
        }
    }
    /// Update one maskable source's priority without touching its pending latch
    /// or its INTE nibble partner (`VECT_INTLVSET`, S-NGP-SYS §8).
    pub fn set_priority(&mut self, source: Source, level: u8) {
        if let Some(slot) = self.priority.get_mut(source as usize) {
            *slot = level & 7;
        }
    }
    pub fn pin(&mut self, src: Source, high: bool, falling: bool) {
        let mask = 1 << src as u8;
        if (self.pins & mask != 0) == high {
            return;
        }
        self.pins ^= mask;
        let active = match src {
            Nmi => !high || self.iimc & 1 != 0,
            Int0 => {
                if !high && self.iimc & 2 != 0 {
                    self.clear(src);
                }
                high && self.iimc & 4 != 0
            }
            Source::Int4 | Source::Int6 => high != falling,
            Source::Int5 | Source::Int7 => high,
            _ => false,
        };
        if active {
            self.request(src);
        }
    }
    pub fn wake(&self) -> bool {
        self.iimc & 4 != 0 && self.pending(Int0)
    }

    // Sample routing once. The CPU applies retiring IFF, so no masked
    // request can be lost when EI or RETI itself supplies the boundary.
    pub fn sample(&mut self) -> Offer {
        self.sampled_channel = 0;
        for src in [Nmi, Watchdog] {
            if self.pending(src) {
                return Offer {
                    vector: src.vector(),
                    id: self.pending[src as usize],
                    level: 7,
                    dma: false,
                };
            }
        }
        for (channel, &selector) in (0u8..).zip(&self.selectors) {
            if let Some(i) = VECTORS[..18].iter().position(|&v| v / 4 == selector) {
                if self.pending[i] != 0 && (i != 0 || self.wake()) {
                    self.sampled_channel = channel;
                    return Offer {
                        level: 6,
                        vector: VECTORS[i],
                        id: self.pending[i],
                        dma: true,
                    };
                }
            }
        }
        let mut best = Offer::NONE;
        for (i, &level) in self.priority.iter().enumerate() {
            let vector = VECTORS[i];
            if self.pending[i] != 0
                && (i != 0 || self.wake())
                && (1..=6).contains(&level)
                && (level > best.level || level == best.level && vector < best.vector)
            {
                best = Offer {
                    level,
                    vector,
                    id: self.pending[i],
                    dma: false,
                };
            }
        }
        best
    }
    pub fn acknowledge(&mut self, offer: Offer) -> u8 {
        let Some(i) = VECTORS.iter().position(|&v| v == offer.vector) else {
            return Int0.vector();
        };
        if offer.id == 0 || self.pending[i] != offer.id {
            return Int0.vector();
        }
        if offer.dma || i != 0 || self.iimc & 2 == 0 || self.pins & 1 == 0 {
            self.pending[i] = 0;
        }
        offer.vector
    }
}

impl Interrupts {
    /// A read-only copy for the debugger's viewers.
    pub(super) fn view(&self) -> super::view::IrqView {
        let mut levels = [7; 24];
        levels[..22].copy_from_slice(&self.priority);
        let pending = self
            .pending
            .iter()
            .enumerate()
            .filter(|(_, id)| **id != 0)
            .fold(0, |bits, (i, _)| bits | 1 << i);
        super::view::IrqView {
            pending,
            levels,
            iimc: self.iimc,
            dma_vectors: self.selectors,
            pins: self.pins,
        }
    }
}
