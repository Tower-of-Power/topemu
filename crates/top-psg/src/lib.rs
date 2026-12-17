// SPDX-License-Identifier: MPL-2.0
//! Sega PSG — SN76489-compatible tone/noise generator integrated in the VDP (315-5313 / YM7101).
//!
//! # Used in
//!
//! Mega Drive / Genesis (NTSC and PAL), including 32X and Mega CD compositions.
//! The board population below is a single-source `SEGAChips` survey \[10],
//! except where supported by the Sega manual \[12] (official).
//!
//! - Model 1 VA0–VA3 pair a discrete YM2612 with YM7101 (`MDRevisions/Models.md:7–10`).
//!   VA4–VA6.8 use YM2612 and either YM7101 (315-5313) or FC1001 (315-5313A)
//!   (Models.md:11–15, \[12] service parts and VA4 schematic). VA7 uses
//!   integrated FM and FC1004 (Models.md:16).
//! - Model 2 VA0, VA1, VA1.8 and VA3 use integrated FM and FC1004, with FF1004
//!   also reported on VA1.8 and VA3 (Models.md:22–27). `MDFourier` §5.6
//!   identifies integrated FM on its VA1.8 specimen (hw-measured \[11]).
//!   VA2 and VA2.3 use a discrete YM2612 and T9N13BF, with TC6158AF also
//!   reported for VA2.3 (Models.md:25–26, Kabuto note 4 \[9], single-source).
//!   Model 2 VA4 and Genesis 3 VA1 use FJ3002 (`Models.md:28,34`).
//!   Genesis 3 VA2 uses FQ8007 (`Models.md:35`). All three integrate FM.
//! - CDX/Multi-Mega, Wondermega variants, `LaserActive` and Aiwa use FC1004.
//!   Nomad uses FF1004. Teradrive pairs a discrete YM3438 with YM7101.
//!   Mega Jet may use FC1004 (Models.md:41–49).
//! - The shared Sega model also serves SMS2 and Game Gear direct boot \[17].
//!   Discrete SN76489 and SN76489A are reference variants (consensus \[2]\[3]\[13]).
//!
//! # Overview
//!
//! Three square-wave tones and one noise generator drive four gated DAC sections.
//! They share a single SOUND terminal (hw-measured die topology \[10]).
//! The chip model exposes the four gated attenuation indices and a native mono
//! milli-level sample each input clock (consensus \[4]\[6]\[7]). See the
//! [top-audio mixer][audio] for board gain and canonical 48 kHz output \[17].
//!
//! The PSG shares the Z80 clock (master ÷15, 45 scheduler ticks per PSG input
//! clock). Each channel gets one counter visit every 16 input clocks, or
//! 240 master clocks. The clock rates are consensus \[6]\[7]\[10]\[17]
//! (`sound/psg.c:46–47`, `vdp/psg.cpp:6,40–42` and `vdp/psg.cpp:6,17–32`,
//! `VDP/PSG/PSG_WikiRus/clk.md`). Writes and events use master time \[17].
//!
//! ```text
//! Clock                         NTSC (Hz)       PAL (Hz)
//! Master                        53,693,175      53,203,424
//! PSG input                      3,579,545       3,546,894.93
//! Visits per channel               223,721.56      221,680.93
//! ```
//!
//! # Register / port map
//!
//! ```text
//! Register     Field
//! 0, 2, 4      Tone 0/1/2 period [9:0]
//! 1, 3, 5, 7   Tone 0/1/2/noise attenuation [3:0] (0 loudest, 15 silent)
//! 6            Noise control [2] white=1 / periodic=0, [1:0] rate
//!
//! Port (MD)             Write                                  Read
//! 68K $C00011/13/15/17  Byte on D7-D0                          U-0131
//! 68K $C00010/12/14/16  Word sends D7-D0, even byte ignored    U-0131
//! Z80 $7F11/13/15/17    Byte in $7F00-$7F1F VDP window         U-0131
//! Z80 I/O $40/$41       No MD-mode PSG port                    No PSG port
//! ```
//!
//! Register fields are consensus \[2]\[4]\[6] (`ympsg.c:24–107`,
//! `sound/psg.c:240–377`). The primary addresses are official \[1] p. 92.
//! The mirrors, lane selection and read policy are detailed below.
//!
//! # Behaviour and quirks
//!
//! 1. **Register writes.** A latch byte (bit 7 set) selects a register with bits
//!    6–4 and immediately supplies its low bits at the data clock. A data byte
//!    (bit 7 clear) retains that selection and replaces tone bits 9–4 from
//!    bits 5–0, attenuation from bits 3–0 or noise control from bits 2–0.
//!    Tone data bit 6 is ignored. Common paths and noise data are consensus
//!    \[2]\[4]\[6]\[7]. MD attenuation data is single-source for the reference
//!    profile \[4], with \[6] agreement and \[7] divergence. See [`Psg::write`].
//! 2. **Tone period and phase.** Each tone toggles every N visits at a stable
//!    period N (input Hz / (32 × N)). Sega periods 0 and 1 both toggle every
//!    visit (consensus \[2]\[4]\[6]\[7]). Live period comparison keeps elapsed
//!    count across a write (single-source \[4], U-0132).
//! 3. **Noise clock and feedback.** Fixed rates flip the timer every 16, 32 or
//!    64 visits (consensus \[2]\[4]\[6]\[7]). Rate 3 samples Tone 2's actual
//!    polarity, including phase changes (single-source \[4], U-0132). Each
//!    selected rising edge steps the 16-stage LFSR. Right-shift taps are 0
//!    and 3 for white noise (hw-measured Genesis pattern \[2]). Both forms of
//!    noise-control write restart the generator (consensus \[4]\[6]\[7]).
//! 4. **Attenuation and override.** Index 15 is silent in normal operation
//!    (consensus \[4]\[6]\[7]). [`SEGA_LEVELS_MILLI`] uses the single-source
//!    YM7101 model coefficients \[4]. [`TI_LEVELS_MILLI`] uses nominal 2 dB
//!    steps \[3] (official). The VDP volume test selects one DAC section with
//!    its disabled-section baseline (single-source die-derived \[4]\[5]).
//! 5. **Reset.** At power-on the reference profile starts quiet, with
//!    period and noise control zero (consensus \[4]\[6]\[7]). The initial latch
//!    is register 0 in the reference model \[4]\[7] and 3 for the 315-5313A
//!    profile (single-source \[6]). IC enters the register pipeline at a visit
//!    step (single-source \[4]). Z80 RESET at `$A11200` resets the Z80/FM
//!    domain (consensus \[17], Z80 §13 B-04). For FC1004, system reset drives
//!    the VDP/PSG separately from the 68000 RESET instruction (single-source
//!    \[5] `md.c:104–108,142,178`, `fc1004.c:233–240,257–283`; \[17], 68000).
//! 6. **Discrete SN76489 / SN76489A.** Both profiles use period 1024 for zero
//!    and a 15-stage, 0/1-tap LFSR. The non-A part inverts the summed output
//!    (single-source \[13]\[14]). Their noise output stage and startup differ
//!    across sources. See [`Variant`] and U-0290.
//! 7. **Bus and debug clock.** Either CPU can write and software coordinates
//!    access \[1] (official). PSG writes bypass the VRAM FIFO \[17], VDP
//!    §FIFO stalls. Z80 accesses pay the existing shared-bus penalty, with
//!    DMA handling in \[6] `memz80.c:95–112,187–194` and bus acquisition in
//!    \[7] `apu/bus.cpp:58–77` (consensus, \[17] Z80 §14.3). The provisional
//!    model adds zero PSG-specific wait clocks (U-0135). With 32X attached,
//!    ending a Z80 PSG access can briefly expose the current bank address
//!    with access still active. Sega cautions against banks
//!    `$000000–$3FFFFF` and `$840000–$9FFFFF` \[1] TB #22 (official).
//!    VDP test index 1 bit 0 selects the alternate Z80/PSG clock. `BlastEm`
//!    switches from master ÷15 to ÷7 (`genesis.c:1121–1132`). Nuked-MD selects
//!    external VCLK on FC1004 (`fc1004.c:233–240,279–283`, `vdp.c:80–96`).
//!    A software probe verified the normal divider and external mux in
//!    isolation (consensus for these models \[5]\[8], U-0133 for silicon).
//! 8. **Bus lanes and reads.** MD mirror and lower-lane decode are consensus
//!    \[5]\[6]\[7]\[17]. A 68000 word still follows normal alignment rules and
//!    becomes one PSG write. `BlastEm` passes zero for even 68000 byte writes
//!    and accepts even Z80 memory writes \[8]. The MD Z80 model uses odd
//!    addresses only \[17] §11 (U-0135). Ordinary reads have no demonstrated
//!    PSG readback. The interim policy is 68000 lockup and direct Z80 `$FF`
//!    (\[17] Z80 §20 D-7, both unknown in silicon, U-0131). [`Psg::read_attenuation`]
//!    exposes model data for debug and tests.
//!
//! # Known unknowns
//!
//! - [U-0004] — Integrated ASIC differences across MD revisions.
//! - [U-0120] — Bus effect edge for timestamping writes.
//! - [U-0130] — Cold latch, counter phase, reset coupling and IC timing on hardware.
//! - [U-0131] — CPU reads, DTACK and lockup at ordinary PSG ports.
//! - [U-0132] — Live counter compare and phase across rate-3 source changes.
//! - [U-0133] — Debug clock switching edges, revision coverage and volume override gain.
//! - [U-0135] — Integrated write stalls, lane decode, subphases and bus-to-chip latency.
//! - [U-0136] — YM7101 DAC voltage transfer and load dependence.
//! - [U-0290] — Discrete SN76489 vs SN76489A noise output stage and divider evidence.
//!
//! # References
//!
//! 1. Sega, [Genesis Technical Overview 1.00, p. 92 §IV](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf)
//!    and [32X Technical Bulletin #22, 1994-09-23](https://drive.google.com/file/d/1B15s2VVDC7Ul_Ct_w2ygVig3JbY9Pnta/view).
//! 2. Maxim, [SN76489, SMS Power](https://www.smspower.org/Development/SN76489),
//!    including Charles `MacDonald`'s Genesis noise sampling.
//! 3. Texas Instruments, [SN76489AN datasheet, data transfer and attenuation](https://map.grauw.nl/resources/sound/texas_instruments_sn76489an.pdf).
//! 4. nukeykt, [Nuked-PSG at d15a168c67](https://github.com/nukeykt/Nuked-PSG/tree/d15a168c67),
//!    YM7101 die-derived model. Isolated software observations are single-source.
//! 5. nukeykt, [Nuked-MD at 594ca2a494](https://github.com/nukeykt/Nuked-MD/tree/594ca2a494),
//!    FC1004 system model with a YM7101-derived VDP sharing provenance with \[4].
//! 6. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d),
//!    paths relative to `core/`.
//! 7. ares authors, [ares at 1875ec6ec4](https://github.com/ares-emulator/ares/tree/1875ec6ec4).
//!    `sn76489.cpp/.hpp` are under `ares/component/audio/sn76489/`, other paths under `ares/md/`.
//! 8. Michael Pavone, [BlastEm at 930f80483cee](https://www.retrodev.com/repos/blastem/file/930f80483cee/genesis.c).
//! 9. Kabuto, [Mega Drive hardware notes, VDP debug register](https://www.plutiedev.com/mirror/kabuto-hardware-notes).
//! 10. `SEGAChips` contributors, [SEGAChips at 1b378b45c8](https://github.com/emu-russia/SEGAChips/tree/1b378b45c8),
//!     board survey `MDRevisions/Models.md` and die work under `VDP/PSG/`.
//! 11. `MDFourier` project, [measurement report §5](https://junkerhq.net/MDFourier/files/mdfourier.pdf)
//!     and [2020-06-14 MD/Sega CD recordings](https://junkerhq.net/MDFourier/).
//! 12. Sega, [PAL-G maintenance manual, service parts and VA4 schematic](https://gamesx.com/files/Mega_Drive_Maintenance_Manual_-_PAL-G%2C_August%2C_1992%2C_Rev._A.pdf).
//! 13. MAME contributors, [SN76496 header and device table at 0392dc17be9b](https://github.com/mamedev/mame/blob/0392dc17be9b018065f63bace3c2e473a69fb72a/src/devices/sound/sn76496.cpp).
//! 14. Wikipedia contributors, [Texas Instruments SN76489, revision 1373755338](https://en.wikipedia.org/w/index.php?title=Texas_Instruments_SN76489&oldid=1373755338).
//! 15. Artemio Urbina, [240p Test Suite PSG sweep at 9d64456e1149](https://github.com/ArtemioUrbina/240pTestSuite/blob/9d64456e11493de710b3d03f1f8f96fe42f27b59/240psuite/Genesis/240p/mdfourier.c#L418-L480).
//! 16. Tower of Power, [test-ROM census §2.7][census] and [PSG oracle manifest][oracles].
//! 17. Tower of Power, MD [VDP][vdp], [Z80][z80] and \[68000][m68k] specs,
//!     [ADR-0002][timebase], [ADR-0005 §4][canonical] and [ADR-0015][sms].
//!
//! [audio]: archived source
//! [census]: archived source
//! [oracles]: archived source
//! [vdp]: archived source
//! [z80]: archived source
//! [m68k]: archived source
//! [timebase]: archived source
//! [canonical]: archived source
//! [sms]: archived source
//! [U-0004]: archived source
//! [U-0120]: archived source
//! [U-0130]: archived source
//! [U-0131]: archived source
//! [U-0132]: archived source
//! [U-0133]: archived source
//! [U-0135]: archived source
//! [U-0136]: archived source
//! [U-0290]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod span;
pub mod t6w28;

