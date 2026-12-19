// SPDX-License-Identifier: MPL-2.0
//! Cartridge multi-play link window (`$200000`/`$200001`), no-partner stub
//! (S-NG-MVS quirks 21–28, I-NG-LINK1 #1063).
//!
//! # Used in
//!
//! The three Neo Geo cartridges whose PROG board carries the NEO-COMA
//! communications microcontroller (S-NG-MVS quirk 21): Riding Hero (NGH 006),
//! League Bowling (NGH 019) and Thrash Rally (NGH 038), on both AES and MVS
//! (quirks 22 and 28).
//!
//! # Overview
//!
//! The link hardware lives on the cartridge, not on the console board
//! (quirk 22). On a single cabinet with no cable attached, the 68000 still
//! polls the two-byte window at [`LINK_STATUS_PORT`] (`$200000`) and
//! [`LINK_DATA_PORT`] (`$200001`). Leaving the window unanswered causes each
//! transaction to spin until its 4,097-read timeout (~1 frame), stalling
//! Riding Hero into slow motion and delaying Thrash Rally by ~100–210 frames
//! (quirk 26).
//!
//! [`CartLink`] owns the bus interface of that two-byte window (`read`,
//! `peek`, `write`, `reset`, `valid`) so that I-NG-LINK2 (#1065) can later
//! attach a deterministic cable between composed machines without changing
//! the 68000 bus decode in `top-core`.
//!
//! # Register / port map
//!
//! ```text
//! Address    Dir    No-partner stub behaviour (quirk 26)
//! 200000     read   flip bit 3 (LINK_STATUS_FLIP_BIT) of status and return it (starts at 0 -> first read 0x08)
//! 200001     read   return 0x00
//! 200000-01  write  claimed and ignored
//! ```
//!
//! Every other address in `$200000..=$2FFFFF` is not claimed and falls through
//! to the cartridge's banked P window.
//!
//! # Behaviour and quirks
//!
//! 1. **No-partner stub (`single-source (FBNeo)`).** Adopted contract from
//!    S-NG-MVS quirk 26 and U-2428, confirmed sufficient for all three titles
//!    on both AES and MVS by the #1064 oracle game traces (`single-source
//!    (game trace)`): `status` starts at `0`, each 68000 read of `$200000`
//!    flips bit 3 (`0x08`) and returns the new byte, `$200001` reads `0`, and
//!    writes are ignored.
//! 2. **Active on both boards regardless of `DIP_LINK_ENABLE`.** Per S-NG-MVS
//!    quirk 28 (amended by #1064), the stub is always installed on both AES
//!    and MVS whenever the cartridge profile is [`LinkProfile::Linkable`],
//!    because Thrash Rally runs its handshake even when the MVS link switch is
//!    off, while Riding Hero reads the switch itself and skips polling when
//!    off.
//! 3. **Debugger peek.** [`CartLink::peek`] returns the current latched
//!    status byte (or `0` for [`LINK_DATA_PORT`]) without flipping bit 3, so
//!    debugger inspection has no side effect (ADR-0021).
//! 4. **Reset.** [`CartLink::reset`] returns `status` to `0`, matching
//!    power-on (ADR-0021 soft-reset contract).
//!
//! # Known unknowns
//!
//! - `U-2426` — Link cabinet-number encoding (MVS DIP switches 4 and 5)
//! - `U-2427` — Link cable protocol and the 68000 window
//! - `U-2428` — Link games without a partner (real MCU answer open)
//! - `U-2429` — Link MCU firmware identity and availability
//!
//! # References
//!
//! Full citations and pinned revisions live in [`super::mvs`] (quirks 21–28,
//! references 12–15).

use crate::mvs::{LINK_DATA_PORT, LINK_STATUS_FLIP_BIT, LINK_STATUS_PORT};
use top_cart::neogeo::LinkProfile;
use top_state::pod_struct;

/// Cartridge-side multi-play link window (`$200000`/`$200001`), no-partner
/// stub (S-NG-MVS quirks 26 and 28, `single-source (FBNeo)`, U-2428).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartLink {
    /// One-byte status register; bit 3 flips on every 68000 read of `$200000`.
    status: u8,
}

pod_struct!(CartLink { 1 => status: u8 });

impl CartLink {
    /// Power-on state: `status` starts at `0`, so the first 68000 read of
    /// [`LINK_STATUS_PORT`] flips bit 3 and returns `0x08` (quirk 26).
    #[must_use]
    pub const fn power_on() -> Self {
        Self { status: 0 }
    }

    /// Soft reset: returns `status` to its power-on value (`0`).
    pub fn reset(&mut self) {
        self.status = 0;
    }

    /// The current one-byte status value (side-effect-free).
    #[must_use]
    pub const fn status(self) -> u8 {
        self.status
    }

    /// Whether `address` (low 24 bits) falls in the two-byte link window
    /// (`$200000` or `$200001`). Every other banked-window address belongs to
    /// the plain cartridge.
    #[must_use]
    pub const fn claims(address: u32) -> bool {
        matches!(address & 0xff_ffff, LINK_STATUS_PORT | LINK_DATA_PORT)
    }

