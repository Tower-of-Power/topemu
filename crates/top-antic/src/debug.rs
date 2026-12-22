// SPDX-License-Identifier: MPL-2.0
//! Immutable ANTIC memory-inspection geometry. See the [chip spec](crate)
//! for CHBASE, PMBASE and the DMACTL resolution bit.

use super::Antic;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryLayout {
    /// (Start, byte count) for the mode 2–5 and mode 6–7 character sets.
    pub charset: [(u16, u16); 2],
    /// (Start, byte count) for missiles, then players 0–3.
    pub player_missile: [(u16, u16); 5],
    pub single_line: bool,
}

impl Antic {
    #[must_use]
    pub fn debug_memory_layout(&self) -> MemoryLayout {
        let state = &self.s;
        let charset = [false, true].map(|small| state.charset_geometry(small));
        let (base, stride) = state.pm_geometry();
        let player_missile = core::array::from_fn(|i| {
            let start = base + (3 + u16::try_from(i).unwrap_or_default()) * stride;
            (start, stride)
        });
        MemoryLayout {
            charset,
            player_missile,
            single_line: stride == 0x100,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Timing;

    #[test]
    fn memory_layout_masks_bases_at_both_resolutions() {
        let mut antic = Antic::new(Timing::ntsc(250..253));
        antic.write(7, 0xff);
        antic.write(9, 0xff);
        antic.begin_slot(0);
        antic.complete_pre_cpu(0);
        antic.odd_an();
        antic.finish_slot(0);
        let double = antic.debug_memory_layout();
        assert_eq!(double.charset, [(0xfc00, 0x400), (0xfe00, 0x200)]);
        assert_eq!(double.player_missile[0], (0xfd80, 0x80));
        assert_eq!(double.player_missile[4], (0xff80, 0x80));
        assert!(!double.single_line);

        antic.write(0, 0x10);
        let single = antic.debug_memory_layout();
        assert_eq!(single.player_missile[0], (0xfb00, 0x100));
        assert_eq!(single.player_missile[4], (0xff00, 0x100));
        assert!(single.single_line);
    }
}