use top_bus::{CycleReq, CycleStatus, Device, LineSink, Response, Target};
use top_state::{StateError, Stateful, pod_enum, pod_struct};
use top_time::{DomainId, Time, Z80_TICKS};

/// MD ticks per PSG input clock. Normal input is master ÷15 (consensus
/// \[7]\[10]\[17]), with one scheduler tick equal to 1/(3 × MCLK).
pub const MASTER_TICKS_PER_INPUT: u64 = Z80_TICKS as u64;
/// Input clocks between two visits of the same channel (consensus \[6]\[7]\[17]).
pub const INPUTS_PER_VISIT: u8 = 16;
/// Fixed-rate noise timer half-periods, in visits (consensus \[2]\[4]\[6]\[7],
/// `ympsg.c:109–166`, `sound/psg.c:289–304,510–540`, `sn76489.cpp:29–35`).
/// At NTSC the resulting rising-edge rates are about 6,991.3, 3,495.6 and
/// 1,747.8 Hz. At rate 3 the timer keeps running at period one while the
/// source mux selects Tone 2 instead (single-source \[4]).
const NOISE_FLIP_VISITS: [u16; 4] = [16, 32, 64, 1];
/// Baseline subtracted in the YM7101 volume-override test mode: the
/// gated-off sections' combined DAC baseline, in milli-levels (single-source
/// \[4] `ympsg.c:216–235,308–338`, U-0133).
const TEST_BASELINE_MILLI: i32 = 3177;

