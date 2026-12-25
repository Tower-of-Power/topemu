// SPDX-License-Identifier: MPL-2.0
//! SNK Neo Geo Pocket and Pocket Color board audio.
//!
//! # Used in
//!
//! Monochrome Neo Geo Pocket and Neo Geo Pocket Color. The cited emulator
//! models use shared audio hardware across the two systems (consensus
//! \[1]\[2]\[3]). Gain calibration by board revision remains U-1351.
//!
//! # Overview
//!
//! The [Toshiba T6W28][psg] supplies left and right PSG signals. Two direct
//! DAC paths take TLCS-900/H writes (consensus for the two byte addresses
//! \[1]\[2]\[3]). The Color has a single internal speaker and stereo
//! headphones (single-source contemporary specification \[5], corroborated
//! by the stock speaker photograph and a published stereo headphone capture
//! \[6]). The monochrome model also has one speaker and a stereo headphone
//! jack (single-source hardware descriptions \[7]). The analog summing
//! network is U-1351.
//!
//! # Register / port map
//!
//! ```text
//! TLCS address  Write width  Destination in the ares baseline
//! $0000A2       8 bits       Right DAC hold
//! $0000A3       8 bits       Left DAC hold
//! $0000B8       8 bits       $55 selects PSG, $AA selects DAC
//! ```
//!
//! Readback of the direct DACs is unqualified. ares provides no DAC latch
//! readback, whereas MAME's I/O shadow returns the byte last stored there
//! (\[1]\[3], U-1350). The Z80 PSG map has no direct DAC entry (consensus
//! \[1]\[2]\[3]\[4]).
//!
//! # Behaviour and quirks
//!
//! 1. **DAC side and width.** The baseline follows ares and MAME for
//!    `$A2=right` and `$A3=left`. Mednafen reverses the side labels and
//!    RACE handles only `$A2` in its mono output path (single-source ares
//!    baseline \[1]\[2]\[3]\[4], U-1350). Each write conveys one complete
//!    byte (consensus \[1]\[2]\[3]). In ares a TLCS word store at `$A2`
//!    dispatches the low byte to right, then the high byte to left on the
//!    next byte beat. Mednafen also splits the access in ascending address
//!    order (\[1]\[2]). Treat it as two ordered latch changes. The physical
//!    visibility and spacing of those edges remain U-1350.
//! 2. **Effective DAC resolution.** ares retains all eight unsigned bits
//!    and maps 0–255 linearly to 0–1 per side. Mednafen also uses the full
//!    byte in its DAC deltas. MAME uses a generic 8-bit R-2R DAC and marks
//!    the actual part unknown. Some hardware summaries claim 6-bit DACs
//!    without establishing which bits matter (\[8]). Adopt the full-byte
//!    ares transfer for the emulator baseline. Converter topology, polarity
//!    and effective analog resolution on hardware remain U-1350
//!    (\[1]\[2]\[3]\[8]).
//! 3. **Hold.** Each byte replaces the addressed side's held code until the
//!    next write to that side. The two sides update independently. ares
//!    starts the holds at zero, accepts writes under either source selection
//!    and observes the latest held codes at its 192 kHz stream visit when DAC
//!    mode is selected. Mednafen applies a timestamped delta to that side's
//!    held voltage and MAME's generic DAC likewise holds its level. RACE's
//!    band-limited path applies a timestamped mono delta, while its fast
//!    path pushes a finite run of samples into a buffer. These models
//!    support a held-value baseline. The physical latch-to-output delay and
//!    analog decay through the output stage remain U-1350
//!    (\[1]\[2]\[3]\[4]).
//! 4. **Source selection and relative gain.** Use ares's exclusive PSG/DAC
//!    selection at `$B8` (single-source ares \[1]). Per side, ares takes
//!    one quarter of the sum of the four normalized PSG voices or the
//!    normalized DAC hold. This gives both modes unit nominal full-scale
//!    before its 20 Hz high-pass. A single fully open PSG voice at its high
//!    gate contributes a quarter of full DAC scale. MAME adds PSG and DAC
//!    per side with route coefficients 0.50 and 0.25, respectively, in
//!    its device units. Mednafen adds both paths and sets PSG to 0.30 and
//!    DAC to 0.40 in different synthesis units. RACE uses a mono additive
//!    output path. Those coefficients describe the emulators' gain
//!    conventions. The physical relative source gains and whether the
//!    sources can overlap remain U-1351 (\[1]\[2]\[3]\[4]).
//! 5. **Headphone and speaker routing.** Use independent L/R for the
//!    headphone baseline. The physical speaker is mono. The left/right
//!    fold weights, speaker versus headphone gain, jack switching,
//!    filters and clipping under load remain U-1351 (\[5]\[6]\[7]).
//!    For a provisional digital speaker projection, use an equal-weight
//!    average after source selection and deliver that value on both PCM
//!    channels. The average is a project model choice with unity gain for
//!    identical sides. It does not specify the hardware circuit. Keep the
//!    canonical stereo baseline independent of host headphone detection.
//!    The canonical `PcmBatch` is the headphone stereo. The speaker average
//!    is an optional presentation and stays out of the canonical digest.
//!
//! # Canonical 48 kHz projection
//!
//! Follow [ADR-0005 §4][canonical]. Run the source devices and mixer in
//! emulated time. At each native sound visit, use the PSG gates and
//! attenuation or the current DAC holds under the ares source selector.
//! Timestamp the bus writes and source changes so ordering across emulator
//! cuts is preserved. Use fixed-point gain and deterministic integer
//! filtering/rate conversion, then saturate once to signed 16-bit. Emit
//! indexed left/right pairs in `PcmBatch` with `rate=48_000` and `first`
//! identifying the first pair on the power-on grid.
//!
//! At 6.144 MHz the output period is exactly 128 master clocks. The PSG
//! visits every 32 master clocks, giving four visits per output period.
//! On the proposed 12.288 MHz scheduler grid, those periods are 256 and 64
//! ticks respectively. Use the same power-on phase across run cuts and
//! restore. Preserve the source/clock phase, holds, projection history and
//! pending interval state through save/load. The later sound implementation
//! must pin its output tie order, integer coefficients, rounding and sample
//! projection revision before freezing an exact PCM fixture. ares's 20 Hz
//! filter is model evidence for DC removal. The physical network has yet
//! to be measured (U-1351). DC removal is left to the host; it is not part
//! of the canonical projection.
//!
//! # Known unknowns
//!
//! - [U-1348] — CPU access gates and which state they reset or freeze.
//! - [U-1349] — PSG attenuation transfer and its dependence on load.
//! - [U-1350] — DAC side, effective bits, strobe timing and held transfer.
//! - [U-1351] — Mono fold, relative gains, source selection and analog response.
//!
//! # Indexed PCM fixture proposal
//!
//! Use a synthetic power-on trace on the 6.144 MHz master grid. First
//! verify silent startup. Then send a right-only DAC step through `$A2`
//! and a later left-only step through `$A3` while the source is DAC.
//! Use different magnitudes, include consecutive codes differing by one,
//! and leave gaps so the expected source hold can be checked on each side.
//! Test a word write with distinct bytes as well. For PSG mode, program
//! a stable Tone 0 period (for example 63 gives 1.5 kHz in ares), initially
//! unmute only its left attenuation, then swap sides. Switch back to DAC
//! without rewriting its prior values. Compare native source observations
//! and the indexed left/right PCM, including filter tails and symmetric
//! speaker output under the provisional speaker projection.
//!
//! Place repeated write and source-select cases at `t−1`, `t` and `t+1`
//! around a shared native/output deadline (for example master clock 512,
//! PCM index 4). Include two DAC writes inside one native period so the
//! ares visit samples only the last held value. Use the adopted NGP
//! scheduler tie order for the case at `t`. Assert contiguous indices at
//! the exact rate, and compare the same indexed pairs and digest across
//! uninterrupted, split and save/restore runs with a cut inside a partial
//! output interval. Generate expected PCM from the chosen integer
//! projection independently of the mixer under test. Mark the source
//! selection, DAC side and visit timing as `single-source (ares)`.
//!
//! # References
//!
//! 1. ares team, [ares at 99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ngp).
//!    `ares/ngp/psg/psg.cpp:13–19,28–83`, `psg.hpp:22–32`,
//!    `serialization.cpp:1–7`, `ares/ngp/cpu/io.cpp:1–4,634–685,1470–1518`,
//!    `cpu.cpp:253–257`, `memory.cpp:141–164,326–330`,
//!    `ares/ngp/apu/memory.cpp:14–43` and `ares/ngp/system/system.hpp:43–47`.
//! 2. Mednafen team and Shay Green, [Mednafen at f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ngp).
//!    `src/ngp/mem.cpp:367–414,506–510`, `sound.cpp:30–107`,
//!    `T6W28_Apu.cpp:232–258` and `Z80_interface.cpp:55–71`.
//! 3. MAME team, [MAME at c94e98df8fa5e863db1cd7eca379200a96936d6a](https://github.com/mamedev/mame/blob/c94e98df8fa5e863db1cd7eca379200a96936d6a/src/mame/snk/ngp.cpp).
//!    `src/mame/snk/ngp.cpp:233–258,285–331,558–562,588–609,852–902`.
//!    `src/devices/sound/dac.h:93–98,144–155,233–239` and
//!    `dac.cpp:68–77,87–114` describe the generic conversion device.
//! 4. RACE contributors, [libretro RACE at c660d9ab5aafb47aefff90182ca90d319ad9b077](https://github.com/libretro/RACE/tree/c660d9ab5aafb47aefff90182ca90d319ad9b077).
//!    `tlcs900h.c:227–279`, `race-memory.c:105–125`,
//!    `neopopsound.c:182–199,282–352` and `neopop_blip.c:75–89,190–225`.
//! 5. IGN, [Practical: NeoGeo Pocket Color, technical specifications](https://www.ign.com/articles/2000/09/16/neogeo-pocket-color).
//! 6. JAMMA Nation X, [Front Light DIY for NGPC, pp. 7 and 11](https://www.jamma-nation-x.com/jammax/files/light_ngpc.pdf).
//!    `RazorBeamz`, [Neo Geo Pocket Color Boot and BIOS Music,
//!    headphone-jack capture](https://www.youtube.com/watch?v=uZLQF7u5t9k).
//! 7. `KCUniversal`, [SNK Neo Geo Pocket, Audio Format](https://kcuniversal.net/video-gaming/video-gaming-reviews/snk-neo-geo-pocket).
//!    University of Bayreuth, [Neo Geo Pocket front layout, p. 55](https://medienwissenschaft.uni-bayreuth.de/wp-content/uploads/1994-2000-1.pdf#page=55).
//! 8. Game Tech Wiki, [Neo Geo Pocket Color, Specifications](https://www.gametechwiki.com/w/index.php/Neo_Geo_Pocket_Color).
//!    Neo Geo Pocket España's [SNK system programming archive](https://neogeopocket.es/articles/desarrollo-docs/system-programming/)
//!    identifies the PSG voices and the sound CPU and supplies no direct
//!    DAC transfer or board mixing table.
//!
//! Research provenance for S-NGP-SOUND (#323). The research author read
//! the cited ares, Mednafen, MAME and RACE sound-chip and board-audio source.
//! This audio path is implemented from the specs; no reference code is copied.
//!
//! [psg]: ../../top-psg/src/t6w28.rs
//! [canonical]: ../../../docs/adr/0005-presentation-enhancement-integrity.md#4-canonical-audio
//! [U-1348]: ../../../docs/unknowns/U-1348-ngp-sound-bus-gates.md
//! [U-1349]: ../../../docs/unknowns/U-1349-t6w28-attenuation-transfer.md
//! [U-1350]: ../../../docs/unknowns/U-1350-ngp-direct-dacs.md
//! [U-1351]: ../../../docs/unknowns/U-1351-ngp-analog-mix.md

