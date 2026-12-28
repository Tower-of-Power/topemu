// SPDX-License-Identifier: MPL-2.0
//! Mega Drive board output filter: the analogue low-pass between the sound
//! chips and the audio jack, per console model.
//!
//! **Used in:** Mega Drive / Genesis Model 1 (VA1, VA2, VA3, VA6, VA6.5,
//! VA7), Model 2 (VA0, VA1, VA1.8, VA2.3, VA3, VA4), Nomad, and the two
//! combined consoles with a Mega CD inside (the JVC unit and the portable
//! Sega unit). The Mega CD, the 32X and cartridge audio join the mix after
//! this stage and are not filtered here (note 7).
//!
//! # Overview
//!
//! Every board low-passes the YM2612 and the PSG before the jack. Model 1
//! boards up to VA6.5 give both sources one first-order section between
//! 3.2 and 3.7 kHz. Later boards add a second-order section on the FM path
//! only. The filter runs once per sample of the canonical 48 kHz grid, on
//! integers, after the base conversion of each source and before the host
//! percentages. It needs no host rate and no floating point.
//!
//! # Signal path
//!
//! ```text
//! FM left  --> FM prefilter --> shared filter --> x FM %  --+
//! FM right --> FM prefilter --> shared filter --> x FM %  --+
//! PSG mono -------------------> shared filter --> x PSG % --+--> sum --> saturate
//! Mega CD, 32X, cartridge audio (not filtered here) --------+
//! ```
//!
//! "Shared" means that both sources see the same response. Whether a board
//! does it with one circuit or two is not known and makes no difference to
//! a linear filter.
//!
//! # Presets
//!
//! Nominal corners rounded to 10 Hz. "PSG %" is the board mix percentage to
//! use with the filter on (note 5).
//!
//! ```text
//! Value  Key            Shared filter          FM prefilter           PSG %  Confidence
//! 1      model1_va3     1st, 3240 Hz           -                      100    hw-measured, two units
//! 2      model1_va1     1st, 3700 Hz           -                       99    hw-measured, one unit
//! 3      model1_va2     1st, 3630 Hz           -                       91    hw-measured, one unit
//! 4      model1_va6_jp  1st, 3230 Hz           -                       94    hw-measured, one unit
//! 5      model1_va6_us  1st, 3410 Hz           -                       99    hw-measured, one unit
//! 6      model1_va65    1st, 3230 Hz           -                       95    hw-measured, one unit
//! 7      model1_va7     1st, 3130 Hz           2nd, 4690 Hz, Q 0.84    94    single-source, noisy recording
//! 8      model2_va0     1st, 3700 Hz           2nd, 4920 Hz, Q 1.18    81    single-source, linear part only
//! 9      model2_va1     1st, 3750 Hz           2nd, 5120 Hz, Q 1.18    82    single-source, linear part only
//! 10     model2_va18    1st, 3740 Hz           2nd, 5140 Hz, Q 1.18    90    single-source, linear part only
//! 11     model2_va23    1st, 3440 Hz           2nd, 7400 Hz, Q 1.11    71    hw-measured, one unit
//! 12     model2_va3     1st, 3630 Hz           2nd, 6900 Hz, Q 1.06    80    hw-measured, one unit
//! 13     model2_va4     1st, 3920 Hz           2nd, 6440 Hz, Q 1.01    93    hw-measured, one unit
//! 14     nomad          1st, 3850 Hz           2nd, 6400 Hz, Q 1.06    83    hw-measured, one unit
//! 15     xeye           2nd, 9400 Hz, Q 0.86   2nd, 5550 Hz, Q 1.01    80    hw-measured, one unit
//! 16     cdx            2nd, 17200 Hz, Q 0.48  2nd, 6280 Hz, Q 1.12    60    hw-measured, one unit
//! ```
//!
//! Value 0 is the bypass: the mixer runs the unfiltered path and gives the
//! bytes it gave before this stage existed.
//!
//! # Behaviour and quirks
//!
//! 1. **Sections.** A first-order section is `H(s) = 1 / (1 + s/w)` and a
//!    second-order one `H(s) = 1 / (1 + s/(Q·w) + (s/w)²)`, `w = 2π·f`.
//!    The corners come from the June 2020 recording set \[1]: the PSG
//!    square-wave fundamentals and odd harmonics give the PSG path
//!    directly, and the FM path is fitted against the VA3 recording with
//!    the shared section held at the PSG result (`hw-measured` or
//!    `single-source` per row above; the analysis is ours).
//! 2. **Recurrence.** Both orders use one recurrence. Values are signed
//!    64-bit PCM counts with 16 fraction bits; coefficients have 24
//!    fraction bits:
//!
//!    ```text
//!    acc  = b0·x[n] + b1·x[n-1] − a1·y[n-1] − a2·y[n-2]
//!    y[n] = (acc + 2^23) >> 24          (arithmetic shift)
//!    ```
//!
//!    The input is the source's base count shifted left by 16. The output
//!    of the last section is `(y + 2^15) >> 16`.
//! 3. **Coefficients.** With `Fs = 48000`: a first-order section has
//!    `a1 = −exp(−2πf/Fs)`, `a2 = 0`, and `b0`, `b1` chosen so that the DC
//!    gain is 1 and the magnitude equals the analogue one at 12 kHz. A
//!    second-order section has `θ = 2πf/Fs`, `d = 1/(2Q)`,
//!    `a2 = exp(−2dθ)`, `a1 = −2·exp(−dθ)·cos(θ·√(1−d²))` (`cosh` and
//!    `√(d²−1)` when `d > 1`), and `b0`, `b1` chosen so that the DC gain
//!    is 1 and the magnitude at `f` equals `Q`. With `S = 1 + a1 + a2`,
//!    `φ` the matching frequency in radians per sample, `M` the wanted
//!    magnitude and `D = |1 + a1·e^(−iφ) + a2·e^(−2iφ)|²`:
//!    `K = (S² − M²·D) / (4·sin²(φ/2))`, `b0 = (S + √(S² − 4K)) / 2`.
//!    `b0`, `a1` and `a2` are rounded after scaling by 2^24 and `b1` is
//!    derived from `b0 + b1 = 2^24 + a1 + a2`, so a constant input comes
//!    out unchanged. The tests recompute every row.
//! 4. **Error against the analogue formula.** A one-pole preset is within
//!    0.13 dB up to 15 kHz and 0.74 dB too bright at 20 kHz. A cascade is
//!    within 0.32 dB up to 15 kHz and 2.0 dB at 20 kHz, where FM is
//!    already more than 25 dB down.
//! 5. **PSG percentage.** The FM prefilter lifts 1 kHz by 0.1 to 0.25 dB.
//!    The board mix percentages were measured at the jack near 1 kHz, so
//!    with the filter on the PSG percentage is multiplied by the prefilter
//!    gain at 1010 Hz ([`MdBoardFilter::psg_percent`]). With the bypass
//!    the mix table's own percentages stay in force.
//! 6. **Seeding.** Power-on, a load of an older state and a change of
//!    preset leave the history unseeded. The next filtered sample sets
//!    every history value to its own input, so no click and no slow
//!    settling appear.
//! 7. **Expansion audio** does not pass the FM/PSG pole (`hw-measured`
//!    ratio, `single-source` conclusion, U-3832).
//! 8. **Host independence.** FM and PSG are filtered separately and the
//!    percentages are applied afterwards, so host volumes never reach the
//!    history. Saved states carry the preset and the history so that a
//!    load continues the sound, but the state hash leaves both out: runs
//!    that keep, mute or discard audio, or that select another board,
//!    compare equal. The saved history holds values only while they are
//!    those of the complete, unmuted sources: a sample
//!    whose audio is discarded, or one taken under a channel mute, leaves
//!    the saved history unseeded (`MdAudioFrontEnd::advance_before`). A
//!    run that discards audio therefore does no filter work and no PSG
//!    projection for it, and a muted run filters the audible sum with a
//!    second history that is never saved.
//! 9. **Level-dependent boards.** Model 1 VA7 and Model 2 VA0, VA1 and
//!    VA1.8 lose more treble as the level grows, so no linear filter fits
//!    them over the whole range. Their rows hold the linear part (U-3830).
//! 10. **No high-pass.** The recordings show coupling corners mostly
//!     between 6 and 24 Hz, but they include the recording interface
//!     (U-3831). The reference emulator has none either
//!     (`single-source`, \[3]).
//! 11. **Other emulators** use one filter for every model: a first-order
//!     low-pass at 3390 Hz on each source \[3], an optional first-order
//!     low-pass on the finished mix \[4], or 2840 Hz with a 20 Hz
//!     high-pass \[5]. The measured VA3 corner (3240 Hz) outranks them,
//!     and one filter for all models is wrong for Model 2 FM.
//!
//! # Measurement method
//!
//! The source is the left channel at 48 kHz in \[1]. The [test
//! generator](https://github.com/ArtemioUrbina/240pTestSuite/blob/5f55ddaa9daafef48aded7b09dd98102657bc44b/240psuite/Genesis/240p/mdfourier.c)
//! starts 96 FM notes at field 40 and 40 PSG tones at field 1960,
//! each lasting 20 NTSC fields. Apply a Hann window and zero-pad to
//! 32768 points. The fundamental and odd harmonics of a square wave
//! (amplitude proportional to 1/k) agree within 0.1 dB on one-pole units.
//! Removing the FM sample hold from VA3 fundamentals at 250 Hz to 10 kHz
//! gives a pole at 3150–3190 Hz, close to the 3236 Hz PSG result.
//! For other boards divide each FM harmonic by its VA3 counterpart,
//! restore the VA3 pole and take medians per sixth of an octave before
//! fitting the extra section. This cancels the patch but carries the
//! uncertainty of the VA3 measurement into each estimate.
//!
//! RMS fit errors in dB (PSG/FM, preset order above), from \[1]:
//! 0.06/0.28, 0.05/0.08, 0.05/0.20, 0.06/0.04, 0.06/0.05, 0.05/0.05,
//! 0.52/0.53, 0.06/0.26, 0.06/0.26, 0.06/0.26, 0.07/0.24, 0.05/0.15,
//! 0.10/0.15, 0.05/0.13, 0.12/0.19 and 0.04/0.18. VA7 is noisy.
//! The early Model 2 fits cover PSG to 5 kHz and FM to 6 kHz, VA2.3 FM
//! to 10 kHz. The Model 2 VA0/VA1 and VA3 capacitor ratios predict Q of
//! 1.18 and 1.08 for an equal-resistor Sallen-Key circuit. That topology
//! is inferred, so this check adds no independent measurement.
//!
//! # Mono outputs outside the preset table
//!
//! The mono recordings in \[1] combine both panned patches. The fits are
//! `hw-measured` for those specimens and `single-source` for each revision.
//! They cannot establish the stereo FM/PSG balance used above.
//!
//! - Genesis 3 VA1 and VA2 fit a shared second-order section near 9.1 kHz
//!   with Q 1.0 and 1.2 respectively, and a first-order FM section near
//!   7–8 kHz. The RMS error is 0.7–0.8 dB (U-0007).
//! - Model 1 VA3 mono AV fits a 3020 Hz pole and a second near 59 kHz.
//!   The VA3 preset describes the headphone jack (U-0134).
//!
//! # Known unknowns
//!
//! - U-0007: boards without a recording, unit spread, absolute level.
//! - U-3830: level-dependent treble of the LM324 output stages.
//! - U-3831: coupling corners without the recording interface.
//! - U-3832: response of the Mega CD and 32X inputs.
//!
//! # References
//!
//! 1. Artemio Urbina and contributors, [`MDFourier` Genesis and Sega CD
//!    recordings, 14 June 2020](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip).
//! 2. Artemio Urbina, [`MDFourier` report](https://junkerhq.net/MDFourier/files/mdfourier.pdf),
//!    edition of 11 December 2026, §5.6 and §5.9.
//! 3. Michael Pavone, [`BlastEm` at 2b2a182f4522](https://www.retrodev.com/repos/blastem/file/2b2a182f4522/render_audio.c),
//!    `render_audio.c:245-260,341-346`, `genesis.c:35`, `default.cfg:370`.
//! 4. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0),
//!    `core/system.c:249-285`, `libretro/libretro.c:1045-1046,1816-1834`.
//! 5. ares authors, [ares at b80f67d38312](https://github.com/ares-emulator/ares/tree/b80f67d38312648d197762121c3a27b02c0887db),
//!    `ares/md/opn2/opn2.cpp:14-15`, `ares/md/vdp/psg.cpp:7-8`.