/// Chip identity, supplied by the machine configuration. MD uses
/// `psg-sega-vdp` independently of the analog board selection (U-0004).
///
/// # Discrete SN76489 and SN76489A
///
/// The model shares a ÷16 divider (÷8 prescaler then ÷2 tone stage),
/// period 1024 for zero, a 15-stage right-shift LFSR with 0/1 white taps
/// and a nominal 2 dB DAC table between the two TI parts (consensus
/// \[2]\[3]\[13]). The SN76489AN datasheet documents about 32 input clocks
/// for READY (official \[3], operation §§1–2 and 7). MAME uses that
/// READY window on both parts \[13]. GPGX models it as Z80 wait on SG-1000
/// (single-source \[6], `memz80.c:733–751`).
///
/// The TI SN76494N footnote specifies the part without the ÷8 stage
/// (500 kHz maximum and four clocks per load) \[3]. MAME lists SN94624 and
/// SN76494 without ÷8 and both SN76489 revisions with ÷8 \[13]. Maxim's
/// description of an SN76489N with ÷2 and 500 kHz maximum conflicts with
/// those sources \[2]. The model keeps ÷16 on both parts (U-0290).
///
/// The original part (roughly 1980–1982) inverts the summed output of
/// the A/AN part (1983 onward) for the same chip state. MAME uses this
/// polarity for SN76489 and SN94624, and its 2010 changelog credits
/// recorded samples. Wikipedia describes the original output growing
/// toward 0 V from 2.5 V (single-source lineage \[13]\[14], without a
/// published capture). Polarity matters in a mix and in sample-aligned
/// comparisons. Heard in isolation it leaves the sound unchanged.
///
/// MAME's header describes the original noise output at the last feedback
/// stage (E) and the A part one stage later (F). Its constructors instead
/// use mask `0x4000` and taps `0x01/0x02` for the original, `0x10000`
/// and taps `0x04/0x08` for A, a difference of two stages (conflicting
/// single-source evidence \[13], U-0290). Both variants use the common
/// noise output phase modeled here. Maxim measured 15 stages and 0/1
/// taps on several discrete systems, and 0/4 on the Tandy 1000
/// (hw-measured for those systems \[2]).
///
/// Original-part power-on registers are undocumented. MAME stores
/// attenuation zero (loud) on non-Sega reset, tested on SN76489A only.
/// Maxim reports random power-on values on discrete chips (single-source
/// each \[2]\[13]). Software needs to initialise both parts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    /// Sega VDP-integrated PSG (YM7101 class), the MD reference profile.
    SegaVdp = 0,
    /// Discrete TI SN76489.
    Sn76489 = 1,
    /// Discrete TI SN76489A.
    Sn76489A = 2,
    /// Sega VDP profile with the 315-5313A initial register latch (U-0130).
    SegaVdp3155313A = 3,
}

pod_enum!(Variant: u8 { SegaVdp = 0, Sn76489 = 1, Sn76489A = 2, SegaVdp3155313A = 3 });

impl Variant {
    /// Whether this is a discrete TI part rather than the Sega VDP PSG.
    #[must_use]
    pub const fn is_discrete(self) -> bool {
        match self {
            Self::SegaVdp | Self::SegaVdp3155313A => false,
            Self::Sn76489 | Self::Sn76489A => true,
        }
    }

    /// GPGX reports register 3 (Tone 1 attenuation) for 315-5313A alone
    /// (single-source \[6] `sound/psg.c:133–134`). The fallback is register 0
    /// as in the YM7101 software trace and ares \[4]\[7] (`sn76489.cpp:74–79`).
    /// The first data byte before chip setup distinguishes them (U-0130).
    const fn reset_latch(self) -> u8 {
        match self {
            Self::SegaVdp3155313A => 3,
            Self::SegaVdp | Self::Sn76489 | Self::Sn76489A => 0,
        }
    }

    /// A Sega period of zero behaves like one (consensus \[4]\[6]\[7]).
    /// The TI profile treats zero as 1024, as in GPGX's discrete timer
    /// (single-source \[6] `sound/psg.c:96–112,269–278`).
    ///
    /// At NTSC, `$0FE`, `$3FF` and `$001` give 440.4, 109.3 and
    /// 111,860.8 Hz (consensus \[2]\[4]\[6]\[7], Maxim Tone Frequencies,
    /// `ympsg.c:140–186`, `sound/psg.c:269–278,480–507`, `sn76489.cpp:22–27`).
    /// Raw YM7101 model edges for 0 and 1 agree with the GPGX event
    /// intervals and ares counter \[4]\[6]\[7]. Maxim describes constant
    /// output at those values (single-source wording \[2]). Filtering the
    /// 50% carrier leaves its half-level mean, so attenuation writes
    /// at period one can carry a baseband sample stream.
    ///
    /// `t2-period-zero` covers all three tones, changes 0 → `$3FF` → 0
    /// and 2 → 0 → 1 at each of the four write phases, and rate-3 noise
    /// clocked by Tone 2 at period zero \[4]\[16]. Changes to or from zero
    /// use the live compare after the data clock, like other period changes.
    #[must_use]
    pub const fn effective_period(self, period: u16) -> u16 {
        if self.is_discrete() && period == 0 {
            1024
        } else if period == 0 {
            1
        } else {
            period
        }
    }

    /// Integer attenuation levels in thousandths of full scale,
    /// index 0 (loudest) to 15 (silent).
    #[must_use]
    pub const fn levels_milli(self) -> [i32; 16] {
        *self.level_table()
    }

    const fn level_table(self) -> &'static [i32; 16] {
        if self.is_discrete() {
            &TI_LEVELS_MILLI
        } else {
            &SEGA_LEVELS_MILLI
        }
    }
}

/// YM7101 model attenuation in milli-levels (single-source \[4],
/// `ympsg.c:7–9` and the isolated output sweep). Indices 1, 14 and 15
/// are 0.772, 0.009 and 0 of full scale. These coefficients specify the
/// reference profile. Direct per-step voltage calibration and load
/// dependence remain open (U-0136).
pub const SEGA_LEVELS_MILLI: [i32; 16] = [
    1000, 772, 622, 485, 382, 290, 229, 174, 132, 96, 72, 51, 34, 19, 9, 0,
];
/// Nominal SN76489AN attenuation, `10^(−index/10)` for 0–14 and zero
/// for 15 (official \[3]), in integer milli-levels. This is the comparison
/// profile for the Sega table. Maxim reports about 2 dB spacing at the
/// MD output without a revision-specific table (single-source \[2]).
/// GPGX uses the ideal curve \[6] and ares halves amplitude per 6 dB \[7].
pub const TI_LEVELS_MILLI: [i32; 16] = [
    1000, 794, 631, 501, 398, 316, 251, 200, 158, 126, 100, 79, 63, 50, 40, 0,
];

/// Identity and wiring supplied by the composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgConfig {
    /// Which family member is modelled.
    pub variant: Variant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Registers {
    periods: [u16; 3],
    atten: [u8; 4],
    noise_ctrl: u8,
    latched: u8,
}

pod_struct!(Registers {
    1 => periods: [u16; 3], 2 => atten: [u8; 4], 3 => noise_ctrl: u8 => 0..8,
    4 => latched: u8 => 0..8,
});

impl Registers {
    /// While reset is active ahead of the mask, every register sees the
    /// retained bus byte each input clock (single-source \[4], see
    /// [`Psg::set_ic`]). Tone low bits always take the low nibble. A data
    /// byte also replaces tone bits 9–4, while a latch byte leaves them
    /// intact. Attenuations take bits 3–0 and noise control takes bits 2–0.
    fn broadcast(&mut self, byte: u8) {
        for period in &mut self.periods {
            let high = if byte & 0x80 == 0 {
                u16::from(byte & 0x3F) << 4
            } else {
                *period & 0x3F0
            };
            *period = high | u16::from(byte & 0xF);
        }
        self.atten = [byte & 0xF; 4];
        self.noise_ctrl = byte & 7;
    }