use top_psg::t6w28::{Port, T6w28};
use top_state::{MemBlock, StateError, Stateful, pod_struct};
use top_time::NgpTimebase;

/// Scheduler ticks between two PSG visits and DAC observations (192 kHz).
pub const VISIT_TICKS: u64 = 64;
/// Scheduler ticks between two canonical stereo pairs (48 kHz).
pub const PAIR_TICKS: u64 = NgpTimebase::OUTPUT_PAIR;
/// Native visits averaged into one stereo pair.
pub const VISITS_PER_PAIR: u8 = 4;
/// Full scale in the Q26 unit: four Q24 voice amplitudes, divided by four.
const FULL_SCALE_Q26: u64 = 1 << 26;
/// The canonical output swing for a full-scale side.
const PCM_FULL_SCALE: u64 = 32_767;

/// A write or source change was stamped before work the mixer already did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Past;

/// Board mixer of the NGP family, revision 1 (ADR-0019, chunk `NPAM`).
///
/// It holds the PSG/DAC source selector, the two DAC holds and the pending
/// 48 kHz interval. The T6W28 stays a separate instance (`NPSG`) and is
/// passed into every call that needs it.
///
/// Time is the NGP scheduler grid: 12.288 MHz. `frontier` is the first tick
/// not yet processed. Every bus write names the tick of its effect. The
/// mixer first completes all work through that tick (the "sample before
/// changes" rule of ADR-0019), then applies the change. A run cut at tick `T`
/// is `advance_to(T)`, which leaves a deadline at `T` pending.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpMixer {
    frontier: u64,
    index: u64,
    psg_selected: bool,
    dac: [u8; 2],
    partial: [u64; 2],
    count: u8,
}

