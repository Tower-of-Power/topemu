// SPDX-License-Identifier: MPL-2.0
//! Polynomial phases, waveform and half-clock high-pass latches, and the DAC.

use top_state::pod_struct;

/// Digital channel stems and the mixed excursion from the all-off pin voltage.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioOutput {
    /// Gated DAC codes for channels 1 through 4, each in 0..=15.
    pub stems: [u8; 4],
    /// Signed nonlinear pin level in units of 1/32767.
    pub mixed: i16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Noise {
    polynomials: [u32; 4],
    history: [u8; 5],
    init_age: u8,
}

pod_struct!(Noise {
    1 => polynomials: [u32; 4],
    2 => history: [u8; 5],
    3 => init_age: u8,
});

const WIDTHS: [u32; 4] = [4, 5, 9, 17];
const TAPS: [u32; 4] = [1, 2, 5, 5];

fn audio_taps(poly: [u32; 4]) -> u8 {
    u8::from(poly[0] & 1 != 0)
        | (u8::from(poly[1] & 1 != 0) << 1)
        | (u8::from(poly[2] & 1 != 0) << 2)
        | (u8::from(poly[3] & 0x100 != 0) << 3)
}

const fn step<const TAP: u32, const TOP: u32>(state: u32) -> u32 {
    (state >> 1) | ((!(state ^ (state >> TAP)) & 1) << TOP)
}

// The two short cycles fit in small tables indexed by shift count and old state.
const fn small_jumps<const N: usize, const TAP: u32, const TOP: u32>() -> [[u8; N]; N] {
    let mut jumps = [[0; N]; N];
    let mut state = 0;
    while state < N {
        jumps[0][state] = state.to_le_bytes()[0];
        let mut clocks = 1;
        while clocks < N {
            jumps[clocks][state] =
                step::<TAP, TOP>(jumps[clocks - 1][state] as u32).to_le_bytes()[0];
            clocks += 1;
        }
        state += 1;
    }
    jumps
}

static JUMPS4: [[u8; 15]; 15] = small_jumps::<15, 1, 3>();
static JUMPS5: [[u8; 31]; 31] = small_jumps::<31, 2, 4>();

// Within one chunk both feedback taps still come from the old word.
fn jump<const WIDTH: u32, const TAP: u32>(mut state: u32, mut clocks: u32) -> u32 {
    while clocks != 0 {
        let n = clocks.min(WIDTH - TAP);
        let feedback = !(state ^ (state >> TAP)) & ((1 << n) - 1);
        state = (state >> n) | (feedback << (WIDTH - n));
        clocks -= n;
    }
    state
}

impl Noise {
    /// All fields zero, for a scalar buffer that a save or load overwrites.
    pub(crate) const BLANK: Self = Self {
        polynomials: [0; 4],
        history: [0; 5],
        init_age: 0,
    };

    /// Cold profile of quirk 1 (U-1935).
    pub(crate) const COLD: Self = Self {
        // Unseen until INIT ends, which reseeds both (quirk 5).
        polynomials: [0; 4],
        history: [0; 5],
        // INIT has lasted long enough for RANDOM to read `$FF`.
        init_age: 9,
    };

    pub(crate) fn enter_init(&mut self) {
        self.init_age = 0;
    }

    pub(crate) fn exit_init(&mut self) {
        self.init_age = 0;
        self.polynomials = [0; 4];
        let mut previous = self.polynomials;
        for taps in &mut self.history {
            *taps = audio_taps(previous);
            // Recover bit zero from the XNOR feedback and the other old tap.
            for (i, state) in previous.iter_mut().enumerate() {
                let bit = 1 ^ ((*state >> (WIDTHS[i] - 1)) & 1) ^ ((*state >> (TAPS[i] - 1)) & 1);
                *state = ((*state << 1) | bit) & ((1 << WIDTHS[i]) - 1);
            }
        }
    }