    fn valid(self) -> bool {
        self.periods.iter().all(|&period| period < 1024)
            && self.atten.iter().all(|&atten| atten < 16)
            && self.noise_ctrl < 8
            && self.latched < 8
    }
}

// Coalesce writes presented in one input clock without discarding writes
// to different registers or to different halves of a tone period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RegisterWrites {
    bytes: [u8; 11],
    selected: u8,
}

pod_struct!(RegisterWrites {
    1 => bytes: [u8; 11], 2 => selected: u8 => 0..8,
});

impl RegisterWrites {
    const EMPTY: Self = Self {
        bytes: [u8::MAX; 11],
        selected: 0,
    };

    /// Latch and data writes to one tone can populate separate slots.
    /// The tone data path ignores bit 6. The model's `t1-register-protocol`
    /// and `t1-data-bit6` exercise `$40`, `$3F`, `$7F`, `$55`
    /// and `$6A`, all loading only bits 5–0. Attenuation data `$7A`
    /// loads 10 and noise data `$7D` loads 5 (\[4] `ympsg.c:24–107`
    /// single-source trace, \[16]).
    fn stage(&mut self, byte: u8, selection: u8) {
        self.selected = selection;
        let target = if matches!(selection, 0 | 2 | 4) && byte & 0x80 == 0 {
            8 + (selection >> 1)
        } else {
            selection
        };
        self.bytes[usize::from(target)] = byte & 0x3F;
    }

    /// Masked writes still store a cleared value in the retained
    /// selection and re-arm the clear if it is noise control \[4]
    /// (single-source). A live attenuation update changes the active DAC
    /// level as soon as its data lands, even between tone edges
    /// (consensus \[4]\[6], `ympsg.c:216–236`, `sound/psg.c:320–369`).
    fn apply(self, regs: &mut Registers, masked: bool) -> bool {
        for (index, byte) in self.bytes.into_iter().enumerate() {
            if byte == u8::MAX {
                continue;
            }
            match index {
                0 | 2 | 4 => {
                    let period = &mut regs.periods[index / 2];
                    *period = if masked {
                        0
                    } else {
                        (*period & 0x3F0) | u16::from(byte & 15)
                    };
                }
                1 | 3 | 5 | 7 => regs.atten[index / 2] = if masked { 15 } else { byte & 15 },
                6 => regs.noise_ctrl = if masked { 0 } else { byte & 7 },
                _ => {
                    let period = &mut regs.periods[index - 8];
                    *period = if masked {
                        0
                    } else {
                        (*period & 15) | (u16::from(byte) << 4)
                    };
                }
            }
        }
        self.bytes[6] != u8::MAX
    }

    fn valid(self) -> bool {
        self.selected < 8 && self.bytes.iter().all(|&byte| byte < 64 || byte == u8::MAX)
    }
}

/// Scalar machine state of the PSG (ADR-0003).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "separately clocked chip latches"
)]
pub struct PsgState {
    regs: Registers,
    staged_writes: RegisterWrites,
    delayed_writes: RegisterWrites,
    staged_write: bool,
    delayed_write: bool,
    retained_data: u8,
    counters: [u16; 4],
    phase: u8,
    visit: u8,
    overflow: u8,
    signs: u8,
    noise_clock: bool,
    lfsr: u16,
    noise_delay: [bool; 3],
    noise_write_pending: bool,
    noise_clear_next_visit: bool,
    ic_pin: bool,
    ic_sampled: bool,
    ic_visit_sample: bool,
    ic_previous_visit_sample: bool,
    realign_after_release: bool,
    register_reset: bool,
    data_mask: bool,
    restart_visits: bool,
    startup_clocks: u8,
    test_word: u16,
    staged_test_word: u16,
    reached: u64,
    master_phase: u8,
}

impl PsgState {
    /// Internal divider tick through which the chip has advanced. Each
    /// input corresponds to 45 of these ticks on every board.
    #[must_use]
    pub const fn reached(&self) -> u64 {
        self.reached
    }

    /// Whether a board feeding whole inputs has left no partial input.
    #[must_use]
    pub const fn input_aligned(&self) -> bool {
        self.master_phase == 0
    }
}

pod_struct!(PsgState {
    1 => regs: Registers, 2 => staged_writes: RegisterWrites, 3 => delayed_writes: RegisterWrites,
    4 => retained_data: u8, 5 => counters: [u16; 4], 6 => phase: u8 => 0..16,
    7 => visit: u8, 8 => overflow: u8, 9 => signs: u8 => 0..16,
    10 => noise_clock: bool, 11 => lfsr: u16, 12 => noise_delay: [bool; 3],
    13 => noise_write_pending: bool, 14 => ic_pin: bool, 15 => ic_sampled: bool,
    16 => register_reset: bool, 17 => data_mask: bool, 18 => restart_visits: bool,
    19 => startup_clocks: u8 => 0..6, 20 => test_word: u16, 21 => staged_test_word: u16,
    22 => reached: u64, 23 => master_phase: u8 => 0..45,
    24 => staged_write: bool, 25 => delayed_write: bool, 26 => ic_visit_sample: bool,
    27 => realign_after_release: bool, 28 => noise_clear_next_visit: bool,
    29 => ic_previous_visit_sample: bool,
});

/// One channel's gated output: its attenuation index and gate level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelOut {
    /// Attenuation register value, 0 loudest and 15 silent.
    pub attenuation: u8,
    /// Whether the channel currently contributes its level.
    pub gated: bool,
}

/// Read-only view of the chip for observers and the oracle harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgView {
    /// Tone periods, registers 0/2/4.
    pub periods: [u16; 3],
    /// Attenuations: tones 0..=2 then noise.
    pub atten: [u8; 4],
    /// Noise control register 6.
    pub noise_ctrl: u8,
    /// Latched register index.
    pub latched: u8,
    /// Noise LFSR.
    pub lfsr: u16,
    /// Tone output polarities.
    pub polarity: [bool; 3],
    /// Noise output latch.
    pub noise_output: bool,
    /// Output gate in oracle order: tone 0 in bit 3, tone 1 in bit 2,
    /// tone 2 in bit 1 and noise in bit 0.
    pub gate: u8,
    /// Packed gated attenuation indices, noise in the low nibble.
    pub packed_attenuation: u16,
    /// Compare counters in visit order: noise, tone 0, tone 1, tone 2.
    pub counters: [u16; 4],
    /// Raw sign bits, including the fixed noise timer in bit 0.
    pub signs: u8,
    /// Channel visit pipeline.
    pub visit: u8,
    /// Compare result pipeline, newest result in the low bit.
    pub overflow: u8,
    /// Index of the counter being visited.
    pub visit_index: u8,
    /// IC, noise retrigger, register reset and data mask in bits 0–3.
    pub flags: u8,
    /// The sampled noise clock after source selection.
    pub noise_clock: bool,
}

/// The PSG device.
pub struct Psg {
    #[cfg(any(test, feature = "path-coverage"))]
    hits: [u64; 7],
    st: PsgState,
    cfg: PsgConfig,
}

impl Psg {
    /// Per-instance test counts in this order: settling, partial visit, fixed-clock span,
    /// tone-clock span, zero reseed, periodic shift, white shift.
    #[cfg(any(test, feature = "path-coverage"))]
    #[must_use]
    pub fn path_counts(&self) -> [u64; 7] {
        self.hits
    }

