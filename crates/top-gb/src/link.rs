// SPDX-License-Identifier: MPL-2.0
//! Game Boy link and optical connector types and infrared receiver timing.
//!
//! R-LINK in `top-core::gb::pair` specifies the cable wiring, the CGB
//! infrared port and `HuC` cartridge optics (§§1–3, 7–8).

use top_state::Pod;

pub const LINK_DELAY_TICKS: u64 = 1;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GbSeat {
    #[default]
    A = 0,
    B = 1,
}

impl GbSeat {
    pub const ALL: [Self; 2] = [Self::A, Self::B];

    #[must_use]
    pub const fn peer(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

/// The wired connection. Each configuration has at most one accessory.
/// `FourPlayerAdapter` is reserved for R-LINK §2.4 (#839).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerialTopology {
    Disconnected,
    PeerConsole,
    Printer(GbSeat),
    MobileAdapter(GbSeat),
    FourPlayerAdapter,
}

/// Optical routing. `ExternalEmitter` is reserved for R-LINK §8.3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrRoute {
    Disconnected,
    PairFacing,
}

#[derive(Clone, Copy, Pod)]
pub struct IrReceiver {
    #[id(1)]
    warm: u32,
    #[id(2)]
    fade: u32,
}

impl IrReceiver {
    pub const ZERO: Self = Self { warm: 0, fade: 0 };
    pub fn advance(&mut self, dt: u32, enabled: bool, lit: bool) {
        fn move_counter(value: u32, dt: u32, up: bool, ceiling: u32) -> u32 {
            if up {
                value.saturating_add(dt).min(ceiling)
            } else {
                value.saturating_sub(dt)
            }
        }
        self.warm = move_counter(self.warm, dt, enabled, 68_096);
        self.fade = move_counter(self.fade, dt, lit, 96_096);
    }

    #[must_use]
    pub fn senses(self, lit: bool, noise: u32) -> bool {
        lit && self.warm >= 64_000
            && self.fade < 50_096
            && noise < (self.warm - 64_000)
            && noise < (50_096 - self.fade)
    }

    #[must_use]
    pub const fn valid(self) -> bool {
        self.warm <= 68_096 && self.fade <= 96_096
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ir_receivers_keep_warmup_and_fade_independent() {
        let mut body = IrReceiver::ZERO;
        let mut cart = IrReceiver::ZERO;
        body.advance(68_096, true, false);
        cart.advance(68_096, true, true);
        assert!(body.senses(true, 4095));
        assert!(!cart.senses(true, 0));
        cart.advance(68_096, true, false);
        assert!(cart.senses(true, 4095));
        body.advance(68_096, false, false);
        assert!(!body.senses(true, 0));
    }
}