    pub(crate) fn clock(&mut self, init: bool) {
        if init {
            if self.init_age == 9 {
                return;
            }
            self.init_age += 1;
        }
        let [p4, p5, p9, p17] = self.polynomials;
        self.polynomials = [
            step::<1, 3>(p4),
            step::<2, 4>(p5),
            step::<5, 8>(p9),
            step::<5, 16>(p17),
        ];
        // Only the four retained samples move. The oldest is discarded.
        let [h0, h1, h2, h3, _] = self.history;
        self.history = [audio_taps(self.polynomials), h0, h1, h2, h3];
    }

    pub(crate) fn advance(&mut self, init: bool, clocks: u8) {
        let clocks = if init {
            clocks.min(9 - self.init_age)
        } else {
            clocks
        };
        if clocks <= 4 {
            for _ in 0..clocks {
                self.clock(init);
            }
            return;
        }
        if init {
            self.init_age += clocks;
        }
        let skip = u32::from(clocks - 4);
        let [p4, p5, p9, p17] = self.polynomials;
        let p4 = u32::from(JUMPS4[skip as usize % 15][p4 as usize]);
        let p5 = u32::from(JUMPS5[skip as usize % 31][p5 as usize]);
        let p9 = jump::<9, 5>(p9, skip);
        let p17 = jump::<17, 5>(p17, skip);
        // The next five taps are consecutive bits, including the first feedback bit of poly4.
        let taps4 = p4 | ((!(p4 ^ (p4 >> 1)) & 1) << 4);
        self.history = core::array::from_fn(|i| {
            let shift = 4 - i;
            ((taps4 >> shift) & 1
                | ((p5 >> shift) & 1) << 1
                | ((p9 >> shift) & 1) << 2
                | ((p17 >> (8 + shift)) & 1) << 3)
                .to_le_bytes()[0]
        });
        self.polynomials = [
            u32::from(JUMPS4[4][p4 as usize]),
            u32::from(JUMPS5[4][p5 as usize]),
            jump::<9, 5>(p9, 4),
            jump::<17, 5>(p17, 4),
        ];
    }

    pub(crate) fn random(&self, audctl: u8) -> u8 {
        if self.init_age == 9 {
            return 0xff;
        }
        let raw = if audctl & 0x80 != 0 {
            self.polynomials[2]
        } else {
            self.polynomials[3] >> 8
        };
        let forced = !(0xff_u8 >> self.init_age.saturating_sub(1));
        !raw.to_le_bytes()[0] | forced
    }

    fn sample(&self, channel: usize, init: bool) -> u8 {
        if init {
            15
        } else {
            (self.history[channel] & !2) | (self.history[channel + 1] & 2)
        }
    }