    /// Deterministic power-on uses zero tone periods and noise control, and
    /// attenuation 15, as in \[4]\[7] (`ympsg.c:24–107,256–270`,
    /// `sn76489.hpp:17–44`). GPGX zeroes stored attenuation and separately
    /// sets channel gain/output to zero \[6] (`sound/psg.c:115–137`).
    /// Audible quiet and zero tone/noise registers are consensus \[4]\[6]\[7].
    /// The external cold state and counter phase are provisional (U-0130).
    #[must_use]
    pub const fn power_on(cfg: PsgConfig) -> Self {
        let regs = Registers {
            periods: [0; 3],
            atten: [15; 4],
            noise_ctrl: 0,
            latched: cfg.variant.reset_latch(),
        };
        Self {
            #[cfg(any(test, feature = "path-coverage"))]
            hits: [0; 7],
            cfg,
            st: PsgState {
                regs,
                staged_writes: RegisterWrites::EMPTY,
                delayed_writes: RegisterWrites::EMPTY,
                staged_write: false,
                delayed_write: false,
                retained_data: 0,
                counters: [1; 4],
                phase: 0,
                visit: 8,
                overflow: 15,
                signs: 0,
                noise_clock: false,
                lfsr: 0,
                noise_delay: [false; 3],
                noise_write_pending: false,
                noise_clear_next_visit: false,
                ic_pin: false,
                ic_sampled: false,
                ic_visit_sample: false,
                ic_previous_visit_sample: false,
                realign_after_release: false,
                register_reset: false,
                data_mask: false,
                restart_visits: true,
                startup_clocks: 5,
                test_word: 0,
                staged_test_word: 0,
                reached: 0,
                master_phase: 0,
            },
        }
    }

    /// Apply the §3.2 SMS2 / Game Gear direct-boot seed (ADR-0015).
    /// Both demo boards select the Sega VDP variant.
    #[must_use]
    pub const fn sms_direct_boot(cfg: PsgConfig) -> Self {
        let mut psg = Self::power_on(cfg);
        psg.st.regs.latched = 0;
        psg.st.startup_clocks = 0;
        // No compare results precede the first visit. Zero-valued Sega
        // counters use the normal one-based representation from power_on.
        psg.st.overflow = 0;
        // The spec writes $8000 in right-shift order. The Sega engine
        // shifts left, with bit 15 as the recirculating feedback bit.
        psg.st.lfsr = 0x8000u16.reverse_bits();
        psg
    }

    /// Restores power-on chip state at the current scheduler time.
    pub fn reset(&mut self) {
        let reached = self.st.reached;
        let master_phase = self.st.master_phase;
        *self = Self::power_on(self.cfg);
        self.st.reached = reached;
        self.st.master_phase = master_phase;
    }

    /// Current scalar state.
    #[must_use]
    pub const fn state(&self) -> &PsgState {
        &self.st
    }

    /// Observer view of registers, output and chip timing.
    #[must_use]
    pub fn view(&self) -> PsgView {
        let gate = self.gates();
        let starting = self.st.startup_clocks != 0;
        // The retrigger flag falls at the register step after the pre-clear visit.
        let retrigger = self.st.noise_write_pending
            || (self.st.noise_clear_next_visit && matches!(self.st.phase & 3, 0 | 3));
        let flags = u8::from(self.st.ic_sampled)
            | (u8::from(retrigger || self.st.register_reset || starting) << 1)
            | (u8::from(self.st.register_reset || starting) << 2)
            | (u8::from(self.st.data_mask || starting) << 3);
        PsgView {
            periods: self.st.regs.periods,
            atten: self.st.regs.atten,
            noise_ctrl: self.st.regs.noise_ctrl,
            latched: self.st.regs.latched,
            lfsr: self.st.lfsr,
            polarity: [8, 4, 2].map(|mask| self.st.signs & mask != 0),
            noise_output: self.noise_output(),
            gate,
            packed_attenuation: self.read_attenuation(),
            counters: self.st.counters,
            signs: self.st.signs,
            visit: self.st.visit,
            overflow: self.st.overflow,
            visit_index: if self.st.startup_clocks == 5 {
                0
            } else {
                (self.st.phase.wrapping_sub(1) & 0xF) >> 2
            },
            flags,
            noise_clock: self.st.noise_clock,
        }
    }

    /// Side-effect-free model read of the four gated attenuation codes.
    /// Tone 0 occupies the high nibble and noise occupies the low nibble.
    /// Nuked-PSG returns the same packing as its pin trace and Nuked-MD
    /// exposes similar data via the VDP debug path (single-source \[4]\[5],
    /// shared provenance). `t7-model-reads` produced identical pin rows
    /// with and without its 27 reads, including with the volume override
    /// (\[4]\[16]). Normal CPU reads use the composition's bus policy (U-0131).
    #[must_use]
    pub fn read_attenuation(&self) -> u16 {
        self.channels().into_iter().fold(0u16, |packed, out| {
            (packed << 4) | u16::from(if out.gated { out.attenuation } else { 15 })
        })
    }

    fn override_active(&self) -> bool {
        !self.cfg.variant.is_discrete() && self.st.test_word & 0x200 != 0
    }

    fn gates(&self) -> u8 {
        if self.override_active() {
            15
        } else {
            (self.st.signs & 0xE) | u8::from(self.noise_output())
        }
    }

    /// Attenuation and gate for tone 0, tone 1, tone 2 and noise.
    #[must_use]
    pub fn channels(&self) -> [ChannelOut; 4] {
        let gate = self.gates();
        core::array::from_fn(|ch| ChannelOut {
            attenuation: self.st.regs.atten[ch],
            gated: gate & (8 >> ch) != 0,
        })
    }

    /// Noise output. The TI profile exposes bit 0. The Sega profile presents
    /// bit 14 in the left-shift convention through a separate delayed latch
    /// (single-source \[4] `ympsg.c:122–135,201–213`). The output around a
    /// noise-control reset differs across models: GPGX reseeds and schedules
    /// low, ares reseeds and holds its old output until the next shift, and
    /// Nuked-PSG clears to zero before reseeding on the next rising edge
    /// \[4]\[6]\[7] (`sound/psg.c:289–315`, `sn76489.cpp:55–69`).
    /// Pin traces aligned to a reset that starts high expose a one-shift
    /// phase error missed by seed-only comparisons (\[4]\[16]).
    #[must_use]
    pub const fn noise_output(&self) -> bool {
        if self.cfg.variant.is_discrete() {
            self.st.lfsr & 1 != 0
        } else {
            self.st.noise_delay[2]
        }
    }

    /// Mono stem in thousandths of one channel's full-scale level.
    /// The four DAC sections share a SOUND terminal (hw-measured die
    /// topology \[10] `VDP/PSG/PSG_WikiEng/dac.md`). A single mono mix
    /// with attenuation 15 silent is consensus \[4]\[6]\[7]
    /// (`ympsg.c:216–235,308–334`, `sound/sound.c:356–365`,
    /// `vdp/psg.cpp:4–8,17–32,46–49`).
    /// The normal model sums nonnegative Sega DAC levels linearly.
    /// The volume override includes the disabled sections' baseline.
    /// The board audio path supplies gain and accounts for DC coupling.
    #[must_use]
    pub fn output_milli(&self) -> i32 {
        self.channel_levels_milli().into_iter().map(i32::from).sum()
    }