use top_state::{pod_enum, pod_struct};

/// Fraction bits of a filter coefficient.
const COEFFICIENT_BITS: u32 = 24;
/// Fraction bits of a filtered value, in PCM counts.
const VALUE_BITS: u32 = 16;
/// Largest input magnitude, in fixed-point units: 2^17 PCM counts. Both
/// chips stay below 2^15 counts, so this never changes a real sample. It
/// bounds the products of the recurrence for any caller.
const INPUT_LIMIT: i64 = 1 << (17 + VALUE_BITS);
/// Largest history magnitude a saved state may hold (see [`MdOutputFilter::valid`]).
const HISTORY_LIMIT: i64 = INPUT_LIMIT;

/// History values per FM side: prefilter input, two prefilter outputs and
/// two shared outputs.
const FM_HISTORY: usize = 5;
/// History values of the PSG: shared input and two shared outputs.
const PSG_HISTORY: usize = 3;
/// All history values: two FM sides and the PSG.
pub const HISTORY_LEN: usize = 2 * FM_HISTORY + PSG_HISTORY;

/// One section of note 2, first or second order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Section {
    feed: [i64; 2],
    back: [i64; 2],
}

impl Section {
    /// `feed` is `b0, b1` and `back` is `a1, a2`, all scaled by 2^24.
    const fn new(feed: [i64; 2], back: [i64; 2]) -> Self {
        // Note 3: unity gain for a constant input, exactly.
        assert!(feed[0] + feed[1] == (1 << COEFFICIENT_BITS) + back[0] + back[1]);
        Self { feed, back }
    }

