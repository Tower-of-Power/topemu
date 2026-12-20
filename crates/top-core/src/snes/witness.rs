// SPDX-License-Identifier: MPL-2.0
//! Timed PPU register strobes at the board boundary (ADR-0028 §3).
//!
//! A strobe is applied after PPU work due at the same master edge. Keep
//! strobes in delivery order, including repeated writes to the same port:
//! scroll, VRAM and CGRAM ports can give each write a separate effect.
//! The board streams writes through its physical bus observer and saves the
//! last strobe per port for inspection at a cut.

use super::ppu::Raster;
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusSource {
    Cpu,
    Mdma(u8),
    Hdma(u8),
}

impl BusSource {
    #[must_use]
    pub const fn channel(self) -> Option<u8> {
        match self {
            Self::Cpu => None,
            Self::Mdma(channel) | Self::Hdma(channel) => Some(channel),
        }
    }

    pub(super) const fn code(self) -> u8 {
        match self {
            Self::Cpu => 0,
            Self::Mdma(channel) => channel + 1,
            Self::Hdma(channel) => channel + 9,
        }
    }
}

/// A byte latched at a PPU write port, in board master-clock coordinates.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RasterWrite {
    pub master: u64,
    pub frame: u64,
    pub v: u16,
    pub dot: u16,
    pub h_clock: u16,
    pub register: u16,
    pub value: u8,
    source: u8,
}

pod_struct!(RasterWrite {
    1 => master: u64, 2 => frame: u64, 3 => v: u16, 4 => dot: u16,
    5 => h_clock: u16, 6 => register: u16, 7 => value: u8, 8 => source: u8,
});

impl RasterWrite {
    #[must_use]
    pub const fn source(self) -> BusSource {
        match self.source {
            0 => BusSource::Cpu,
            1..=8 => BusSource::Mdma(self.source - 1),
            _ => BusSource::Hdma(self.source - 9),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Witness {
    last: [Option<RasterWrite>; 0x34],
}

pod_struct!(Witness { 1 => last: [Option<RasterWrite>; 52] });

impl Default for Witness {
    fn default() -> Self {
        Self { last: [None; 0x34] }
    }
}

impl Witness {
    pub(super) fn record(
        &mut self,
        beam: Raster,
        master: u64,
        register: u16,
        value: u8,
        source: BusSource,
    ) -> Option<RasterWrite> {
        let slot = self
            .last
            .get_mut(usize::from(register.checked_sub(0x2100)?))?;
        let write = RasterWrite {
            master,
            frame: beam.frame,
            v: beam.v,
            dot: beam.dot(),
            h_clock: beam.h,
            register,
            value,
            source: source.code(),
        };
        *slot = Some(write);
        Some(write)
    }

    #[must_use]
    pub(super) fn last(&self, register: u16) -> Option<RasterWrite> {
        self.last
            .get(usize::from(register.checked_sub(0x2100)?))
            .copied()
            .flatten()
    }

    #[must_use]
    pub(super) fn valid(&self, master: u64) -> bool {
        (0x2100..=0x2133)
            .zip(self.last.iter())
            .all(|(register, write)| {
                write.is_none_or(|write| {
                    write.master < master
                        && write.register == register
                        && write.source <= 16
                        && write.v <= 312
                        && write.dot <= 340
                        && write.h_clock < 1368
                })
            })
    }
}