    /// Native DAC contributions. In override mode the selected section
    /// owns the test signal, including its disabled-section baseline.
    ///
    /// VDP test index 0 bit 9 enables the override, and bits 11–10 select
    /// Tone 0, Tone 1, Tone 2 or noise, in that order. Kabuto credits
    /// other hardware investigators \[9]\[17] (VDP §Debug register).
    /// Nuked-MD and Nuked-PSG model a single section contribution with a
    /// different baseline for disabled sections (single-source, shared
    /// die-derived lineage \[4]\[5], `vdp.c:6001–6004,6210–6243`,
    /// `ympsg.c:216–235,308–338`). ares replicates the selected index
    /// across all four mixer inputs \[7] (`vdp/io.cpp:88–96`,
    /// `vdp/psg.cpp:17–32`). Absolute gain and ASIC coverage are U-0133.
    ///
    /// Measure per-step transfer by holding one tone high and sweeping
    /// attenuation at the chip and at loaded board outputs (U-0136).
    /// A ROM can emit timed stimuli and completion markers. A real CPU
    /// needs external observation, for example an analog capture or an
    /// internal probe. Emulator tests can compare internal state. The
    /// test-ROM census found no dedicated register-level PSG hardware
    /// golden \[16]. The 240p Test Suite sweeps tone attenuation at maximum
    /// envelope level and also exercises a noise envelope \[15]. Isolating
    /// individual DAC voltage steps requires dedicated stimuli.
    ///
    /// # Panics
    ///
    /// If an internal attenuation table exceeds the native milli-level range.
    #[must_use]
    pub fn channel_levels_milli(&self) -> [i16; 4] {
        let levels = self.cfg.variant.level_table();
        if self.override_active() {
            let selected = usize::from((self.st.test_word >> 10) & 3);
            let mut out = [0; 4];
            out[selected] = i16::try_from(
                levels[usize::from(self.st.regs.atten[selected])] - TEST_BASELINE_MILLI,
            )
            .expect("test DAC level fits i16");
            return out;
        }
        let polarity = if self.cfg.variant == Variant::Sn76489 {
            -1
        } else {
            1
        };
        self.channels().map(|ch| {
            if ch.gated {
                i16::try_from(polarity * levels[usize::from(ch.attenuation)])
                    .expect("DAC level fits i16")
            } else {
                0
            }
        })
    }

    /// Signed 16-bit projection of the mono stem. The board mixer takes
    /// the unscaled stem and owns the canonical 48 kHz stereo stream.
    #[must_use]
    pub fn output_sample(&self) -> i16 {
        i16::try_from(self.output_milli() * 32_767 / 4000).unwrap_or(0)
    }

    /// Drives a byte at the bus effect edge. The next input clock accepts
    /// latch selection. Data applies on that clock if it is a register step
    /// and on clock 2 otherwise (single-source \[4] `ympsg.c:201–209,273–305`).
    /// The byte independently changes its half of a tone period. Live
    /// period changes and wave edges are distinct events.
    ///
    /// Both latch and data writes use the selected register's field width
    /// (\[2] Latch/Data Bytes, \[4] `ympsg.c:11–107`, \[6] `sound/psg.c:240–315`).
    /// ares agrees on the six high period bits (\[7] `sn76489.cpp:61–65`),
    /// handles noise and drops attenuation data bytes (`sn76489.cpp:61–71`). The Maxim data
    /// examples are from SMS \[2]. The MD edge case uses Nuked-PSG's rule
    /// (single-source reference, also modeled by GPGX \[6]).
    ///
    /// Writes presented between input clocks compose in bus order. The
    /// optional Nuked-PSG host queue instead spaces buffered writes by at
    /// least eight input clocks (single-source \[4], `ympsg.c:342–397`,
    /// `ympsg.h:9`). Actual bus-to-chip latency and the bus effect edge
    /// remain U-0135 and U-0120.
    pub fn write(&mut self, byte: u8) {
        self.st.retained_data = byte;
        let previous = if self.st.staged_write {
            self.st.staged_writes.selected
        } else {
            self.st.regs.latched
        };
        let selection = if byte & 0x80 != 0 && !self.st.data_mask {
            (byte >> 4) & 7
        } else {
            previous
        };
        self.st.staged_writes.stage(byte, selection);
        self.st.staged_write = true;
    }

    /// Drives the PSG IC pin sampled by the reset pipeline. These phase rules
    /// describe the die-derived YM7101 model (single-source \[4],
    /// `ympsg.c:11–135,180–214,238–242,273–305`). The `t5-ic-writes`
    /// trace and a 0–12 clock sweep at all four phases corroborate the
    /// model rules \[16]. Hardware validation is U-0130.
    ///
    /// Clock 1 is the first input clock after an IC edge or a write at
    /// trace time T, producing row T+1. A pin synchroniser samples IC every
    /// input clock (trace flags bit 0) and controls release realignment.
    /// Visit steps independently sample IC for register reset and the data
    /// mask. The register step uses the most recent visit sample for reset
    /// and the preceding one for the mask.
    ///
    /// On assertion the phase is preserved. If the first visit is on
    /// clock 1, 2, 3 or 4, reset starts at clock 3, 4, 5 or 6 and the mask
    /// starts at 7, 8, 9 or 10 respectively. For example, an assertion
    /// on visit row 1330 (clock 0) is sampled at 1334. Row 1332 still has
    /// the old IC state. Reset starts at 1336 and the mask at 1340.
    ///
    /// Before the mask, reset broadcasts the current bus byte every
    /// input clock for four clocks and repeatedly arms the LFSR clear.
    /// The bus byte is the most recently presented byte, including one
    /// whose data or selection was masked. A write whose data clock
    /// precedes reset start is applied normally first, including a write
    /// on the assertion clock. A write seen during broadcast supplies
    /// all registers and can update the selection. In the trace, a write
    /// of `$A5` at 1338 broadcasts 5 to all attenuation, tone low bits
    /// and noise control on row 1339, and selects register 2. At 1340
    /// the mask forces periods and noise control to 0 and attenuations
    /// to 15. The selection stays 2. A latch byte seen on the mask-start
    /// clock can still change selection because that happens before the
    /// step sets the mask. Only cleared register values appear on that row.
    /// While reset and mask are active, the registers and LFSR stay clear.
    ///
    /// On release, clock 2 skips its old step. Visits resume on clocks
    /// 3, 7, 11, … and register steps on 5, 9, 13, …. Reset ends on
    /// clock 5 at every phase. The mask ends on clock 5 if clock 1 was
    /// a visit, otherwise on clock 9. In the latter case the reset stops
    /// forcing the registers on clock 5, with incoming writes still masked
    /// through clock 8.
    ///
    /// If M is the clock that ends the mask, latch selection at the start
    /// of a clock needs clock 1 > M. Data processed in a register step
    /// lands at clock 1 ≥ M. Data delayed until the start of clock 2 needs
    /// clock 2 > M. With w the clocks after release when a write is presented:
    ///
    /// ```text
    /// Outcome                      M = 5      M = 9
    /// Data forced to clear values   w <= 3     w <= 7
    /// Data uses previous selection w  = 4     w  = 8
    /// Normal write                 w >= 5     w >= 9
    /// ```
    ///
    /// A masked write stores 0 (15 for attenuation) to the old selection
    /// and re-arms LFSR clear for register 6. This also applies under
    /// the held mask. Its byte remains for the next IC broadcast.
    /// In `t5-ic-writes`, release at 643 has a visit at 644, so M = 5
    /// (row 648). A write at 646 has clock 2 on 648 and sees the old mask.
    /// Release at 1028 has M = 9 (row 1037). A write at 1036 applies in
    /// that register step and changes Tone 0 attenuation from 15 to 12.
    /// Its dropped selection is invisible in that trace because `$9C`
    /// selects register 1, the existing target. Other trace writes at
    /// w = 0–2 and 4–6 have M = 9 and are masked. Those at w = 7 and 11
    /// with M = 5 and w = 9 and 10 with M = 9 land. The apparent threshold
    /// between 6 and 7 clocks comes from mixed phases. A write at w = 7
    /// with M = 9 still sees the mask.
    pub fn set_ic(&mut self, asserted: bool) {
        self.st.ic_pin = asserted;
    }

    #[must_use]
    pub const fn staged_test_word(&self) -> u16 {
        self.st.staged_test_word
    }

    /// Drives a VDP test word for the next PSG input clock.
    pub fn set_test_word(&mut self, word: u16) {
        self.st.staged_test_word = word;
    }