    /// `b0, b1, a1, a2` scaled by 2^24.
    #[must_use]
    pub const fn coefficients(&self) -> [i64; 4] {
        [self.feed[0], self.feed[1], self.back[0], self.back[1]]
    }

    /// One step of the recurrence: the new input, the previous input and
    /// the two previous outputs, newest first.
    #[inline]
    const fn step(&self, input: i64, previous: i64, outputs: [i64; 2]) -> i64 {
        let sum = self.feed[0] * input + self.feed[1] * previous
            - self.back[0] * outputs[0]
            - self.back[1] * outputs[1];
        (sum + (1 << (COEFFICIENT_BITS - 1))) >> COEFFICIENT_BITS
    }
}

/// The sections of one preset.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stages {
    /// FM only, ahead of the shared section. `None` where FM shows no
    /// further filter.
    pub fm: Option<Section>,
    /// FM and PSG alike.
    pub shared: Section,
}

const fn one_pole(feed: [i64; 2], pole: i64) -> Stages {
    Stages {
        fm: None,
        shared: Section::new(feed, [pole, 0]),
    }
}

const fn cascade(shared: Section, feed: [i64; 2], back: [i64; 2]) -> Stages {
    Stages {
        fm: Some(Section::new(feed, back)),
        shared,
    }
}

