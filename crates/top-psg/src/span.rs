// SPDX-License-Identifier: MPL-2.0
use crate::{NOISE_FLIP_VISITS, Psg};

/// Powers of the same linear white-noise transitions as `Psg::shift_noise`
/// (Sega 16-stage taps \[2]\[4], TI 15-stage taps \[2]\[3]\[13], numbered in
/// the crate header). Zero reseeding precedes the linear transition.
/// Each column is the image of a single input bit.
type Map = [u16; 16];

const fn apply(map: &Map, mut value: u16) -> u16 {
    let mut result = 0;
    while value != 0 {
        result ^= map[value.trailing_zeros() as usize];
        value &= value - 1;
    }
    result
}

const fn powers(discrete: bool) -> [Map; 64] {
    let mut maps = [[0; 16]; 64];
    let mut bit = 0;
    while bit < 16 {
        let v = 1u16 << bit;
        maps[0][bit] = if discrete {
            (v >> 1) | (((v ^ (v >> 1)) & 1) << 14)
        } else {
            (v << 1) | (((v >> 15) ^ (v >> 12)) & 1)
        };
        bit += 1;
    }
    let mut power = 1;
    while power < 64 {
        bit = 0;
        while bit < 16 {
            maps[power][bit] = apply(&maps[power - 1], maps[power - 1][bit]);
            bit += 1;
        }
        power += 1;
    }
    maps
}

static SEGA_WHITE: [Map; 64] = powers(false);
static TI_WHITE: [Map; 64] = powers(true);

impl Psg {
    #[allow(clippy::needless_bitwise_bool)] // Check the adjacent pipeline latches together on each native sample.
    fn settling(&self) -> bool {
        let s = &self.st;
        s.staged_write
            | s.delayed_write
            | (s.startup_clocks != 0)
            | s.ic_pin
            | s.ic_sampled
            | s.ic_visit_sample
            | s.ic_previous_visit_sample
            | s.realign_after_release
            | s.register_reset
            | s.data_mask
            | s.restart_visits
            | s.noise_clear_next_visit
            | s.noise_write_pending
    }

    pub(super) fn advance_inputs(
        &mut self,
        mut clocks: u64,
        observe: &mut impl FnMut([u8; 4], [u8; 4]),
    ) {
        while clocks != 0 && self.settling() {
            #[cfg(any(test, feature = "path-coverage"))]
            {
                self.hits[0] += 1;
            }
            self.clock_input_observing(observe);
            clocks -= 1;
        }
        if clocks == 0 {
            return;
        }
        self.st.test_word = self.st.staged_test_word;
        while clocks != 0 {
            if clocks >= 16 && self.st.phase & 3 == 3 && self.st.visit & 15 == 1 {
                self.complete_cycles(clocks / 16);
                clocks %= 16;
            } else {
                // Advance to the next counter visit, or the cut before it.
                let distance = 4 - ((self.st.phase + 1) & 3);
                let n = u8::try_from(clocks).unwrap_or(u8::MAX).min(distance);
                let old = self.st.lfsr & 0x4000 != 0;
                let delay = self.st.noise_delay;
                self.st.phase = (self.st.phase + n) & 15;
                if n == distance {
                    self.visit_counter();
                }
                self.st.noise_delay = [
                    self.st.lfsr & 0x4000 != 0,
                    if n == 1 { delay[0] } else { old },
                    match n {
                        1 => delay[1],
                        2 => delay[0],
                        _ => old,
                    },
                ];
                #[cfg(any(test, feature = "path-coverage"))]
                {
                    self.hits[1] += 1;
                }
                clocks -= u64::from(n);
            }
        }
    }