    /// Latched tone periods and DAC attenuations, before oscillator gating.
    #[must_use]
    pub const fn tone_registers(&self) -> ([u16; 3], [u8; 4]) {
        (self.st.regs.periods, self.st.regs.atten)
    }

    /// Advances one PSG input clock without changing the MD time coordinate.
    pub fn clock_input(&mut self) {
        self.clock_input_observing(&mut |_, _| {});
    }

    /// The YM7101 model divides input clocks into groups of four. The
    /// register step applies data due on that clock and advances the visit
    /// index in the pin row. The visit step, two clocks later, compares
    /// counters, updates signs and samples the noise source. The other
    /// clocks accept host bytes, including processing data due from the
    /// preceding clock. All four alignments are covered by `t2-period-zero`
    /// (single-source \[4] `ympsg.c:198–214,273–305`, \[16]).
    fn clock_input_observing(&mut self, observe: &mut impl FnMut([u8; 4], [u8; 4])) {
        let realign = self.st.realign_after_release;
        self.st.realign_after_release = self.st.ic_sampled && !self.st.ic_pin;
        self.st.ic_sampled = self.st.ic_pin;
        self.st.phase = if realign {
            // Release clock 2 has no step. Keep the current visit index
            // and schedule the visit for clock 3.
            self.st.restart_visits = true;
            (self.st.phase.wrapping_sub(1) & 0xC) | 2
        } else {
            (self.st.phase + 1) & (INPUTS_PER_VISIT - 1)
        };

        self.st.startup_clocks = self.st.startup_clocks.saturating_sub(1);
        self.st.test_word = self.st.staged_test_word;

        // Delayed data sees the old mask. Register-step data sees the
        // new mask, but both write paths keep the selection from clock 1.
        if core::mem::take(&mut self.st.delayed_write) {
            let writes = core::mem::replace(&mut self.st.delayed_writes, RegisterWrites::EMPTY);
            let old = self.st.regs.atten;
            self.st.noise_write_pending |= writes.apply(&mut self.st.regs, self.st.data_mask);
            observe(old, self.st.regs.atten);
        }
        let have_write = core::mem::take(&mut self.st.staged_write);
        if have_write {
            self.st.regs.latched = self.st.staged_writes.selected;
        }
        let register_step = self.st.phase & 3 == 1;
        if register_step {
            self.step_reset();
        }
        if have_write {
            let writes = core::mem::replace(&mut self.st.staged_writes, RegisterWrites::EMPTY);
            if register_step {
                let old = self.st.regs.atten;
                self.st.noise_write_pending |= writes.apply(&mut self.st.regs, self.st.data_mask);
                observe(old, self.st.regs.atten);
            } else {
                self.st.delayed_write = true;
                self.st.delayed_writes = writes;
            }
        }

        if self.st.register_reset {
            let old = self.st.regs.atten;
            if self.st.data_mask {
                self.st.regs.periods = [0; 3];
                self.st.regs.atten = [15; 4];
                self.st.regs.noise_ctrl = 0;
                self.st.lfsr = 0;
            } else {
                self.st.regs.broadcast(self.st.retained_data);
            }
            observe(old, self.st.regs.atten);
        }
        if self.st.phase & 3 == 3 {
            self.visit_counter();
            self.st.ic_previous_visit_sample = self.st.ic_visit_sample;
            self.st.ic_visit_sample = self.st.ic_pin;
        }
        self.st.noise_delay = [
            self.st.lfsr & 0x4000 != 0,
            self.st.noise_delay[0],
            self.st.noise_delay[1],
        ];
    }

    fn step_reset(&mut self) {
        if self.st.startup_clocks == 4 {
            self.st.visit <<= 1;
            self.st.overflow = (self.st.overflow << 1) | 1;
        }
        self.st.data_mask = self.st.ic_previous_visit_sample;
        self.st.register_reset = self.st.ic_visit_sample;
    }

    /// Running counters compare against the live register. A write can
    /// shorten or lengthen the current half-cycle while retaining elapsed
    /// count. The comparison schedules a sign flip and restarts the count
    /// when elapsed count meets or exceeds the period. YM7101 software
    /// vectors 8 → 4 and 8 → 12 demonstrate both cases (single-source \[4]
    /// `ympsg.c:140–186`). ares and GPGX preserve the already scheduled
    /// edge \[6]\[7] (`sound/psg.c:269–284,480–507`, `sn76489.cpp:22–27`).
    /// Test raw edges before filtering, including early and late writes
    /// and source changes at mismatched phases (U-0132).
    ///
    /// Rate 3 samples Tone 2 polarity regardless of its attenuation, for
    /// one shift per full tone period. GPGX copies the period and next
    /// scheduled edge on selection. ares copies the period. The YM7101
    /// reference samples the actual source sign (single-source \[4]
    /// `ympsg.c:113–135`, \[6] `sound/psg.c:289–304`, \[7] `sn76489.cpp:29–35`).
    /// With fixed Tone 2 period, periodic noise repeats at one sixteenth
    /// of that tone's frequency (about 6.83–6,991.30 Hz NTSC).
    ///
    /// Any accepted write to register 6 arms a clear (consensus for
    /// restarting the generator \[4]\[6]\[7], `ympsg.c:102–105,122–135,201–213`,
    /// `sound/psg.c:289–315`, `sn76489.cpp:55–69`). The first visit on or after
    /// the data clock samples the new source. If it is high following a
    /// low sample from the old source, the LFSR steps once. The next visit
    /// clears to zero, then the next sampled rising edge injects the seed
    /// (single-source \[4] `ympsg.c:109–135,198–214,273–305`).
    ///
    /// ```text
    /// Register step  Data clock  Pre-clear sample  LFSR clear
    /// 1              1           3                 7
    /// 2              2           4                 8
    /// 3              2           5                 9
    /// 4              2           2                 6
    /// ```
    ///
    /// Clear timing repeats every four clocks. Source phase also affects
    /// the pre-clear shift, so the complete LFSR sequence in the sweep
    /// repeats for writes eight clocks apart. In `t3-noise-write-phase`,
    /// the rate-3 → rate-0 write from `t3-noise-rate3-phase`, with three
    /// added clocks, shifts `$0002` to `$0004` on clock 4 and clears on
    /// clock 8. Slips 0, 1 and 2 clear on clocks 7, 6 and 9. Slips 14 and
    /// 15 show no pre-clear shift because the new source was not rising.
    /// Rewriting the same setting clears on the same schedule (\[4]\[16]).
    /// A fixed write-to-clear delay matches one of four phases (U-0132,
    /// U-0135).
    fn visit_counter(&mut self) {
        let previous = self.st.visit & 0xF;
        let previous_signs = self.st.signs;
        // Each comparison changes the counter immediately and reaches the
        // sign latches as part of the next group of four compare results.
        if self.st.data_mask {
            self.st.signs = 0;
        } else if previous == 1 {
            self.st.signs ^= self.st.overflow & 0xF;
        }
        let start = (self.st.restart_visits || previous == 8) && !self.st.ic_visit_sample;
        if start {
            self.st.restart_visits = false;
        }
        self.st.visit = (self.st.visit << 1) | u8::from(start);

        let selected = self.st.visit & 0xF;
        // The last tone still hands the compare to noise even when IC
        // prevents the next one-hot visit from entering the shifter.
        let compare = if previous == 8 { 1 } else { selected };
        let period = match compare {
            1 => NOISE_FLIP_VISITS[usize::from(self.st.regs.noise_ctrl & 3)],
            2 => self.cfg.variant.effective_period(self.st.regs.periods[0]),
            4 => self.cfg.variant.effective_period(self.st.regs.periods[1]),
            8 => self.cfg.variant.effective_period(self.st.regs.periods[2]),
            _ => 1,
        };
        let counter = &mut self.st.counters[usize::from(self.st.phase >> 2)];
        let overflow = self.st.data_mask || self.st.startup_clocks != 0 || *counter >= period;
        *counter = if overflow { 1 } else { *counter + 1 };
        self.st.overflow = (self.st.overflow << 1) | u8::from(overflow);

        let clear_write = self.st.noise_clear_next_visit;
        let clear_noise = clear_write || self.st.register_reset;
        self.st.noise_clear_next_visit = core::mem::take(&mut self.st.noise_write_pending);
        if self.st.noise_clear_next_visit
            || clear_write
            || matches!(selected, 1 | 4)
            || self.st.data_mask
        {
            let source = if self.st.regs.noise_ctrl & 3 == 3 {
                2
            } else {
                1
            };
            // The noise source samples the sign latch entering the visit.
            // A tone sign updated on this visit is visible to later samples.
            let high = previous_signs & source != 0;
            if high && !self.st.noise_clock {
                self.shift_noise();
            }
            self.st.noise_clock = high;
        }
        if clear_noise {
            self.st.lfsr = 0;
        }
    }