pod_struct!(NgpMixer {
    1 => frontier: u64, 2 => index: u64, 3 => psg_selected: bool, 4 => dac: [u8; 2],
    5 => partial: [u64; 2], 6 => count: u8 => 0..4,
});

const fn round_div_even(n: u64, d: u64) -> u64 {
    let q = n / d;
    let twice = (n % d) * 2;
    if twice > d || (twice == d && q & 1 == 1) {
        q + 1
    } else {
        q
    }
}

/// Q24 amplitude of a DAC code: `code / 255` rounded to nearest.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "the quotient is at most 2^24"
)]
pub const fn dac_q24(code: u8) -> u32 {
    // The denominator is odd, so a tie cannot occur.
    round_div_even((code as u64) << 24, 255) as u32
}

/// Equal-weight speaker fold of a canonical pair (board audio quirk 5).
///
/// Presentation only. The result is the mean of both sides rounded to
/// nearest, ties to even, delivered on both channels.
#[must_use]
pub fn speaker_fold(frame: [i16; 2]) -> [i16; 2] {
    let sum = i32::from(frame[0]) + i32::from(frame[1]);
    let half = sum.div_euclid(2);
    let mean = if sum.rem_euclid(2) == 1 && half & 1 != 0 {
        half + 1
    } else {
        half
    };
    // The mean of two `i16` values always fits; saturate rather than panic.
    let mean = i16::try_from(mean).unwrap_or(if mean < 0 { i16::MIN } else { i16::MAX });
    [mean; 2]
}

