// SPDX-License-Identifier: MPL-2.0
//! One-button ADB mouse. The caller supplies motion in device counts.
//!
//! # Register map
//!
//! Register 0 returns two bytes. The first carries the button (bit 7 clear
//! when pressed) and signed seven-bit motion down. The second has bit 7 set
//! and signed seven-bit motion right. The executable decoders [1,2] agree
//! on axis order despite the reversed labels in the comment in [1].
//! Registers 1 and 2 have no reply. Register 3 starts at address 3 with
//! handler 1, the 100-count-per-inch mouse (consensus [1,2]).
//!
//! # Behaviour and quirks
//!
//! 1. A change of button level or pending motion requests service. The
//!    button is also the activator. This model has no extended handler.
//! 2. Each axis gives as much as fits, -64 to +63. Only a successful
//!    delivery consumes motion. The signed counters saturate on input.
//! 3. Flush drops pending motion and acknowledges the current level. Reset
//!    also returns the remembered level to released.
//!
//! # Known unknowns
//!
//! U-5067 covers the counter limits, button sampling, activator and reset
//! behaviour. These are choices pending a trace of a particular mouse.
//!
//! # References
//!
//! - [1] Linux v6.12, `drivers/macintosh/adbhid.c:254-256,415-424,488-497`.
//! - [2] TMK ADB converter `99c12879c2fc87777d1eef8a525f147bb6415754`,
//!   `tmk_core/protocol/adb.h:56-60,82-92`,
//!   `converter/adb_usb/matrix.c:615-640`.

use top_state::Pod;

use crate::{ADDRESS_MOUSE, Data, Device, Link};

const HANDLER: u8 = 1;

/// A relative pointing device with the original two-byte report.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Mouse {
    #[id(1)]
    link: Link,
    #[id(2)]
    pressed: bool,
    #[id(3)]
    reported: bool,
    #[id(4)]
    right: i32,
    #[id(5)]
    down: i32,
}

impl Default for Mouse {
    fn default() -> Self {
        Self::new(0)
    }
}

fn step(counts: i32) -> i32 {
    counts.clamp(-64, 63)
}

impl Mouse {
    pub const COUNTS_PER_INCH: u16 = 100;

    /// A mouse at rest. Give each device its own seed.
    #[must_use]
    pub const fn new(seed: u16) -> Self {
        Self {
            link: Link::new(ADDRESS_MOUSE, HANDLER, seed),
            pressed: false,
            reported: false,
            right: 0,
            down: 0,
        }
    }

    /// Current button level and motion since the last sample.
    pub fn input(&mut self, pressed: bool, right: i32, down: i32) {
        self.pressed = pressed;
        self.right = self.right.saturating_add(right);
        self.down = self.down.saturating_add(down);
    }

    #[must_use]
    pub const fn pressed(&self) -> bool {
        self.pressed
    }

    /// Whether a saved link can belong to this mouse.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        let [address, handler] = self.link.default;
        address == ADDRESS_MOUSE
            && handler == HANDLER
            && self.link.handler == HANDLER
            && self.link.random != 0
    }
}

impl Device for Mouse {
    fn link(&self) -> &Link {
        &self.link
    }

    fn link_mut(&mut self) -> &mut Link {
        &mut self.link
    }

    fn reset(&mut self) {
        self.flush();
        self.reported = false;
    }

    fn flush(&mut self) {
        self.right = 0;
        self.down = 0;
        self.reported = self.pressed;
    }

    fn talk(&self, register: u8) -> Option<Data> {
        if register != 0 || !self.wants_service() {
            return None;
        }
        let axis = |counts| step(counts).to_le_bytes()[0] & 0x7F;
        let vertical = axis(self.down) | (u8::from(!self.pressed) << 7);
        Some(Data::word(u16::from_be_bytes([
            vertical,
            axis(self.right) | 0x80,
        ])))
    }

    fn sent(&mut self, register: u8) {
        if register == 0 {
            self.right -= step(self.right);
            self.down -= step(self.down);
            self.reported = self.pressed;
        }
    }

    fn listen(&mut self, _: u8, _: &Data) {}

    fn wants_service(&self) -> bool {
        self.pressed != self.reported || self.right != 0 || self.down != 0
    }

    fn knows_handler(&self, handler: u8) -> bool {
        handler == HANDLER
    }

    fn activator_pressed(&self) -> bool {
        self.pressed
    }
}