    pub(crate) fn valid(&self) -> bool {
        self.init_age <= 9
            && self.history.iter().all(|&bits| bits < 16)
            && self
                .polynomials
                .iter()
                .zip(WIDTHS)
                .all(|(&state, width)| state < (1 << width) - 1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Audio {
    pub(crate) audc: [u8; 4],
    waveform: [bool; 4],
    filter: [bool; 2],
    // Each admitted timer pulse carries the phased taps to its F+2 edge.
    // Bit 7 means valid. Slot 0 is due, slot 2 is the newest borrow at F.
    waveform_pipeline: [[u8; 4]; 3],
}

pod_struct!(Audio {
    1 => audc: [u8; 4],
    2 => waveform: [bool; 4],
    3 => filter: [bool; 2],
    4 => waveform_pipeline: [[u8; 4]; 3],
});

impl Audio {
    /// All fields zero, for a scalar buffer that a save or load overwrites.
    pub(crate) const BLANK: Self = Self {
        audc: [0; 4],
        waveform: [false; 4],
        filter: [false; 2],
        waveform_pipeline: [[0; 4]; 3],
    };

    /// Cold profile of quirk 1 (U-1935).
    pub(crate) const COLD: Self = Self {
        // Every DAC at zero volume.
        audc: [0; 4],
        // Waveform and filter latches start at one.
        waveform: [true; 4],
        filter: [true; 2],
        // No timer has borrowed yet, so no pulse is on its way to F+2.
        waveform_pipeline: [[0; 4]; 3],
    };

    pub(crate) const fn preset(&mut self) {
        self.waveform = [true; 4];
    }

    pub(crate) fn select_filters(&mut self, audctl: u8) {
        for (i, latch) in self.filter.iter_mut().enumerate() {
            if audctl & (4 >> i) == 0 {
                *latch = true;
            }
        }
    }

    pub(crate) fn pipeline_empty(&self) -> bool {
        self.waveform_pipeline == [[0; 4]; 3]
    }

    pub(crate) fn watched_pipeline_empty(&self, watched: [bool; 4]) -> bool {
        let mask = u32::from_ne_bytes(watched.map(|watch| if watch { 0xff } else { 0 }));
        let [due, next, newest] = self.waveform_pipeline.map(u32::from_ne_bytes);
        (due | next | newest) & mask == 0
    }

    pub(crate) fn clock_waveform(&mut self, pulses: [bool; 4], noise: &Noise, init: bool) -> bool {
        let [due, next, newest] = self.waveform_pipeline;
        // A nonempty due slot still has to be cleared on this edge.
        if (u32::from_ne_bytes(due) | u32::from_ne_bytes(next) | u32::from_ne_bytes(newest)) != 0
            || pulses != [false; 4]
        {
            self.waveform_pipeline = [
                next,
                newest,
                core::array::from_fn(|i| {
                    if pulses[i] {
                        0x80 | noise.sample(i, init)
                    } else {
                        0
                    }
                }),
            ];
        }
        next != [0; 4]
    }

    /// An isolated pulse traverses an empty pipeline with no intervening
    /// filter, register change or cut. Use its original noise sample at F
    /// for the waveform committed on the half-clock after F+2.
    pub(crate) fn isolated_pulses(&mut self, pulses: [bool; 4], noise: &Noise, audctl: u8) {
        debug_assert!(self.pipeline_empty() && audctl & 6 == 0);
        for (i, pulse) in pulses.into_iter().enumerate() {
            if pulse {
                self.waveform[i] =
                    self.waveform_for_sample(i, audctl, 0x80 | noise.sample(i, false));
            }
        }
    }

    fn waveform_at_edge(&self, channel: usize, audctl: u8) -> bool {
        self.waveform_for_sample(channel, audctl, self.waveform_pipeline[0][channel])
    }

    fn waveform_for_sample(&self, channel: usize, audctl: u8, sample: u8) -> bool {
        let control = self.audc[channel];
        if sample == 0 || (control & 0x80 == 0 && sample & 2 == 0) {
            self.waveform[channel]
        } else if control & 0x20 != 0 {
            !self.waveform[channel]
        } else {
            let tap = if control & 0x40 != 0 {
                1
            } else if audctl & 0x80 != 0 {
                4
            } else {
                8
            };
            sample & tap != 0
        }
    }

    pub(crate) fn clock_filter(&mut self, audctl: u8) -> bool {
        // The whole-clock output already includes the due waveform edges.
        // Committing them cannot change that output, but sampling a filter can.
        if self.waveform_pipeline[0] != [0; 4] {
            self.waveform = core::array::from_fn(|i| self.waveform_at_edge(i, audctl));
        }
        if audctl & 6 == 0 {
            return false;
        }
        let newest = self.waveform_pipeline[2];
        let mut changed = false;
        for (i, latch) in self.filter.iter_mut().enumerate() {
            if audctl & (4 >> i) != 0 && newest[i + 2] != 0 {
                changed |= *latch != self.waveform[i];
                *latch = self.waveform[i];
            }
        }
        changed
    }

    pub(crate) fn output(&self, audctl: u8, whole: bool) -> AudioOutput {
        let stems = core::array::from_fn(|i| {
            let wave = if whole {
                self.waveform_at_edge(i, audctl)
            } else {
                self.waveform[i]
            };
            let gate = wave ^ self.filter.get(i).copied().unwrap_or(false);
            if gate || self.audc[i] & 0x10 != 0 {
                self.audc[i] & 15
            } else {
                0
            }
        });
        AudioOutput {
            stems,
            mixed: mix_dac(stems),
        }
    }

    pub(crate) fn valid(&self) -> bool {
        self.waveform_pipeline
            .iter()
            .flatten()
            .all(|&sample| sample == 0 || (0x80..=0x8f).contains(&sample))
    }
}

impl AudioOutput {
    /// Project the same nonlinear pin transfer with selected DACs enabled.
    #[must_use]
    pub fn mixed_with_mask(self, enabled: u16) -> i16 {
        mix_dac(core::array::from_fn(|i| {
            if enabled & (1 << i) == 0 {
                0
            } else {
                self.stems[i]
            }
        }))
    }
}

/// The pin level of four gated DAC codes (quirk 12). A presentation mixer uses
/// it to hear a subset of the channels without touching the chip.
#[must_use]
pub fn mix_dac(stems: [u8; 4]) -> i16 {
    let [a, b, c, d] = stems.map(|code| DAC_INDEX[usize::from(code & 15)]);
    let index = a + b + c + d;
    DAC[index >> 5][index & 31]
}

// Pack a row and a column contribution. Four columns sum to at most 24.
const DAC_INDEX: [usize; 16] = [0, 1, 5, 6, 32, 33, 37, 38, 64, 65, 69, 70, 96, 97, 101, 102];

// Quirk 12. Rows are n2 + 2*n3, columns are 5*n1 + n0.
const DAC: [[i16; 25]; 13] = [
    [
        0, -1002, -2004, -3006, -4008, -2171, -3173, -4175, -5178, -6180, -4342, -5345, -6347,
        -7349, -8351, -6514, -7516, -8518, -9520, -10506, -8685, -9687, -10666, -11606, -12507,
    ],
    [
        -4676, -5679, -6681, -7683, -8685, -6848, -7850, -8852, -9853, -10826, -9019, -10018,
        -10984, -11911, -12800, -11141, -12061, -12944, -13791, -14604, -13088, -13929, -14736,
        -15510, -16253,
    ],
    [
        -9353, -10344, -11297, -12211, -13088, -11452, -12360, -13230, -14066, -14867, -13372,
        -14202, -14998, -15761, -16493, -15127, -15885, -16613, -17310, -17980, -16731, -17424,
        -18089, -18727, -19339,
    ],
    [
        -13652, -14471, -15256, -16009, -16731, -15383, -16131, -16848, -17537, -18197, -16965,
        -17649, -18304, -18933, -19537, -18411, -19036, -19635, -20210, -20762, -19733, -20304,
        -20851, -21377, -21881,
    ],
    [
        -17196, -17870, -18517, -19137, -19733, -18622, -19238, -19829, -20397, -20941, -19926,
        -20489, -21029, -21547, -22045, -21117, -21632, -22125, -22599, -23054, -22206, -22676,
        -23128, -23561, -23976,
    ],
    [
        -20116, -20671, -21204, -21715, -22206, -21291, -21799, -22286, -22753, -23201, -22365,
        -22829, -23274, -23701, -24111, -23346, -23770, -24177, -24568, -24942, -24243, -24631,
        -25003, -25360, -25702,
    ],
    [
        -22522, -22979, -23418, -23839, -24243, -23490, -23908, -24309, -24694, -25063, -24374,
        -24757, -25123, -25475, -25813, -25183, -25533, -25868, -26189, -26498, -25922, -26242,
        -26548, -26842, -27124,
    ],
    [
        -24504, -24881, -25242, -25589, -25922, -25301, -25646, -25976, -26294, -26598, -26030,
        -26345, -26647, -26937, -27215, -26696, -26984, -27261, -27525, -27780, -27305, -27569,
        -27821, -28063, -28296,
    ],
    [
        -26137, -26447, -26745, -27031, -27305, -26794, -27078, -27350, -27611, -27862, -27394,
        -27654, -27903, -28142, -28371, -27943, -28181, -28408, -28626, -28836, -28445, -28662,
        -28870, -29069, -29261,
    ],
    [
        -27482, -27738, -27984, -28219, -28445, -28024, -28257, -28482, -28697, -28904, -28518,
        -28732, -28937, -29134, -29323, -28971, -29166, -29354, -29533, -29706, -29384, -29563,
        -29734, -29898, -30056,
    ],
    [
        -28591, -28802, -29004, -29198, -29384, -29037, -29229, -29414, -29592, -29762, -29444,
        -29621, -29790, -29952, -30107, -29817, -29978, -30133, -30281, -30423, -30158, -30305,
        -30446, -30582, -30711,
    ],
    [
        -29504, -29678, -29844, -30004, -30158, -29872, -30030, -30183, -30329, -30469, -30207,
        -30353, -30492, -30625, -30754, -30515, -30647, -30774, -30897, -31014, -30795, -30916,
        -31033, -31144, -31251,
    ],
    [
        -30257, -30400, -30537, -30669, -30795, -30559, -30690, -30816, -30936, -31052, -30836,
        -30956, -31070, -31180, -31286, -31089, -31198, -31303, -31404, -31500, -31320, -31420,
        -31516, -31608, -31696,
    ],
];

#[cfg(test)]
mod reference {
    use super::*;

    impl Noise {
        pub(crate) fn reference_clock(&mut self, init: bool) {
            if init {
                if self.init_age == 9 {
                    return;
                }
                self.init_age += 1;
            }
            for (i, state) in self.polynomials.iter_mut().enumerate() {
                let feedback = !(*state ^ (*state >> TAPS[i])) & 1;
                *state = (*state >> 1) | (feedback << (WIDTHS[i] - 1));
            }
            self.history.rotate_right(1);
            self.history[0] = audio_taps(self.polynomials);
        }
    }

    impl Audio {
        pub(crate) fn reference_clock_waveform(
            &mut self,
            pulses: [bool; 4],
            noise: &Noise,
            init: bool,
        ) {
            self.waveform_pipeline.rotate_left(1);
            self.waveform_pipeline[2] = core::array::from_fn(|i| {
                if pulses[i] {
                    0x80 | noise.sample(i, init)
                } else {
                    0
                }
            });
        }

        pub(crate) fn reference_clock_filter(&mut self, audctl: u8) {
            // Commit the F+2 edges using the last controls at the whole-clock cut,
            // then sample the resulting waveforms at the distinct F+1/2 cut.
            self.waveform = core::array::from_fn(|i| self.waveform_at_edge(i, audctl));
            for (i, latch) in self.filter.iter_mut().enumerate() {
                if audctl & (4 >> i) != 0 && self.waveform_pipeline[2][i + 2] != 0 {
                    *latch = self.waveform[i];
                }
            }
        }

        pub(crate) fn reference_output(&self, audctl: u8, whole: bool) -> AudioOutput {
            let stems = core::array::from_fn(|i| {
                let wave = if whole {
                    self.waveform_at_edge(i, audctl)
                } else {
                    self.waveform[i]
                };
                let gate = wave ^ self.filter.get(i).copied().unwrap_or(false);
                if gate || self.audc[i] & 0x10 != 0 {
                    self.audc[i] & 15
                } else {
                    0
                }
            });
            AudioOutput {
                stems,
                mixed: reference_mix_dac(stems),
            }
        }
    }

    fn reference_mix_dac(stems: [u8; 4]) -> i16 {
        let [n0, n1, n2, n3] = core::array::from_fn(|bit| {
            stems.iter().filter(|&&code| code & (1 << bit) != 0).count()
        });
        DAC[n2 + 2 * n3][n1 * 5 + n0]
    }

    #[test]
    fn dac_matches_bit_counts_for_every_code_combination() {
        for bits in 0..=u16::MAX {
            let [lo, hi] = bits.to_le_bytes();
            let stems = [lo & 15, lo >> 4, hi & 15, hi >> 4];
            assert_eq!(mix_dac(stems), reference_mix_dac(stems));
            // The public mixer ignores all bits above the low nibble.
            assert_eq!(
                mix_dac(stems.map(|code| code | 0xf0)),
                reference_mix_dac(stems)
            );
        }
    }
}