    /// Fold stable groups just after a noise compare. Each group visits
    /// the three tones and then noise. The first visit publishes the
    /// previous four comparisons and the second samples the new source
    /// sign (single-source \[4], see the crate header). Count its rising
    /// edges, including any from a live period decrease at the first
    /// compare, to preserve the same phase as the per-clock path.
    fn complete_cycles(&mut self, cycles: u64) {
        let rate = usize::from(self.st.regs.noise_ctrl & 3);
        let source = if rate == 3 { 2 } else { 1 };
        #[cfg(any(test, feature = "path-coverage"))]
        {
            self.hits[2 + usize::from(rate == 3)] += 1;
        }
        let first_signs = self.st.signs ^ (self.st.overflow & 15);
        let high = first_signs & source != 0;
        let mut shifts = u64::from(high && !self.st.noise_clock);
        self.st.signs = first_signs;
        // For a single group the upper nibble is the previous group's
        // comparisons, which may have used different period registers.
        let prior_compares = self.st.overflow << 4;
        self.st.overflow = 0;
        let periods = self
            .st
            .regs
            .periods
            .map(|p| self.cfg.variant.effective_period(p));
        for (i, period) in [periods[0], periods[1], periods[2], NOISE_FLIP_VISITS[rate]]
            .into_iter()
            .enumerate()
        {
            let bit = 8 >> i;
            let index = (usize::from(self.st.phase >> 2) + 1 + i) & 3;
            let counter = &mut self.st.counters[index];
            if cycles == 1 {
                let wrap = *counter >= period;
                *counter = if wrap { 1 } else { *counter + 1 };
                self.st.overflow |= u8::from(wrap) * bit;
                continue;
            }
            // A live period reduction forces the very next visit to wrap.
            let elapsed = u64::from((*counter).min(period) - 1) + cycles;
            let period = u64::from(period);
            let flips = (elapsed - 1) / period;
            let remainder = elapsed % period;
            *counter = u16::try_from(remainder + 1).unwrap_or(1);
            if flips & 1 != 0 {
                self.st.signs ^= bit;
            }
            if bit == source {
                shifts += if high { flips / 2 } else { flips.div_ceil(2) };
            }
            if remainder == 0 {
                self.st.overflow |= bit;
            }
            if remainder == 1 || period == 1 {
                self.st.overflow |= bit << 4;
            }
        }
        if cycles == 1 {
            self.st.overflow = prior_compares | (self.st.overflow & 15);
        }
        self.st.visit = 0x11;
        self.st.noise_clock = self.st.signs & source != 0;
        self.advance_noise(shifts);
        self.st.noise_delay = [self.st.lfsr & 0x4000 != 0; 3];
    }