const fn first(feed: [i64; 2], pole: i64) -> Section {
    Section::new(feed, [pole, 0])
}

/// The saved board choice is a listening preference outside machine
/// identity (note 8). Presets with equal coefficients keep distinct values.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum MdBoardFilter {
    /// No filter: the mixer's unfiltered path.
    #[default]
    Bypass = 0,
    Model1Va3 = 1,
    Model1Va1 = 2,
    Model1Va2 = 3,
    Model1Va6Jp = 4,
    Model1Va6Us = 5,
    Model1Va65 = 6,
    Model1Va7 = 7,
    Model2Va0 = 8,
    Model2Va1 = 9,
    Model2Va18 = 10,
    Model2Va23 = 11,
    Model2Va3 = 12,
    Model2Va4 = 13,
    Nomad = 14,
    Xeye = 15,
    Cdx = 16,
}

pod_enum!(MdBoardFilter: u8 {
    Bypass = 0, Model1Va3 = 1, Model1Va1 = 2, Model1Va2 = 3, Model1Va6Jp = 4,
    Model1Va6Us = 5, Model1Va65 = 6, Model1Va7 = 7, Model2Va0 = 8, Model2Va1 = 9,
    Model2Va18 = 10, Model2Va23 = 11, Model2Va3 = 12, Model2Va4 = 13, Nomad = 14,
    Xeye = 15, Cdx = 16,
});

impl MdBoardFilter {
    /// The most common board: Model 1 VA3.
    pub const COMMON: Self = Self::Model1Va3;

    /// Every preset, in value order, without the bypass.
    pub const PRESETS: [Self; 16] = [
        Self::Model1Va3,
        Self::Model1Va1,
        Self::Model1Va2,
        Self::Model1Va6Jp,
        Self::Model1Va6Us,
        Self::Model1Va65,
        Self::Model1Va7,
        Self::Model2Va0,
        Self::Model2Va1,
        Self::Model2Va18,
        Self::Model2Va23,
        Self::Model2Va3,
        Self::Model2Va4,
        Self::Nomad,
        Self::Xeye,
        Self::Cdx,
    ];

    /// The key of the board mix preset with the same board, or `bypass`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Bypass => "bypass",
            Self::Model1Va3 => "model1_va3",
            Self::Model1Va1 => "model1_va1",
            Self::Model1Va2 => "model1_va2",
            Self::Model1Va6Jp => "model1_va6_jp",
            Self::Model1Va6Us => "model1_va6_us",
            Self::Model1Va65 => "model1_va65",
            Self::Model1Va7 => "model1_va7",
            Self::Model2Va0 => "model2_va0",
            Self::Model2Va1 => "model2_va1",
            Self::Model2Va18 => "model2_va18",
            Self::Model2Va23 => "model2_va23",
            Self::Model2Va3 => "model2_va3",
            Self::Model2Va4 => "model2_va4",
            Self::Nomad => "nomad",
            Self::Xeye => "xeye",
            Self::Cdx => "cdx",
        }
    }

    /// The preset of a board mix key. `bypass` and unknown keys give `None`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::PRESETS.into_iter().find(|preset| preset.key() == key)
    }

    /// The PSG percentage of the board mix with this filter on (note 5).
    /// The bypass has no percentage of its own.
    #[must_use]
    pub const fn psg_percent(self) -> Option<u8> {
        Some(match self {
            Self::Bypass => return None,
            Self::Model1Va3 => 100,
            Self::Model1Va1 | Self::Model1Va6Us => 99,
            Self::Model1Va2 => 91,
            Self::Model1Va6Jp | Self::Model1Va7 => 94,
            Self::Model1Va65 => 95,
            Self::Model2Va0 => 81,
            Self::Model2Va1 => 82,
            Self::Model2Va18 => 90,
            Self::Model2Va23 => 71,
            Self::Model2Va3 | Self::Xeye => 80,
            Self::Model2Va4 => 93,
            Self::Nomad => 83,
            Self::Cdx => 60,
        })
    }

    /// The sections of this preset (note 3), or `None` for the bypass.
    #[must_use]
    pub const fn stages(self) -> Option<Stages> {
        match self {
            Self::Bypass => None,
            preset => Some(STAGES[preset as usize - 1]),
        }
    }
}

// Shared sections that several rows use.
const P3230: Section = first([5_177_871, 606_817], -10_992_528);
const P3630: Section = first([5_681_520, 663_927], -10_431_769);
const P3700: Section = first([5_767_038, 673_558], -10_336_620);

