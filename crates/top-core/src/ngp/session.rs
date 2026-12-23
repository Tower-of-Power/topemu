// SPDX-License-Identifier: MPL-2.0
//! What a session reads off a booted Pocket (ADR-0019 "One clock grid",
//! "Options and integrity"). Every item is a pure function of the machine
//! state or of its fixed configuration: no clock, no file and no host input
//! enters here.
//!
//! # Field cut
//!
//! A field ends at the first strictly future entry of the raster into line
//! 152, the vertical-blank transition (ADR-0019, "One clock grid"). The
//! prediction reads the raster the cut holds: the line counter, the
//! inclusive terminal line `REF`, and the tick of the next raster event. It
//! is recomputed at every cut, so a mid-field `REF` write displaces the
//! interval instead of changing a promised target.
//!
//! 1. A line that is still drawing ends [`top_k2ge::LINE_TICKS`] minus
//!    [`top_k2ge::DRAW_TICKS`] after its drawing-end event. Any other line
//!    ends at the next event.
//! 2. From a line below 152, line 152 starts after the remaining lines. From
//!    line 152 or later the raster first wraps after the terminal line, then
//!    counts 152 lines. A terminal line already below the current line wraps
//!    at the end of the current line.
//! 3. An entry at the cut itself is pending, not strictly future: the
//!    exclusive cut stands before it, so the field runs a whole interval of
//!    `REF + 1` lines to the next entry.
//! 4. The longest interval is 256 lines, 263,680 ticks, inside the 257 line
//!    cap of the ADR.
//!
//! References: ADR-0019 "One clock grid"; the `top-k2ge` header for the
//! raster; the cold power-on state, which stands on a pending line 152 entry
//! at tick zero.

/// Width of the display in pixels.
pub const VIDEO_WIDTH: usize = top_k2ge::WIDTH;
/// Height of the display in lines.
pub const VIDEO_HEIGHT: usize = top_k2ge::HEIGHT;
/// Ticks of one stereo output pair on the board grid (ADR-0019 step 6).
pub const PAIR_TICKS: u64 = top_audio::ngp::PAIR_TICKS;

#[cfg(test)]
mod tests {
    use super::super::{Model, NgpExt};
    use crate::{Play, RunOutcome, System};
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_k2ge::LINE_TICKS;
    use top_time::Time;

    /// The paired reset stub of the synthetic fixtures: `LD (4000),0`-free, it
    /// only spins, so the raster is the only thing that moves.
    fn stub() -> (alloc::boxed::Box<[u8]>, alloc::boxed::Box<[u8]>) {
        let mut bios = vec![0xff; super::super::BIOS_LEN];
        let reset = [
            6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
            0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17,
            0x08, 0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
        ];
        bios[..reset.len()].copy_from_slice(&reset);
        bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
        let mut cart = vec![0xff; 0x8_0000];
        cart[..64].fill(0);
        cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        cart[35] = 16;
        cart[36..48].copy_from_slice(b"TOPEMU FIELD");
        cart[64..71].copy_from_slice(&[0xf1, 0, 0x40, 0, 0, 0x68, 0xfe]);
        (bios.into(), cart.into())
    }

    #[test]
    fn the_cold_field_is_the_default_interval_and_each_next_one_repeats_it() {
        let (bios, cart) = stub();
        let mut system =
            System::ngp_testboot(Model::Ngpc, bios, cart, NonZeroU64::MIN).expect("fixture boots");
        let mut recovery = system.slot();
        // The default terminal line is 198: 199 lines of 1,030 ticks.
        let mut expected = 0;
        for _ in 0..3 {
            expected += 199 * LINE_TICKS;
            let end = system.ngp_field_end();
            assert_eq!(end, Time::ngp(expected));
            assert_eq!(
                system.run_until(&mut Play, end, &mut recovery),
                RunOutcome::Reached(end)
            );
        }
    }
}