    /// Handle a 68000 bus read at `address`, returning `Some(byte)` when the
    /// link window claims the address or `None` to fall through to the plain
    /// cartridge bank window.
    ///
    /// Reading [`LINK_STATUS_PORT`] flips [`LINK_STATUS_FLIP_BIT`] (bit 3) and
    /// returns the updated byte; reading [`LINK_DATA_PORT`] returns `0`
    /// without altering `status` (quirk 26, `single-source (FBNeo)`).
    pub fn read(&mut self, address: u32) -> Option<u8> {
        match address & 0xff_ffff {
            LINK_STATUS_PORT => {
                self.status ^= LINK_STATUS_FLIP_BIT;
                Some(self.status)
            }
            LINK_DATA_PORT => Some(0),
            _ => None,
        }
    }

    /// Side-effect-free peek of the two-byte link window for the debugger.
    /// Returns the current `status` byte at [`LINK_STATUS_PORT`] without
    /// flipping bit 3, `0` at [`LINK_DATA_PORT`], and `None` elsewhere.
    #[must_use]
    pub const fn peek(self, address: u32) -> Option<u8> {
        match address & 0xff_ffff {
            LINK_STATUS_PORT => Some(self.status),
            LINK_DATA_PORT => Some(0),
            _ => None,
        }
    }

    /// Handle a 68000 bus write at `address`. Returns `true` when the two-byte
    /// link window claims the write (the no-partner stub ignores the written
    /// byte, quirk 26) and `false` otherwise.
    #[allow(clippy::unused_self)] // I-NG-LINK2 (#1065) mutates device state on command writes.
    pub fn write(&mut self, address: u32, _value: u8) -> bool {
        Self::claims(address)
    }

    /// Whether a restored state is reachable for `profile`: plain cartridges
    /// hold `0`, and the no-partner stub only ever toggles
    /// [`LINK_STATUS_FLIP_BIT`].
    #[must_use]
    pub const fn valid(self, profile: LinkProfile) -> bool {
        match profile {
            LinkProfile::None => self.status == 0,
            LinkProfile::Linkable => self.status & !LINK_STATUS_FLIP_BIT == 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contract: `single-source (FBNeo)` (S-NG-MVS quirk 26, U-2428).
    #[test]
    fn no_partner_stub_flips_bit_three_on_status_reads_and_returns_zero_on_data_single_source_fbneo()
     {
        let mut link = CartLink::power_on();
        assert_eq!(link.status(), 0);
        // First read of 200000 flips 0 -> 0x08 (bit 3 = 1).
        assert_eq!(link.read(LINK_STATUS_PORT), Some(LINK_STATUS_FLIP_BIT));
        assert_eq!(link.status(), LINK_STATUS_FLIP_BIT);
        // Reading 200001 returns 0 and leaves status untouched.
        assert_eq!(link.read(LINK_DATA_PORT), Some(0));
        assert_eq!(link.status(), LINK_STATUS_FLIP_BIT);
        // Writes to either port are claimed and ignored.
        assert!(link.write(LINK_DATA_PORT, 0x20));
        assert!(link.write(LINK_STATUS_PORT, 0xff));
        assert_eq!(link.status(), LINK_STATUS_FLIP_BIT);
        // Second read of 200000 flips 0x08 -> 0x00, third flips 0x00 -> 0x08.
        assert_eq!(link.read(LINK_STATUS_PORT), Some(0));
        assert_eq!(link.read(LINK_STATUS_PORT), Some(LINK_STATUS_FLIP_BIT));
        // Only the low 24 bits count.
        assert_eq!(link.read(0xff00_0000 | LINK_STATUS_PORT), Some(0));
    }

    #[test]
    fn only_the_two_window_bytes_are_claimed_and_peek_has_no_side_effect() {
        let mut link = CartLink::power_on();
        assert!(CartLink::claims(LINK_STATUS_PORT));
        assert!(CartLink::claims(LINK_DATA_PORT));
        for other in [0x20_0002, 0x20_0003, 0x20_0100, 0x2f_ffef, 0x2f_fff0] {
            assert!(!CartLink::claims(other), "{other:#08x}");
            assert_eq!(link.read(other), None, "{other:#08x}");
            assert_eq!(link.peek(other), None, "{other:#08x}");
            assert!(!link.write(other, 0x55), "{other:#08x}");
        }
        assert_eq!(link.peek(LINK_STATUS_PORT), Some(0));
        assert_eq!(link.peek(LINK_STATUS_PORT), Some(0));
        assert_eq!(link.peek(LINK_DATA_PORT), Some(0));
        assert_eq!(link.read(LINK_STATUS_PORT), Some(LINK_STATUS_FLIP_BIT));
        assert_eq!(link.peek(LINK_STATUS_PORT), Some(LINK_STATUS_FLIP_BIT));
        assert_eq!(link.peek(LINK_STATUS_PORT), Some(LINK_STATUS_FLIP_BIT));
        link.reset();
        assert_eq!(link.status(), 0);
        assert_eq!(link.read(LINK_STATUS_PORT), Some(LINK_STATUS_FLIP_BIT));
    }

    #[test]
    fn state_validation_enforces_profile_reachability() {
        let zero = CartLink::power_on();
        let mut toggled = CartLink::power_on();
        let _ = toggled.read(LINK_STATUS_PORT);
        assert!(zero.valid(LinkProfile::None));
        assert!(zero.valid(LinkProfile::Linkable));
        assert!(!toggled.valid(LinkProfile::None));
        assert!(toggled.valid(LinkProfile::Linkable));
        for bad_byte in [0x01, 0x02, 0x04, 0x09, 0x10, 0xff] {
            let bad = CartLink { status: bad_byte };
            assert!(!bad.valid(LinkProfile::None), "{bad_byte:#04x}");
            assert!(!bad.valid(LinkProfile::Linkable), "{bad_byte:#04x}");
        }
    }
}