/// Note 3, in the order of [`MdBoardFilter::PRESETS`]. Each row is checked
/// against the unity-gain identity when this table is built.
const STAGES: [Stages; 16] = [
    one_pole([5_190_780, 608_288], -10_978_148),
    Stages {
        fm: None,
        shared: P3700,
    },
    Stages {
        fm: None,
        shared: P3630,
    },
    Stages {
        fm: None,
        shared: P3230,
    },
    one_pole([5_407_709, 632_957], -10_736_550),
    Stages {
        fm: None,
        shared: P3230,
    },
    cascade(
        first([5_047_873, 591_977], -11_137_366),
        [3_418_545, 929_565],
        [-20_507_274, 8_078_168],
    ),
    cascade(P3700, [4_060_872, 1_119_972], [-21_316_868, 9_720_496]),
    cascade(
        first([5_827_656, 680_372], -10_269_188),
        [4_339_016, 1_199_535],
        [-20_745_873, 9_507_208],
    ),
    cascade(
        first([5_815_564, 679_013], -10_282_639),
        [4_367_084, 1_207_587],
        [-20_688_683, 9_486_138],
    ),
    cascade(
        first([5_445_502, 637_244], -10_694_470),
        [7_562_181, 2_153_386],
        [-14_071_785, 7_010_136],
    ),
    cascade(P3630, [6_716_855, 1_892_320], [-15_323_953, 7_155_912]),
    cascade(
        first([6_030_886, 703_138], -10_043_192),
        [5_958_966, 1_663_395],
        [-16_436_627, 7_281_772],
    ),
    cascade(
        first([5_947_737, 693_839], -10_135_640),
        [6_000_118, 1_678_780],
        [-16_709_999, 7_611_681],
    ),
    cascade(
        Section::new([9_294_246, 2_644_955], [-8_849_886, 4_011_871]),
        [4_735_361, 1_308_176],
        [-18_905_743, 8_172_064],
    ),
    cascade(
        Section::new([10_650_864, 2_346_701], [-3_933_690, 154_039]),
        [5_932_152, 1_661_790],
        [-17_236_305, 8_053_031],
    ),
];

/// The selected preset and its history: saved, but outside the state hash
/// (note 8). The history holds,
/// for each FM side, the previous prefilter input, the two previous
/// prefilter outputs and the two previous shared outputs, then for the PSG
/// the previous input and the two previous shared outputs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MdOutputFilter {
    board: MdBoardFilter,
    seeded: bool,
    history: [i64; HISTORY_LEN],
}

pod_struct!(MdOutputFilter { 1 => board: MdBoardFilter, 2 => seeded: bool, 3 => history: [i64; HISTORY_LEN] });

impl MdOutputFilter {
    /// The state of a machine without the filter, and of every state saved
    /// before the filter existed.
    pub const BYPASS: Self = Self::new(MdBoardFilter::Bypass);

    /// An unseeded filter of `board`.
    #[must_use]
    pub const fn new(board: MdBoardFilter) -> Self {
        Self {
            board,
            seeded: false,
            history: [0; HISTORY_LEN],
        }
    }

    #[must_use]
    pub const fn board(&self) -> MdBoardFilter {
        self.board
    }

    /// Whether [`Self::apply`] changes its input.
    #[must_use]
    pub const fn active(&self) -> bool {
        !matches!(self.board, MdBoardFilter::Bypass)
    }

    #[must_use]
    pub const fn seeded(&self) -> bool {
        self.seeded
    }

    /// Change the preset at a grid sample. A new value drops the history
    /// (note 6); the same value changes nothing.
    pub fn select(&mut self, board: MdBoardFilter) {
        if board != self.board {
            *self = Self::new(board);
        }
    }

    /// Drop the history. The next filtered sample seeds it again (note 6).
    /// An unseeded filter costs one test.
    #[inline]
    pub fn unseed(&mut self) {
        if self.seeded {
            *self = Self::new(self.board);
        }
    }

    /// Whether a decoded state is one this filter can have produced: an
    /// unseeded history is all zero, the bypass is never seeded, and no
    /// value exceeds the bound that keeps the recurrence inside `i64`.
    #[must_use]
    pub fn valid(&self) -> bool {
        if self.seeded {
            self.active()
                && self
                    .history
                    .iter()
                    .all(|value| (-HISTORY_LIMIT..=HISTORY_LIMIT).contains(value))
        } else {
            self.history == [0; HISTORY_LEN]
        }
    }

