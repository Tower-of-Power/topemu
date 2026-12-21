// SPDX-License-Identifier: MPL-2.0
//! `HuC6230` SoundBox, the PC-FX stereo audio chip. It combines a six-voice PSG,
//! two KING-fed ADPCM decoders and the line input from the CD-DA path. Channel
//! numbers below are zero-based, so channel 0 is NEC's channel #1.
//!
//! The compatibility baseline is Mednafen 1.32.1 with both ADPCM options off
//! (M). NEC's device notes (N) describe the chip and its external timing. The
//! distinctions below identify where the baseline simplifies that hardware.
//! All event times use the board's V810 clock unless explicitly converted.
//!
//! ## Register map
//!
//! CPU I/O ports `0x0100..=0x01ff`. Take the low six address bits, giving four
//! copies of the register window. R numbers below are hexadecimal. All are
//! write-only (official, N). The reference returns zero on 8- and 16-bit reads
//! and charges four CPU ticks. Both write widths cost two CPU ticks. Use the
//! timestamp after the I/O cost, and apply the write masks below. For PSG
//! offsets `0x00..=0x1f`, the low address bit is ignored. For SoundBox-specific
//! registers, only the listed even offsets accept writes. Other writes have
//! no effect (single-source, M).
//!
//! | Offset | Register | Meaning of low payload bits |
//! |---|---|---|
//! | 00 | R00 | [2:0] PSG voice select |
//! | 02 | R01 | [7:4] left master level, [3:0] right master level |
//! | 04 | R02 | [7:0] period low byte |
//! | 06 | R03 | [3:0] period high nibble |
//! | 08 | R04 | [7] enable, [6] DDA, [4:0] voice level |
//! | 0A | R05 | [7:4] left voice level, [3:0] right voice level |
//! | 0C | R06 | [4:0] waveform or DDA data |
//! | 0E | R07 | [7] noise enable, [4:0] noise rate, voices 4 and 5 |
//! | 10 | R08 | [7:0] LFO period multiplier |
//! | 12 | R09 | [7] LFO reset/hold, [1:0] LFO depth |
//! | 20 | R10 | [5:4] ADPCM reset 1/0, [3:2] interpolation 1/0, [1:0] rate mode |
//! | 22, 24 | R11, R12 | [5:0] ADPCM 0 left, right |
//! | 26, 28 | R13, R14 | [5:0] ADPCM 1 left, right |
//! | 2A, 2C | R15, R16 | [5:0] CD-DA line left, right |
//!
//! ## Numbered behavior
//!
//! ### 1. Shared PSG profile
//!
//! Use the M-PCE `top-hucpsg` core with its `HuC6280A` profile (single-source,
//! M). Supply a clock of one PSG tick per three CPU ticks. A 12-bit period
//! `F` takes `2*F` PSG ticks per waveform step, hence a complete 32-entry
//! waveform takes `64*F` PSG ticks (official, N). Pass CPU access timestamp
//! `floor(t/3)` to the PSG and keep that phase across scheduler slices
//! (single-source, M). Each waveform word and DDA input has five bits.
//! Use the centered amplitude `2*s - 31` in half-code units, including noise
//! endpoints `s=0,31` and the average waveform output, as in the A profile
//! (single-source, M). The manual describes a five-bit linear DAC per voice
//! and a separate five-bit logarithmic level control (official, N).
//!
//! Use the following noise and LFO behavior for the PC-FX configuration of
//! the shared core, including where the PC Engine configuration differs.
//! The PSG clock conversion applies to both. For noise, the baseline clocks each
//! 18-bit right-shifting LFSR every `128*(31-rate)` PSG ticks, with a special
//! period of 64 at rate 31. Feedback into bit 17 is XOR of old bits 0, 1, 11,
//! 12 and 17. Seed 1, output from bit 0, advance even while noise is inaudible.
//! On an enabled non-DDA voice, noise replaces the audible wave but the
//! waveform counter keeps running.
//! With nonzero LFO depth `d`, use voice 1 as the modulator for voice 0. Its
//! five-bit data `s` adjusts the carrier period by `(s-16)*4^(d-1)`, wrapping
//! in 12 bits. The modulator's wave step interval is twice its period times
//! R08 in PSG ticks. The shared baseline interprets zero tone period as 4096
//! and zero R08 as 256. Trigger bit 7 resets the modulator to entry 0 and
//! holds its waveform progression while set, including when depth is zero.
//! If held or if voice 1 is off,
//! the reference stops tracking modulation dynamically but can still use
//! the latched modulator datum in the period calculation. During active
//! modulation the reference reloads the carrier counter with at least seven
//! PSG ticks, a software shortcut when the calculated period is very short.
//! These are PC-FX profile requirements (single-source, M). N documents both voices enabled for
//! LFO, reserves zero tone and LFO periods, and leaves maximum noise rate's
//! period undefined. See U-1751 for silicon differences.
//!
//! ### 2. ADPCM time and reset
//!
//! The reference schedules the base ADPCM tick every 1365 half-CPU ticks
//! (about 31.47 kHz). After system reset the first due tick is one CPU tick
//! later. Preserve half-tick phase and process all ticks due at or before the
//! access timestamp. For an integer CPU scheduler round the next deadline
//! up, then retain its exact half-tick time. There is one shared nibble
//! countdown, measured in base ticks. The first base tick is a nibble tick.
//! Reload the countdown on each nibble tick with `D = 1 << ((KING_R50 >> 2) & 3)`.
//! Decrement on each subsequent base tick and process a new nibble at zero.
//! The four rates are base, base/2, base/4 and base/8. A rate write affects
//! the next reload without restarting the current countdown (single-source, M).
//! At the reference CPU clock, approximately 21.477273 MHz, the base rate
//! is `2*cpu_hz/1365`. Compute deadlines from the integer half-tick period
//! directly.
//!
//! Advance ADPCM through the write timestamp under the previous state before
//! applying R10 or an ADPCM gain write. R10 [1:0] is the documented local
//! divider and normally matches KING R50 [3:2]. The baseline uses KING's
//! divider for both consumption and interpolation and applies R10 immediately.
//! N instead latches R10 at the next falling HSYNC and requires changing the
//! rate or interpolation under reset (official, N, and single-source, M).
//!
//! On a rising edge of a channel's R10 reset bit, set its predictor and step
//! index to zero. Retain the current word and nibble position. For any new
//! nibble clocked with reset held, consume it normally and schedule a zero
//! increment, leaving the index unchanged. In the baseline an increment
//! already scheduled before the reset write retains its count and can still
//! update the newly reset predictor before the next nibble. Release of reset
//! does not reload stream data. System reset clears R10, gains, gain filter
//! history, word/valid/cursor, predictor and index and powers the shared PSG
//! profile. At cold start there is no pending increment; the reference reset
//! routine leaves the existing increment/count intact on a later system reset
//! (single-source, M). N guarantees silence on reset and identifies analog
//! ground as the initial DAC level. See U-1746 and U-1747.
//!
//! ### 3. KING request and interrupt boundary
//!
//! On a nibble tick service channel 0 before channel 1. A channel at nibble
//! zero requests one 16-bit word from KING only if its enable in R50 is set.
//! The reference acknowledges synchronously with a KRAM word at that same
//! emulated time. A buffered word is consumed even after KING enable clears.
//! After consuming nibble 3, invalidate the word. With no buffered word and
//! enable clear, start no new increment and hold the final decoded level
//! after any remaining interpolation ticks. Mute does not change traffic.
//! Bytes arrive low first and each byte's low nibble precedes its high nibble.
//! Thus a word `0x3210` yields codes 0, 1, 2, 3. Byte/nibble order and level
//! hold are official (N). Request/grant simplification is single-source (M).
//!
//! KING owns the cursor and IRQ. R50 bit 0 enables channel 0 and bit 1 enables
//! channel 1. On each enable rising edge load that channel's cursor with
//! `(start & 0x3ff) << 8`.
//! Start/end/intermediate are R58/R59/R5A for channel 0, R5C/R5D/R5E for
//! channel 1. Use page selected by KING R0F bit 8 and the 18-bit word cursor.
//! Return the current word and then increment cursor bits [16:0] modulo
//! 0x20000, preserving bit 17. Test end first by comparing the incremented
//! cursor with the end register (18 bits) incremented with the same rule.
//! This makes the end word inclusive, including at the bank wrap. On end,
//! latch the end status and either reload start if the channel mode's bit 0
//! is set, or clear that channel's enable. In either case return the word
//! just fetched. The decoder drains it without resetting predictor or index.
//! If end did not match, compare the incremented cursor with
//! `(intermediate & 0xfff) << 6` and latch intermediate status on equality.
//! R51/R52 are the respective channel modes. Bit 1 enables an end IRQ, bit 2
//! an intermediate IRQ. Latch pending when an enabled event occurs. These
//! flags record the fetch, which precedes completion of the word's audible
//! samples. R53 reports end/intermediate in bits 0/1 and 2/3 respectively and
//! clears both channels' flags and the ADPCM pending latch on read. KING base
//! status bit 10 reports the ADPCM pending latch and contributes to the shared
//! KING IRQ. Latching and acknowledgment are single-source (M).
//!
//! For a one-word channel 0 stream with end IRQ enabled and loop disabled,
//! place 0x3210 at word 0x20000, set start to 0x200 and end to 0x20000, then
//! enable channel 0 at divider zero. The first nibble tick clears enable,
//! sets R53 bit 0 and decodes nibble 0. An R53 read returns 1 and clears the
//! pending latch. The next three ticks decode nibbles 1, 2 and 3. From decoder
//! reset, p visits 16, 48, 96 and 160 with index 0 throughout. The fifth tick
//! has no fetch and holds 160. With looping enabled, the fetch reloads
//! 0x20000 and the fifth tick instead raises a new end event and starts the
//! same word, bringing p to 176.
//!
//! N describes two separate byte transfers with channel strobes and a common
//! capture cadence established on HSYNC. A lone byte does not constitute a
//! valid word. Pin timing, overwrite behavior and KRAM arbitration are
//! outside the atomic exchange above. See U-1748.
//!
//! ### 4. ADPCM arithmetic and linear interpolation
//!
//! Each channel has an independent signed predictor `p` in eighths of a
//! 12-bit PCM code (15-bit signed storage), and an integer step index `i`.
//! Initial `p=0, i=0`. The uncentered 12-bit output code is
//! `(p + 16384) >> 3`, naturally bounded to 0..4095. Use full predictor
//! precision in the reference mixer. N's analog-ground register convention
//! also names a 10-bit center code of 0x200. Converter precision is U-1749.
//!
//! Step values by index 0 through 48 (M, N):
//!
//! ```text
//!   16   17   19   21   23   25   28   31   34   37
//!   41   45   50   55   60   66   73   80   88   97
//!  107  118  130  143  157  173  190  209  230  253
//!  279  307  337  371  408  449  494  544  598  658
//!  724  796  876  963 1060 1166 1282 1411 1552
//! ```
//!
//! Let `m = code & 7`. The absolute increment before interpolation is
//! `step[i]*(m+1)` in predictor units. With interpolation enabled, divide
//! that positive magnitude by D and discard the remainder, and schedule D
//! additions. Otherwise schedule one addition of the whole magnitude. Then
//! apply the sign (bit 3 set means negative). Change the step index once per
//! decoded nibble by the magnitude-indexed adjustment
//! `[-1,-1,-1,-1,2,4,6,8]`, clamped to 0..48. On the first base tick of the
//! nibble and each remaining scheduled tick add the signed increment to p
//! and clamp the result to -16384..16383 before output. A newly read nibble
//! replaces any pending increment/count. At D=1 the interpolation flag has
//! no effect. Apply both channels' due arithmetic before emitting output.
//! Interpolation example at D=4 with index 1 and nibble `0x9`: the magnitude
//! 34 gives four additions of -8 and index becomes 0. From p=0 the successive
//! outputs in predictor units are -8, -16, -24 and -32. Saturation example
//! without interpolation: p=16000, index 48, nibble `0x7` gives 16383 and
//! index remains 48. Arithmetic is official (N), with scheduler and
//! rounding order following M (single-source).
//!
//! ### 5. Per-side volume and mix
//!
//! Each ADPCM gain register controls one contribution. The steady gain is
//! zero for 0x00..0x1B. Entries below index 0x1C through 0x3F in ascending
//! order, in unsigned Q16 with 65536 representing unity, are rounded from
//! `2^(-(63-v)/4)` (about 1.5 dB per step, N and M).
//!
//! ```text
//!   152   181   215   256   304   362   431   512   609
//!   724   861  1024  1218  1448  1722  2048  2435  2896
//!  3444  4096  4871  5793  6889  8192  9742 11585 13777
//! 16384 19484 23170 27554 32768 38968 46341 55109 65536
//! ```
//!
//! Integer realization of the reference gain smoothing (single-source, M).
//! Per channel and side keep previous input X and filtered output Y,
//! unsigned Q32 with unity stored as `1 << 32` in a wide integer. At a base
//! tick, first emit the ADPCM contribution `trunc_to_zero(p*Y / 2^32)` in
//! signed PCM units. Then compute `Xnew = (gain_Q16*2142824) >> 16` and
//! `Ynew = X + Xnew + ((Y*4290681647) >> 32)`. Replace X and Y. Both start
//! at zero. Use wide products and retain the recurrence across frames and
//! muting. These are Q32 quantizations of the reference filter, whose
//! coefficients and gain table are evaluated with host floats in M.
//!
//! R15/R16 independently control left/right CD-DA. At nominal CD speed the
//! baseline SoundBox gain is linear, `floor(32768*v/63)` in unsigned Q16,
//! with zero mute and half-scale at 0x3F. Apply it once to the signed CD
//! sample in its corresponding output lane, before the final rate conversion.
//! For signed-16 input and Q8 mix units use
//! `trunc_to_zero(sample*gain_Q16/256)`. This integer boundary describes the
//! nominal level of the reference CD renderer. Its internal oversampling
//! compensation is part of that renderer and does not halve the line gain
//! again. The manual's analog volume slew and end levels differ from this
//! linear approximation. See U-1750.
//!
//! Mix left and right independently in wide signed accumulators. The
//! reference normalizes its six-voice aggregate with PSG config gain
//! 681/1000. In signed-16 amplitude units, a held voice at unity internal
//! attenuation has level `trunc_to_zero((2*s-31)*128*8*681/(6*1000))`.
//! The shared PSG applies its voice/master/pan attenuation inside that
//! product. Sum the PSG and both post-gain ADPCM contributions at their
//! timed levels, retaining eight extra fractional bits for the mix. Bring
//! CD-DA current through the same endpoint, convert it to the common mix
//! timebase and add it before the final output-rate conversion. Clamp only
//! the final PCM output to [-32768,32767], after the mix and final rate
//! conversion, with signed truncation toward zero when converting Q8 to PCM.
//! No inter-source clipping or crossfeed. Mednafen reconstructs PSG and
//! ADPCM together on a CPU/12 intermediate grid, then adds CD-DA before
//! host-rate resampling and debiasing. Its host resampler kernels are output
//! policy. The documented physical input ratio is ADPCM0 : ADPCM1 : line :
//! PSG = 1 : 1 : 1 : 2 (official, N). The absolute normalization, volume
//! smoothing and mixing order above describe the reference model (M).
//!
//! ## Known unknowns
//!
//! - [U-1746] R10/HSYNC activation, mismatched divisors and changes in flight.
//! - [U-1747] Decoder state and queued increments across reset.
//! - [U-1748] KING pin transfer timing, partial words and arbitration.
//! - [U-1749] ADPCM DAC resolution and the predictor-to-analog transfer.
//! - [U-1750] CD-DA line VCA curve, gain slew and real mixer headroom.
//! - [U-1751] PSG revision, noise edge cases and LFO gating on the SoundBox.
//!
//! [U-1746]: ../../../../docs/unknowns/U-1746-soundbox-divider-and-control-timing.md
//! [U-1747]: ../../../../docs/unknowns/U-1747-soundbox-decoder-reset.md
//! [U-1748]: ../../../../docs/unknowns/U-1748-soundbox-king-transfer-timing.md
//! [U-1749]: ../../../../docs/unknowns/U-1749-soundbox-adpcm-dac.md
//! [U-1750]: ../../../../docs/unknowns/U-1750-soundbox-line-volume-and-mix.md
//! [U-1751]: ../../../../docs/unknowns/U-1751-soundbox-psg-profile.md
//!
//! ## References and provenance
//!
//! - M. Mednafen 1.32.1, archive SHA-256
//!   `de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`.
//!   `src/pcfx/io-handler.inc:1–8,67–79,137–150,214–222` (I/O).
//!   `src/pcfx/pcfx.h:36` (clock), `src/pcfx/pcfx.cpp:264–282,358–359`
//!   (mix scheduling and reset order). `src/pcfx/soundbox.cpp:34–46,264–288,322–359,374–455,469–635,638–707`
//!   (codec, gain and event order). `src/pcfx/king.cpp:810–838,1044–1058,1242–1253,1509–1511,1640–1729`
//!   (KING DMA/IRQ boundary). `src/hw_sound/pce_psg/pce_psg.cpp:30–67,105–139,174–207,412–435,539–590,609–676,695–725,781–821`
//!   (shared PSG profile). `src/cdrom/scsicd.cpp:227–246,2470–2504,2608–2614,2647–2749,3149–3181`
//!   (CD-DA scaling), `src/sound/OwlResampler.cpp:124–162,183–202,415–436`
//!   (mix before final resampler and clamp). Confidence is single-source.
//! - N. NEC/Hudson, *PC-FXGA Authoring Software GMAKER Starter Kit,
//!   Version 1.0, Device Notes: `HuC6230`*, English translation in
//!   [pcfx_toolchain at 0ba9e9814ece14c29206aa9bcad1c74f9432ed19](https://github.com/gameblabla/pcfx_toolchain/tree/0ba9e9814ece14c29206aa9bcad1c74f9432ed19).
//!   `DOCUMENTATION/ENGLISH_TRANSLATION/C6230/C6230.md:62–168,170–271,273–377,381–513,542–548`.
//!   Confidence is official for the stated chip interface and limits.
//!
//! Stage 1 inspected Mednafen and compared selected edges with the related
//! PCFXemu (46e09734a9204c0bee09736bc54c68ba358abf55), MiSTer
//! (e81cc46eabf627a5887422cfea1c4c6adb838a85) and the device notes. Reference
//! source exposure is research-only. An independent Stage 2 author implements
//! from this spec. Mednafen offers a faulty-encoder compatibility option and
//! a reset-click suppression option. Both are excluded from this contract.

/// Board-facing slot for the write-only `HuC6230`. CORE1 publishes timed
/// silence; #700 mounts the chip here.
pub(super) struct SoundBoxSlot;

impl super::devices::Device for SoundBoxSlot {}

impl SoundBoxSlot {
    /// ADPCM runs before drive/KING transfer writes. The board lends KING for word fetches.
    pub fn service_adpcm(&mut self, _king: &mut super::king::King, at: u64) {
        super::devices::Device::service(self, at);
    }

    pub const fn next_psg_edge(&self) -> u64 {
        u64::MAX
    }

    pub fn service_psg(&mut self, _at: u64) {}
}