/// Host brackets around the two kinds of work an advance performs, for a
/// profiler. [`NgpMixer::advance_to_with`] holds the returned guard across one
/// native visit (the PSG step and the source observation) and across one pair
/// emission. `()` brackets nothing and costs nothing.
pub trait Brackets {
    /// What each bracket keeps alive until the work ends.
    type Guard;
    /// A native visit begins.
    fn visit(&mut self) -> Self::Guard;
    /// A completed pair is emitted.
    fn emit(&mut self) -> Self::Guard;
}

impl Brackets for () {
    type Guard = ();
    fn visit(&mut self) {}
    fn emit(&mut self) {}
}

impl NgpMixer {
    /// Instance path of the mixer inside a composition.
    pub const PATH: [u8; 4] = *b"NPMX";
    /// Savestate chunk tag (ADR-0019).
    pub const CHUNK: [u8; 4] = *b"NPAM";
    /// Savestate chunk version.
    pub const VERSION: u16 = 1;

    /// Power-on image: DAC selected, both holds zero, nothing emitted.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            frontier: 0,
            index: 0,
            psg_selected: false,
            dac: [0; 2],
            partial: [0; 2],
            count: 0,
        }
    }

    /// First tick not yet processed.
    #[must_use]
    pub const fn frontier(&self) -> u64 {
        self.frontier
    }

    /// Index of the next stereo pair to emit.
    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    /// Tick of the next output deadline.
    #[must_use]
    pub const fn next_deadline(&self) -> u64 {
        self.index.saturating_mul(PAIR_TICKS)
    }

    /// Whether the PSG is the selected source.
    #[must_use]
    pub const fn psg_selected(&self) -> bool {
        self.psg_selected
    }

    /// The held DAC code of one side.
    #[must_use]
    pub const fn dac(&self, port: Port) -> u8 {
        match port {
            Port::Right => self.dac[1],
            Port::Left => self.dac[0],
        }
    }

    /// Whether the scalars describe a state the scheduler can reach.
    #[must_use]
    pub fn valid(&self) -> bool {
        if self.index == 0 {
            return self.frontier == 0 && self.count == 0 && self.partial == [0; 2];
        }
        let Some(done) = self
            .index
            .checked_sub(1)
            .and_then(|n| n.checked_mul(PAIR_TICKS))
        else {
            return false;
        };
        if self.frontier <= done || self.frontier > done.saturating_add(PAIR_TICKS) {
            return false;
        }
        let visits = (self.frontier - 1) / VISIT_TICKS - done / VISIT_TICKS;
        visits == u64::from(self.count)
            && self
                .partial
                .iter()
                .all(|&p| p <= u64::from(self.count) * FULL_SCALE_Q26)
    }

    /// Process every tick in `[frontier, until)` in emulated-time order.
    ///
    /// At a tick that is both a visit and a deadline, the visit runs first.
    /// `sink` receives `(index, [left, right])` for each completed pair.
    ///
    /// # Errors
    /// `until` precedes the frontier.
    pub fn advance_to(
        &mut self,
        psg: &mut T6w28,
        until: u64,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.advance_to_with(psg, until, sink, &mut ())
    }

    /// [`Self::advance_to`] with `brackets` held around each visit and each
    /// emission. The brackets never change what the mixer computes.
    ///
    /// # Errors
    /// `until` precedes the frontier.
    pub fn advance_to_with<B: Brackets>(
        &mut self,
        psg: &mut T6w28,
        until: u64,
        mut sink: impl FnMut(u64, [i16; 2]),
        brackets: &mut B,
    ) -> Result<(), Past> {
        if until < self.frontier {
            return Err(Past);
        }
        loop {
            let visit = self.frontier.div_ceil(VISIT_TICKS).max(1) * VISIT_TICKS;
            let deadline = self.next_deadline();
            let tick = visit.min(deadline);
            if tick >= until {
                break;
            }
            if tick == visit {
                let _bracket = brackets.visit();
                self.visit(psg);
            }
            if tick == deadline {
                let _bracket = brackets.emit();
                self.emit(&mut sink);
            }
            self.frontier = tick + 1;
        }
        self.frontier = until;
        Ok(())
    }

    /// One native visit: advance the PSG when selected, then observe a source.
    fn visit(&mut self, psg: &mut T6w28) {
        let sides = [Port::Left, Port::Right];
        if self.psg_selected {
            psg.visit();
        }
        for (side, port) in sides.into_iter().enumerate() {
            // Each visit contributes `sum / 4` in Q24, kept as `sum` in Q26.
            let q26 = if self.psg_selected {
                u64::from(psg.sum_q24(port))
            } else {
                u64::from(dac_q24(self.dac[side])) * 4
            };
            self.partial[side] += q26;
        }
        self.count += 1;
    }

    fn emit(&mut self, sink: &mut impl FnMut(u64, [i16; 2])) {
        let frame = if self.index == 0 {
            [0; 2]
        } else {
            debug_assert_eq!(self.count, VISITS_PER_PAIR);
            // Mean of four visits is `partial / 4` in Q26: scale by 32767 and
            // divide by `2^28`, rounding to nearest with ties to even.
            self.partial.map(|total| {
                let scaled = round_div_even(total * PCM_FULL_SCALE, FULL_SCALE_Q26 * 4);
                i16::try_from(scaled.min(PCM_FULL_SCALE)).expect("bounded by full scale")
            })
        };
        sink(self.index, frame);
        self.index += 1;
        self.count = 0;
        self.partial = [0; 2];
    }

    /// A byte written to one PSG port at tick `at` (`$A0`/`$A1`, Z80 `$4000`/`$4001`).
    ///
    /// # Errors
    /// `at` precedes work already processed.
    pub fn write_psg(
        &mut self,
        psg: &mut T6w28,
        at: u64,
        port: Port,
        byte: u8,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.write_psg_with(psg, at, port, byte, sink, &mut ())
    }

    /// [`Self::write_psg`] with `brackets` around the work it completes first.
    ///
    /// # Errors
    /// `at` precedes work already processed.
    pub fn write_psg_with<B: Brackets>(
        &mut self,
        psg: &mut T6w28,
        at: u64,
        port: Port,
        byte: u8,
        sink: impl FnMut(u64, [i16; 2]),
        brackets: &mut B,
    ) -> Result<(), Past> {
        self.advance_to_with(psg, at.saturating_add(1), sink, brackets)?;
        psg.write(port, byte);
        Ok(())
    }

    /// A byte written to a DAC at tick `at` (`$A2` right, `$A3` left).
    ///
    /// Both sources accept the write. The hold is observed only while the
    /// DAC is the selected source.
    ///
    /// # Errors
    /// `at` precedes work already processed.
    pub fn write_dac(
        &mut self,
        psg: &mut T6w28,
        at: u64,
        port: Port,
        code: u8,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.write_dac_with(psg, at, port, code, sink, &mut ())
    }

    /// [`Self::write_dac`] with `brackets` around the work it completes first.
    ///
    /// # Errors
    /// `at` precedes work already processed.
    pub fn write_dac_with<B: Brackets>(
        &mut self,
        psg: &mut T6w28,
        at: u64,
        port: Port,
        code: u8,
        sink: impl FnMut(u64, [i16; 2]),
        brackets: &mut B,
    ) -> Result<(), Past> {
        self.advance_to_with(psg, at.saturating_add(1), sink, brackets)?;
        match port {
            Port::Right => self.dac[1] = code,
            Port::Left => self.dac[0] = code,
        }
        Ok(())
    }

    /// A byte written to `$B8` at tick `at`. `$55` selects the PSG and `$AA`
    /// the DAC. Other values change nothing (board audio quirk 4).
    ///
    /// # Errors
    /// `at` precedes work already processed.
    pub fn write_source(
        &mut self,
        psg: &mut T6w28,
        at: u64,
        byte: u8,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.write_source_with(psg, at, byte, sink, &mut ())
    }

    /// [`Self::write_source`] with `brackets` around the work it completes first.
    ///
    /// # Errors
    /// `at` precedes work already processed.
    pub fn write_source_with<B: Brackets>(
        &mut self,
        psg: &mut T6w28,
        at: u64,
        byte: u8,
        sink: impl FnMut(u64, [i16; 2]),
        brackets: &mut B,
    ) -> Result<(), Past> {
        self.advance_to_with(psg, at.saturating_add(1), sink, brackets)?;
        match byte {
            0x55 => self.psg_selected = true,
            0xaa => self.psg_selected = false,
            _ => {}
        }
        Ok(())
    }
}

impl Stateful for NgpMixer {
    type Scalars = Self;
    type Config = ();
    const CHUNK: [u8; 4] = Self::CHUNK;
    const VERSION: u16 = Self::VERSION;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn validate(scalars: &Self, (): &()) -> Result<(), StateError> {
        if scalars.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