    /// Advances by MD ticks through the normal ÷15 divider.
    /// Splitting a span at any tick gives the same state.
    pub fn advance_master_ticks(&mut self, ticks: u64) {
        self.advance_master_ticks_observing_attenuation(ticks, |_, _| {});
    }

    /// Like `advance_master_ticks`, with the attenuation before and after each
    /// register update, including separate updates on the same input edge.
    pub fn advance_master_ticks_observing_attenuation(
        &mut self,
        ticks: u64,
        mut observe: impl FnMut([u8; 4], [u8; 4]),
    ) {
        let ticks = ticks.min(u64::MAX - self.st.reached);
        self.st.reached += ticks;
        let until_input = self.ticks_until_input();
        if ticks < until_input {
            self.st.master_phase += ticks.to_le_bytes()[0];
            return;
        }
        let rest = ticks - until_input;
        self.st.master_phase = u8::try_from(rest % MASTER_TICKS_PER_INPUT).unwrap_or(0);
        self.advance_inputs(1 + rest / MASTER_TICKS_PER_INPUT, &mut observe);
    }

    /// Elapsed MD ticks until the next input clock, including partial clocks
    /// retained by `advance_master_ticks`.
    #[must_use]
    pub fn ticks_until_input(&self) -> u64 {
        MASTER_TICKS_PER_INPUT - u64::from(self.st.master_phase)
    }

    /// One LFSR step per sampled rising edge. `MacDonald`'s Genesis capture
    /// shows a 16-stage sequence, right-shift white feedback bits 0 XOR 3,
    /// and periodic feedback from bit 0 (one high per 16 shifts,
    /// hw-measured \[2], Noise Channels and LFSR). The equivalent left-shift
    /// taps here are bits 15 and 12. The all-zero Sega state injects bit 0
    /// on the first rising edge after clear (single-source phase \[4]),
    /// equivalent to seed `$8000` in right-shift order. The discrete
    /// profile uses 15 stages with right-shift white taps 0 and 1, periodic
    /// tap 0 and seed `$4000` (consensus profile \[2]\[3]\[13], U-0290).
    fn shift_noise(&mut self) {
        let white = self.st.regs.noise_ctrl & 4 != 0;
        if self.cfg.variant.is_discrete() {
            if self.st.lfsr == 0 {
                self.st.lfsr = 0x4000;
                return;
            }
            let feedback = if white {
                (self.st.lfsr & 1) ^ ((self.st.lfsr >> 1) & 1)
            } else {
                self.st.lfsr & 1
            };
            self.st.lfsr = (self.st.lfsr >> 1) | (feedback << 14);
        } else {
            if self.st.lfsr == 0 {
                self.st.lfsr = 1;
                return;
            }
            let feedback = if white {
                ((self.st.lfsr >> 15) ^ (self.st.lfsr >> 12)) & 1
            } else {
                (self.st.lfsr >> 15) & 1
            };
            self.st.lfsr = (self.st.lfsr << 1) | feedback;
        }
    }
}

impl Stateful for Psg {
    type Scalars = PsgState;
    type Config = PsgConfig;
    const CHUNK: [u8; 4] = *b"PSG ";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &self.cfg
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.st;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.st = *src;
    }

    fn validate(scalars: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError> {
        if !scalars.regs.valid()
            || !scalars.staged_writes.valid()
            || !scalars.delayed_writes.valid()
            || scalars
                .counters
                .iter()
                .any(|&counter| !(1..=1024).contains(&counter))
            || scalars.phase >= INPUTS_PER_VISIT
            || scalars.master_phase >= 45
            || scalars.signs >= 16
            || scalars.startup_clocks > 5
            || (cfg.variant.is_discrete() && scalars.lfsr > 0x7FFF)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&top_state::MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut top_state::MemBlock)>(&mut self, _f: F) {}
}

impl Target for Psg {
    /// The composition handles shared-bus timing around writes. The
    /// primary ports are official \[1] p. 92. For 68000 byte/word writes
    /// and Z80 lane selection see \[5] `vdp.c:550–560,626–627`,
    /// \[6] `mem68k.c:1474–1484` (byte), `mem68k.c:1522–1526` (word), `membnk.c:279–305`,
    /// and \[7] `vdp/io.cpp:72–76`, `apu/bus.cpp:17–30,58–77`
    /// (consensus, \[17] VDP address map and Z80 §11).
    /// The even-byte divergences are \[8] `genesis.c:1119–1122,1147–1149`
    /// (68000) and `genesis.c:1152–1174` (Z80).
    /// MD Z80 I/O has no PSG programming path at `$40/$41`, as shown by
    /// \[7] `apu/bus.cpp:80–87` and the separate MD and SG/SMS paths in
    /// \[6] `memz80.c` and `system.c` (consensus).
    ///
    /// Hardware timing checks need distinct writes to each lane and
    /// mirror and independent observation of DTACK and Z80 wait/arbitration.
    /// Use separate reset-recoverable probes for reads (U-0131, U-0135).
    fn respond(&self, _req: &CycleReq, grant: Time) -> Response {
        Response::Timed {
            effect: grant,
            ready: grant,
        }
    }

    /// GPGX locks both CPUs unless force-DTACK is enabled. `BlastEm` freezes
    /// its 68000 path and returns `$FF` for direct Z80 VDP reads above the
    /// HV port. ares returns the input bus value even where its comment
    /// calls the access a deadlock (conflicting model evidence \[6]\[7]\[8]).
    /// See U-0131 for source ranges. VDP residue measurements in \[17]
    /// cover other addresses. The composition supplies the bus consequence.
    fn sample(&self, req: &CycleReq, _effect: Time) -> (u32, CycleStatus) {
        (
            0,
            if req.kind.is_write() {
                CycleStatus::Ok
            } else {
                CycleStatus::OpenBus
            },
        )
    }

    fn change(&mut self, req: &CycleReq, effect: Time, _out: &mut dyn LineSink) {
        if effect.domain != DomainId::Md {
            return;
        }
        if effect.edge > self.st.reached {
            let span = effect.edge - self.st.reached;
            self.advance_master_ticks(span);
        }
        if req.kind.is_write() {
            self.write(u8::try_from(req.data & 0xFF).unwrap_or(0));
        }
    }
}

impl Device for Psg {
    fn advance(&mut self, to: Time, _out: &mut dyn LineSink) {
        if to.domain == DomainId::Md && to.edge > self.st.reached {
            let span = to.edge - self.st.reached;
            self.advance_master_ticks(span);
        }
    }

    fn next_output_change(&self) -> Time {
        // The PSG drives no bus lines; its audio stem is sampled by
        // the composition, so it never bounds another master.
        Time::md(u64::MAX)
    }
}