    /// Advance the same rising-edge sequence as the per-clock path. After
    /// reseeding if needed, periodic feedback recirculates over 15 or
    /// 16 stages \[2]\[4]\[13]. White feedback uses the linear transition.
    fn advance_noise(&mut self, mut shifts: u64) {
        if shifts == 0 {
            return;
        }
        if self.st.lfsr == 0 {
            #[cfg(any(test, feature = "path-coverage"))]
            {
                self.hits[4] += 1;
            }
            self.shift_noise();
            shifts -= 1;
        }
        let discrete = self.cfg.variant.is_discrete();
        if self.st.regs.noise_ctrl & 4 == 0 {
            #[cfg(any(test, feature = "path-coverage"))]
            {
                self.hits[5] += 1;
            }
            let v = self.st.lfsr;
            self.st.lfsr = if discrete {
                let rotation = (shifts % 15) as u32;
                ((v >> rotation) | (v << (15 - rotation))) & 0x7fff
            } else {
                v.rotate_left((shifts % 16) as u32)
            };
        } else {
            #[cfg(any(test, feature = "path-coverage"))]
            {
                self.hits[6] += 1;
            }
            let maps = if discrete { &TI_WHITE } else { &SEGA_WHITE };
            while shifts != 0 {
                self.st.lfsr = apply(&maps[shifts.trailing_zeros() as usize], self.st.lfsr);
                shifts &= shifts - 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use self::std::vec::Vec;
    use crate::{MASTER_TICKS_PER_INPUT as INPUT, Psg, PsgConfig, Variant};

    #[test]
    fn register_step_reports_immediate_attenuation_write() {
        let mut psg = Psg::sms_direct_boot(PsgConfig {
            variant: Variant::SegaVdp,
        });
        psg.write(0x93);
        let mut updates = Vec::new();
        psg.advance_master_ticks_observing_attenuation(INPUT, |old, new| updates.push((old, new)));
        assert_eq!(updates, [([15; 4], [3, 15, 15, 15])]);
    }

    #[test]
    fn non_register_step_reports_delayed_attenuation_write() {
        let mut psg = Psg::sms_direct_boot(PsgConfig {
            variant: Variant::SegaVdp,
        });
        psg.advance_master_ticks(INPUT);
        psg.write(0xb4);
        let mut updates = Vec::new();
        psg.advance_master_ticks_observing_attenuation(INPUT, |old, new| updates.push((old, new)));
        assert!(updates.is_empty());
        psg.advance_master_ticks_observing_attenuation(INPUT, |old, new| updates.push((old, new)));
        assert_eq!(updates, [([15; 4], [15, 4, 15, 15])]);
    }

    #[test]
    fn reset_reports_broadcast_and_attenuation_clear() {
        let mut psg = Psg::sms_direct_boot(PsgConfig {
            variant: Variant::SegaVdp,
        });
        psg.write(0x93);
        psg.advance_master_ticks(INPUT);
        psg.set_ic(true);
        let mut updates = Vec::new();
        psg.advance_master_ticks_observing_attenuation(16 * INPUT, |old, new| {
            if old != new {
                updates.push((old, new));
            }
        });
        assert_eq!(updates, [([3, 15, 15, 15], [3; 4]), ([3; 4], [15; 4])]);
    }

    #[test]
    fn span_paths_match_each_clock_and_restore() {
        for variant in [
            Variant::SegaVdp,
            Variant::SegaVdp3155313A,
            Variant::Sn76489,
            Variant::Sn76489A,
        ] {
            let mut fast = Psg::power_on(PsgConfig { variant });
            let mut slow = Psg::power_on(PsgConfig { variant });
            let mut seed = 193_u32;
            for cut in 0..4000 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                for chip in [&mut fast, &mut slow] {
                    match cut % 29 {
                        0 => chip.write(0xe0 | (seed.to_be_bytes()[0] & 7)),
                        4 | 5 => chip.write(seed.to_be_bytes()[0]),
                        11 => chip.set_ic(true),
                        12 => chip.set_ic(false),
                        22 => chip.set_test_word(u16::from(seed.to_be_bytes()[1]) << 4),
                        _ => (),
                    }
                }
                let n = match cut % 7 {
                    0 => 4096,
                    1..=4 => seed & 15,
                    _ => seed & 255,
                };
                let saved = fast.st;
                fast.advance_inputs(u64::from(n), &mut |_, _| {});
                for _ in 0..n {
                    slow.clock_input();
                }
                assert_eq!(fast.st, slow.st, "{variant:?} cut {cut}, clocks {n}");
                assert_eq!(fast.output_milli(), slow.output_milli());
                if cut % 31 == 0 {
                    fast.st = saved;
                    let first = n / 3;
                    fast.advance_inputs(u64::from(first), &mut |_, _| {});
                    fast.advance_inputs(u64::from(n - first), &mut |_, _| {});
                    assert_eq!(fast.st, slow.st);
                }
            }
            let hits = fast.path_counts();
            assert!(hits.iter().all(|&count| count > 0), "{hits:?}");
        }
    }

    #[test]
    fn spans_entered_during_ic_recovery_match_each_clock() {
        // Each IC hold length and phase leaves a different tail of IC
        // sample, visit-restart and mask latches. Enter a span at every clock
        // of that tail, including clocks where the visit restart is the only
        // latch still set.
        for variant in [Variant::SegaVdp, Variant::Sn76489] {
            let cfg = PsgConfig { variant };
            let mut chip = Psg::power_on(cfg);
            chip.write(0xe7);
            chip.write(0xc1);
            chip.write(0x00);
            let mut restart_only = 0;
            for hold in 1..40 {
                for _ in 0..hold % 16 {
                    chip.clock_input();
                }
                chip.set_ic(true);
                for _ in 0..hold {
                    chip.clock_input();
                }
                chip.set_ic(false);
                for _ in 0..40 {
                    let mut probe = chip.st;
                    probe.restart_visits = false;
                    let fast = Psg {
                        st: probe,
                        ..Psg::power_on(cfg)
                    };
                    restart_only += u32::from(chip.st.restart_visits && !fast.settling());
                    for n in [1, 2, 3, 5, 17, 40] {
                        let mut fast = Psg::power_on(cfg);
                        fast.st = chip.st;
                        let mut slow = Psg::power_on(cfg);
                        slow.st = chip.st;
                        fast.advance_inputs(n, &mut |_, _| {});
                        for _ in 0..n {
                            slow.clock_input();
                        }
                        assert_eq!(fast.st, slow.st, "{variant:?} hold {hold}, clocks {n}");
                    }
                    chip.clock_input();
                }
            }
            assert!(restart_only > 0, "{variant:?}");
        }
    }
}
