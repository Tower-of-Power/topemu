// SPDX-License-Identifier: MPL-2.0
//! Original scalar implementation used for differential testing.

use super::*;

impl Pixels {
    fn reference_reload(&mut self, cycle: u8, buffer: &[u8; 48]) {
        let reload = core::mem::replace(&mut self.pending[usize::from(cycle % 5)], Reload::EMPTY);
        self.shift |= match reload.kind {
            ReloadKind::Empty => return,
            ReloadKind::Glyph => reload.bits,
            ReloadKind::Bitmap | ReloadKind::FastBitmap => buffer
                .get(usize::from(reload.bits))
                .copied()
                .unwrap_or(0xff),
        };
        self.fast_mode8 = reload.kind == ReloadKind::FastBitmap;
        self.palette = reload.palette;
        self.remaining = 8;
        self.repeat = 0;
    }

    fn reference_shift(&mut self, mode: u8) -> u8 {
        if mode < 2 {
            return 0;
        }
        let (bits, duration) = match mode {
            8 if self.fast_mode8 => (2, 2),
            8 => (2, 4),
            9 => (1, 2),
            10 => (2, 2),
            6 | 7 | 11 | 12 => (1, 1),
            _ => (2, 1),
        };
        if self.repeat != 0 {
            self.repeat -= 1;
            return self.held;
        }
        let (value, carry) = if self.remaining == 0 {
            (0, 0)
        } else {
            (self.shift >> (8 - bits), duration - 1)
        };
        self.shift <<= bits;
        self.remaining = self.remaining.saturating_sub(bits);
        self.repeat = carry;
        self.held = match (mode, value) {
            (2 | 3 | 15, _) => 4 + value,
            (_, 0) => 0,
            (6 | 7 | 9 | 11 | 12, _) => 4 + self.palette,
            (4 | 5, 3) => 6 + self.palette,
            (_, _) => 3 + value,
        };
        self.held
    }
}

impl Antic {
    pub(crate) fn reference_an(&mut self, odd: bool) -> u8 {
        let s = &mut self.s;
        let x = 2 * s.cycle + u8::from(odd);
        let mode = s.mode();
        if !odd {
            s.pixels.reference_reload(s.cycle, &s.buffer);
        }
        let raw = s.pixels.reference_shift(mode);
        let previous = core::mem::replace(&mut s.pixels.prior, raw);
        let width = s.dmactl & 3;
        let visible = (8..248).contains(&s.line);
        let extended = !visible && s.pixels.hires_blank && width != 0;
        let blank = if hires(mode) || s.pixels.hires_blank {
            3
        } else {
            2
        };
        let within_aperture = match width {
            1 => (64..192).contains(&x),
            2 => (48..208).contains(&x),
            3 => (44..222).contains(&x),
            _ => false,
        };
        if self.timing.sync_lines.contains(&s.line) && !(extended && within_aperture) {
            return 1;
        }
        if !(visible || extended && within_aperture) || !(34..222).contains(&x) {
            return blank;
        }
        if extended {
            return 4;
        }
        if !within_aperture {
            return 0;
        }
        if s.ir & 0x10 != 0 && s.hscroll & 1 != 0 {
            if hires(mode) && previous == 0 {
                4
            } else {
                previous
            }
        } else {
            raw
        }
    }
}

#[test]
fn an_matches_reference_for_loaded_shifters() {
    use crate::{Stateful, Timing};

    let mut seed = 0xedfa_5200_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed.to_le_bytes()[3]
    };
    let timing = Timing::ntsc(7..12);
    let mut fast = Antic::new(timing.clone());
    let mut slow = Antic::new(timing);
    for mode in 0..16 {
        for cycle in 0..SLOTS_PER_LINE {
            for width in 0..4 {
                let mut state = AnticState::cold();
                state.line = [7, 8, 24, 248][usize::from(next() & 3)];
                state.cycle = cycle;
                state.ir = mode | (next() & 0x10);
                state.dmactl = width;
                state.hscroll = next() & 15;
                state.buffer = [(); 48].map(|()| next());
                state.pixels = Pixels {
                    pending: [(); 5].map(|()| Reload {
                        bits: next(),
                        palette: next() & 7,
                        kind: [
                            ReloadKind::Empty,
                            ReloadKind::Glyph,
                            ReloadKind::Bitmap,
                            ReloadKind::FastBitmap,
                        ][usize::from(next() & 3)],
                    }),
                    shift: next(),
                    remaining: next() % 9,
                    held: next() & 7,
                    repeat: next() & 3,
                    palette: next() & 7,
                    prior: if next() & 1 == 0 { 0 } else { 4 + (next() & 3) },
                    hires_blank: next() & 1 != 0,
                    fast_mode8: next() & 1 != 0,
                };
                fast.load_scalars(&state);
                slow.load_scalars(&state);
                let mut expected = [0; 2];
                for odd in [false, true] {
                    expected[usize::from(odd)] = slow.reference_an(odd);
                    assert_eq!(
                        fast.an(odd),
                        expected[usize::from(odd)],
                        "{mode:x}, {cycle}, {odd}"
                    );
                    assert_eq!(fast.s, slow.s);
                }
                fast.load_scalars(&state);
                assert_eq!(fast.an_pair(), expected, "{mode:x}, {cycle}");
                assert_eq!(fast.s, slow.s);
            }
        }
    }
}