    /// Filter one grid sample: the two FM sides and the PSG, in PCM counts
    /// after their base conversion and before their percentages. The
    /// bypass returns its input and keeps no history.
    pub fn apply(&mut self, fm: [i64; 2], psg: i64) -> ([i64; 2], i64) {
        let Some(stages) = self.board.stages() else {
            return (fm, psg);
        };
        let fm = fm.map(Self::scale);
        let psg = Self::scale(psg);
        if !self.seeded {
            self.history[..FM_HISTORY].fill(fm[0]);
            self.history[FM_HISTORY..2 * FM_HISTORY].fill(fm[1]);
            self.history[2 * FM_HISTORY..].fill(psg);
            self.seeded = true;
        }
        let mut sides = [0; 2];
        for (side, input) in fm.into_iter().enumerate() {
            let base = side * FM_HISTORY;
            let [previous, first, second, newer, older] = [
                self.history[base],
                self.history[base + 1],
                self.history[base + 2],
                self.history[base + 3],
                self.history[base + 4],
            ];
            // Without a prefilter its "output" is the input itself, which
            // keeps the previous shared input in the same history slot.
            let middle = match stages.fm {
                Some(section) => section.step(input, previous, [first, second]),
                None => input,
            };
            let output = stages.shared.step(middle, first, [newer, older]);
            self.history[base..base + FM_HISTORY]
                .copy_from_slice(&[input, middle, first, output, newer]);
            sides[side] = Self::round(output);
        }
        let base = 2 * FM_HISTORY;
        let [previous, newer] = [self.history[base], self.history[base + 1]];
        let older = self.history[base + 2];
        let output = stages.shared.step(psg, previous, [newer, older]);
        self.history[base..].copy_from_slice(&[psg, output, newer]);
        (sides, Self::round(output))
    }

    fn scale(count: i64) -> i64 {
        count.clamp(-(1 << 17), 1 << 17) << VALUE_BITS
    }

    const fn round(value: i64) -> i64 {
        (value + (1 << (VALUE_BITS - 1))) >> VALUE_BITS
    }
}

#[cfg(test)]
#[allow(
    clippy::float_arithmetic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{MdAudioMix, MdMixer, MdProjection};
    use core::f64::consts::TAU;

    const RATE: f64 = 48_000.0;
    const ONE: f64 = 16_777_216.0;

    /// Note 3, in floating point: `b0, b1, a1, a2` from the poles, the
    /// matching frequency in radians per sample and the wanted magnitude.
    fn fit(back: [f64; 2], angle: f64, magnitude: f64) -> [i64; 4] {
        let unity = 1.0 + back[0] + back[1];
        let real = 1.0 + back[0] * angle.cos() + back[1] * (2.0 * angle).cos();
        let imaginary = -back[0] * angle.sin() - back[1] * (2.0 * angle).sin();
        let denominator = real * real + imaginary * imaginary;
        let half = (angle / 2.0).sin();
        let cross = (unity * unity - magnitude * magnitude * denominator) / (4.0 * half * half);
        let lead = f64::midpoint(unity, (unity * unity - 4.0 * cross).sqrt());
        let lead = (lead * ONE).round() as i64;
        let back = back.map(|value| (value * ONE).round() as i64);
        [
            lead,
            (1 << COEFFICIENT_BITS) + back[0] + back[1] - lead,
            back[0],
            back[1],
        ]
    }

    fn first_order(corner: f64) -> [i64; 4] {
        let match_at = 12_000.0;
        let magnitude = 1.0 / (1.0 + (match_at / corner) * (match_at / corner)).sqrt();
        fit(
            [-(-TAU * corner / RATE).exp(), 0.0],
            TAU * match_at / RATE,
            magnitude,
        )
    }

    fn second_order(corner: f64, quality: f64) -> [i64; 4] {
        let angle = TAU * corner / RATE;
        let damping = 1.0 / (2.0 * quality);
        let swing = if damping <= 1.0 {
            (angle * (1.0 - damping * damping).sqrt()).cos()
        } else {
            (angle * (damping * damping - 1.0).sqrt()).cosh()
        };
        fit(
            [
                -2.0 * (-damping * angle).exp() * swing,
                (-2.0 * damping * angle).exp(),
            ],
            angle,
            quality,
        )
    }

    /// The preset table of the module header: shared corner and Q, then
    /// the FM prefilter corner and Q. A zero Q marks a first-order section.
    const TABLE: [(MdBoardFilter, [f64; 2], Option<[f64; 2]>); 16] = [
        (MdBoardFilter::Model1Va3, [3240.0, 0.0], None),
        (MdBoardFilter::Model1Va1, [3700.0, 0.0], None),
        (MdBoardFilter::Model1Va2, [3630.0, 0.0], None),
        (MdBoardFilter::Model1Va6Jp, [3230.0, 0.0], None),
        (MdBoardFilter::Model1Va6Us, [3410.0, 0.0], None),
        (MdBoardFilter::Model1Va65, [3230.0, 0.0], None),
        (
            MdBoardFilter::Model1Va7,
            [3130.0, 0.0],
            Some([4690.0, 0.84]),
        ),
        (
            MdBoardFilter::Model2Va0,
            [3700.0, 0.0],
            Some([4920.0, 1.18]),
        ),
        (
            MdBoardFilter::Model2Va1,
            [3750.0, 0.0],
            Some([5120.0, 1.18]),
        ),
        (
            MdBoardFilter::Model2Va18,
            [3740.0, 0.0],
            Some([5140.0, 1.18]),
        ),
        (
            MdBoardFilter::Model2Va23,
            [3440.0, 0.0],
            Some([7400.0, 1.11]),
        ),
        (
            MdBoardFilter::Model2Va3,
            [3630.0, 0.0],
            Some([6900.0, 1.06]),
        ),
        (
            MdBoardFilter::Model2Va4,
            [3920.0, 0.0],
            Some([6440.0, 1.01]),
        ),
        (MdBoardFilter::Nomad, [3850.0, 0.0], Some([6400.0, 1.06])),
        (MdBoardFilter::Xeye, [9400.0, 0.86], Some([5550.0, 1.01])),
        (MdBoardFilter::Cdx, [17200.0, 0.48], Some([6280.0, 1.12])),
    ];

    #[test]
    fn coefficients_follow_from_the_named_corners() {
        for (index, (board, shared, fm)) in TABLE.into_iter().enumerate() {
            assert_eq!(board, MdBoardFilter::PRESETS[index]);
            let stages = board.stages().unwrap();
            let expected = if shared[1] > 0.0 {
                second_order(shared[0], shared[1])
            } else {
                first_order(shared[0])
            };
            assert_eq!(stages.shared.coefficients(), expected, "{board:?} shared");
            assert_eq!(
                stages.fm.map(|section| section.coefficients()),
                fm.map(|[corner, quality]| second_order(corner, quality)),
                "{board:?} FM"
            );
        }
        assert_eq!(MdBoardFilter::Bypass.stages(), None);
    }

    #[test]
    fn keys_and_values_are_one_to_one() {
        for (index, board) in MdBoardFilter::PRESETS.into_iter().enumerate() {
            assert_eq!(board as usize, index + 1);
            assert_eq!(MdBoardFilter::from_key(board.key()), Some(board));
            assert!(board.psg_percent().is_some());
        }
        assert_eq!(MdBoardFilter::from_key("bypass"), None);
        assert_eq!(MdBoardFilter::Bypass.psg_percent(), None);
        assert_eq!(MdBoardFilter::default(), MdBoardFilter::Bypass);
        assert_eq!(MdBoardFilter::COMMON.key(), "model1_va3");
    }

    /// Amplitude of a sine after the filter, over one second once settled.
    /// `psg` selects the PSG output, otherwise the left FM side.
    fn amplitude(board: MdBoardFilter, psg: bool, frequency: f64) -> f64 {
        let mut filter = MdOutputFilter::new(board);
        let (mut real, mut imaginary) = (0.0, 0.0);
        for index in 0..96_000_u32 {
            let angle = TAU * frequency * f64::from(index) / RATE;
            let input = (12_000.0 * angle.sin()).round() as i64;
            let (fm, mono) = filter.apply([input; 2], input);
            assert_eq!(fm[0], fm[1]);
            if index >= 48_000 {
                let output = if psg { mono } else { fm[0] };
                real += output as f64 * angle.cos();
                imaginary += output as f64 * angle.sin();
            }
        }
        (real * real + imaginary * imaginary).sqrt() / 24_000.0
    }

    #[test]
    fn responses_match_the_specified_gains() {
        // Gains in dB relative to 20 Hz at 1, 5, 10 and 15 kHz. Confidence
        // inherits from the preset row of the module header.
        let rows = [
            (
                MdBoardFilter::Model1Va3,
                false,
                [-0.40, -5.31, -10.25, -13.39],
            ),
            (
                MdBoardFilter::Model1Va3,
                true,
                [-0.40, -5.31, -10.25, -13.39],
            ),
            (
                MdBoardFilter::Model2Va1,
                false,
                [-0.09, -2.82, -19.38, -30.04],
            ),
            (
                MdBoardFilter::Model2Va3,
                false,
                [-0.22, -3.05, -14.24, -24.86],
            ),
            (
                MdBoardFilter::Model2Va3,
                true,
                [-0.32, -4.64, -9.37, -12.45],
            ),
            (MdBoardFilter::Xeye, false, [0.17, 1.27, -11.03, -24.06]),
        ];
        for (board, psg, expected) in rows {
            let reference = amplitude(board, psg, 20.0);
            for (frequency, wanted) in [1000.0, 5000.0, 10_000.0, 15_000.0]
                .into_iter()
                .zip(expected)
            {
                let gain = 20.0 * (amplitude(board, psg, frequency) / reference).log10();
                assert!(
                    (gain - wanted).abs() < 0.1,
                    "{board:?} psg={psg} {frequency} Hz: {gain} dB, wanted {wanted}"
                );
            }
        }
    }

    #[test]
    fn constant_levels_return_exactly_after_full_scale_switching() {
        let mut seed = 0x0123_4567_u64;
        for board in MdBoardFilter::PRESETS {
            let mut filter = MdOutputFilter::new(board);
            for _ in 0..4000 {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let bits = seed >> 33;
                let side = |bit: u64| if bits & bit == 0 { -32_737 } else { 32_737 };
                filter.apply([side(1), side(2)], if bits & 4 == 0 { 0 } else { 14_378 });
                assert!(filter.valid());
            }
            for level in [-5034, 316, 505, 547, 5856] {
                for _ in 0..600 {
                    filter.apply([level; 2], level);
                }
                for _ in 0..50 {
                    assert_eq!(filter.apply([level; 2], level), ([level; 2], level));
                }
            }
        }
    }

    #[test]
    fn first_sample_and_a_new_preset_seed_from_their_own_input() {
        let mut filter = MdOutputFilter::new(MdBoardFilter::Model2Va3);
        assert!(!filter.seeded() && filter.valid());
        assert_eq!(filter.apply([1200, -700], 345), ([1200, -700], 345));
        assert!(filter.seeded() && filter.valid());
        // A step is smoothed once the history exists.
        let (fm, psg) = filter.apply([9200, -700], 3345);
        assert!(fm[0] > 1200 && fm[0] < 9200 && fm[1] == -700);
        assert!(psg > 345 && psg < 3345);
        let before = filter;
        filter.select(MdBoardFilter::Model2Va3);
        assert_eq!(filter, before);
        filter.select(MdBoardFilter::Cdx);
        assert_eq!(filter, MdOutputFilter::new(MdBoardFilter::Cdx));
        assert_eq!(filter.apply([-40, 60], 7), ([-40, 60], 7));
        filter.unseed();
        assert_eq!(filter, MdOutputFilter::new(MdBoardFilter::Cdx));
    }

    #[test]
    fn a_split_run_continues_from_the_copied_state() {
        let input = |index: i64| {
            (
                [(index * 37) % 5000 - 2500, (index * 91) % 7000 - 3500],
                (index * 13) % 900,
            )
        };
        for board in [MdBoardFilter::COMMON, MdBoardFilter::Model2Va1] {
            let mut whole = MdOutputFilter::new(board);
            let expected: std::vec::Vec<_> = (0..500)
                .map(|index| {
                    let (fm, psg) = input(index);
                    whole.apply(fm, psg)
                })
                .collect();
            for cut in [1, 2, 137, 499] {
                let mut head = MdOutputFilter::new(board);
                for index in 0..cut {
                    let (fm, psg) = input(index);
                    head.apply(fm, psg);
                }
                let mut tail = head;
                for index in cut..500 {
                    let (fm, psg) = input(index);
                    assert_eq!(
                        tail.apply(fm, psg),
                        expected[usize::try_from(index).unwrap()]
                    );
                }
                assert_eq!(tail, whole);
            }
        }
    }

    #[test]
    fn bypass_keeps_the_unfiltered_bytes_and_no_history() {
        let mix = MdAudioMix {
            fm_percent: 73,
            psg_percent: 41,
            ..MdAudioMix::VA3
        };
        let mut filter = MdOutputFilter::BYPASS;
        for projection in [
            MdProjection::RawSlots,
            MdProjection::CompleteFrames,
            MdProjection::Reference,
        ] {
            for step in 0..64_i16 {
                let mut plain = MdMixer::power_on();
                let mut filtered = MdMixer::power_on();
                let pins = [step * 11 - 300, 200 - step * 7];
                plain.fm_slot(pins);
                filtered.fm_slot(pins);
                let psg = i32::from(step) * 60;
                assert_eq!(
                    filtered.sample_filtered_base(
                        psg,
                        mix,
                        filtered.fm_sum(),
                        projection,
                        &mut filter
                    ),
                    plain.sample_projected_base(psg, mix, plain.fm_sum(), projection)
                );
            }
        }
        assert_eq!(filter, MdOutputFilter::BYPASS);
        assert!(!filter.active() && filter.valid());
    }

    #[test]
    fn host_percentages_never_reach_the_history() {
        let run = |fm_percent, psg_percent| {
            let mix = MdAudioMix {
                fm_percent,
                psg_percent,
                ..MdAudioMix::VA3
            };
            let mut filter = MdOutputFilter::new(MdBoardFilter::Nomad);
            let mut mixer = MdMixer::power_on();
            let mut last = [0; 2];
            for step in 0..200_i16 {
                mixer.fm_slot([step * 3 - 250, 400 - step * 5]);
                let sum = mixer.fm_sum();
                last = mixer
                    .sample_filtered_base(
                        i32::from(step % 17) * 200,
                        mix,
                        sum,
                        MdProjection::Reference,
                        &mut filter,
                    )
                    .1;
            }
            (filter, last)
        };
        let (reference, loud) = run(100, 100);
        let (quiet, silent) = run(30, 0);
        assert_eq!(reference, quiet);
        assert_ne!(loud, silent);
        assert_eq!(run(0, 0), (reference, [0; 2]));
    }

    #[test]
    fn forged_histories_are_rejected() {
        let mut filter = MdOutputFilter::new(MdBoardFilter::COMMON);
        filter.history[3] = 1;
        assert!(!filter.valid());
        filter.seeded = true;
        assert!(filter.valid());
        filter.history[12] = HISTORY_LIMIT + 1;
        assert!(!filter.valid());
        let mut bypass = MdOutputFilter::BYPASS;
        bypass.seeded = true;
        assert!(!bypass.valid());
    }
}
