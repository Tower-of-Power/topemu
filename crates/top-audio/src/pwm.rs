// SPDX-License-Identifier: MPL-2.0
//! Sega 32X PWM — level-stream reconstruction to host audio (MAR-32-R4 §3.4).
//!
//! # Used in
//!
//! 32X cartridge and Mega CD compositions: the two PWM FIFOs in the adapter
//! (device registers and timing in `crates/top-core/src/x32/pwm.rs`) feed this
//! reconstruction, which produces the canonical stereo stream. The adopted
//! model is the owner's selected 32X reference, ares, including its divergences
//! from Sega's duty description \[1]; confidence attaches to each behaviour
//! below, not to the whole emulator.
//!
//! # Overview
//!
//! Sega's manual describes an unsigned duty width for the physical pin \[2];
//! the adopted audio model instead takes the signed 12-bit sample, divides by
//! the period, removes DC at the PWM rate, clips, and cubic-resamples to the
//! host rate \[1]. No pin pulse train is reconstructed in the audio path.
//! Register, IRQ and DMA timing stay with the device in
//! `crates/top-core/src/x32/pwm.rs`.
//!
//! # Register / port map
//!
//! ```text
//! Width W (12 bits, per FIFO)  Held sample; signed interpretation S in the adopted model
//! Cycle C (12 bits)            Q = max(1, (C-1) mod 4096); C=1 stops consumption
//! Route (per destination)      0 zero, 1 own FIFO, 2 opposite FIFO, 3 prohibited (treated as zero)
//! Output                       Fp = F_SH2 / Q per destination: DC removal, clip +/−1, resample
//! ```
//!
//! # Behaviour and quirks
//!
//! #### 1. Sample value: distinguish Sega duty from the adopted audio model
//!
//! \[2] p. 57 describes an unsigned amplitude count `(W−1) mod 4096`: W=1
//! means count zero (negative extreme), and W=0 means count 4095 (positive
//! extreme). The period is `P=(C−1) mod 4096` SH-2 clocks. C=0 gives P=4095;
//! C=1 stops PWM consumption. \[3] describes offset-binary PCM conversion and a
//! nonzero silence code for unsigned source PCM. **Confidence: official.**
//!
//! For interpreting a physical duty average, an in-range count halfway through
//! P is the nominal centre: W=P/2+1 when representable (C=1047 gives W=524).
//! The ideal bipolar duty expression would be `2*count/P−1`. This is a
//! mathematical interpretation of \[2], **not the adopted ares conversion**; the
//! physical comparator at above-period counts is still unmeasured (U-0054).
//!
//! **Adopt \[1], single-source (ares), for output reconstruction:** mask each
//! written sample to 12 bits and interpret that bit pattern as a signed
//! 12-bit integer S: 0…2047 are nonnegative; 2048…4095 represent −2048…−1.
//! At each PWM period select the routed held sample and form
//!
//! `x = S / Q`, where `Q=max(1, (C−1) mod 4096)`.
//!
//! There is **no W−1 adjustment, no subtraction of P/2, no unsigned width
//! clamp to P, and no gain dependent on FIFO write frequency** in this model.
//! The float denominator in \[1] is binary32; its audio/DC processing is binary64.
//! Independent fixed-point arithmetic must document its numerical tolerance.
//! (\[1] `m32x.hpp:149–174`, `pwm.cpp:13–14,37–60`.)
//!
//! | Raw width | Adopted-model input x before DC removal | Consequence |
//! |---|---|---|
//! | 0 | 0 | Zero input, unlike \[2]'s maximum positive duty count. |
//! | 1 | 1/Q | No special negative-extreme mapping. |
//! | 524, C=1047 | 524/1046 | About 0.501 before DC removal; approaches silence after settling. |
//! | W≥C, W<2048 | W/Q, potentially >1 | No width saturation; DC removal happens before amplitude clipping. |
//! | 2047 → 2048 | 2047/Q → −2048/Q | Signed wrap discontinuity; do not smooth it or substitute unsigned duty. |
//! | 4095 | −1/Q | Not a positive extreme in A. |
//!
//! This whole table is **single-source (ares)** and deliberately records the
//! manual divergence. The ares output has no unique fixed “silence width”:
//! **any constant held width becomes zero after DC removal settles**. W=0 is
//! also zero immediately from a cold audio state. The half-period width is a
//! useful nominal silence stimulus, not the input zero point of A. For widths
//! in one signed region, audio changes scale as ΔW/Q, not 2ΔW/Q. For example,
//! a symmetric two-level waveform separated by ΔW has a nominal AC peak
//! ΔW/(2Q), before filter response/clipping. (\[1] and \[3] as above.)
//!
//! #### 2. Carrier removal, DC and host-rate conversion
//!
//! \[1], \[5] and \[6] deliver sample levels at period consumption events (or retain a
//! DAC level until its next update); none feeds a reconstructed pin pulse
//! train to the audio stream. Adopt that abstraction, **consensus**. Exact
//! centering, scaling and interpolation are **not consensus** (see §6).
//! Filling a FIFO is not an output update: queued writes take effect when
//! consumed, including batches of three written at one timestamp.
//! (\[1] `pwm.cpp:24–60`; \[5] `pwm.c:94–110`; \[6] `mega32x.cpp:794–837`.)
//!
//! The adopted signal chain for each destination channel is:
//!
//! 1. Select the signed held sample and divide by Q (§1).
//! 2. Apply DC removal at PWM rate, with transfer function
//!    `H(z)=(1−z⁻¹)/(1−0.999z⁻¹)`, initially zero history.
//! 3. Clip that DC-removed value to [−1,+1]. Keep the **unclipped** DC-filter
//!    history; do not feed clipping back into it.
//! 4. Apply the stream's anti-alias low-pass when triggered below.
//! 5. Cubic-resample those values to the host rate; mix at that rate.
//!
//! Steps 1–5 and their ordering are **single-source (ares)** (\[1] `pwm.cpp:49–60`,
//! `dc-removal.hpp:16–24`, `stream.cpp:113–125`, `stream.hpp:53–62`). A constant
//! input step x from reset produces `x*0.999^n` before clipping. At about
//! 22 kHz the DC pole corresponds to roughly 3.5 Hz, not a 20 Hz high-pass;
//! its physical frequency changes with the PWM rate. The numbers are an
//! emulator filter definition, not measured 32X component values.
//!
//! The input rate is `Fp=F_SH2/Q`, with `F_SH2=3*F_MD_master/7`, using the
//! selected region's clock. For C=1047 use the actual `F_SH2/1046`, not rounded
//! 22,000 Hz. Produce one stereo input frame per period, including held
//! values on underrun. Host sample times follow an accumulated fractional
//! Fp/Fhost phase, not a per-video-frame sample-count estimate. (\[1]
//! `pwm.cpp:60–62,92–96`; `cubic.hpp:29–81`, **single-source (ares)**.)
//!
//! \[1] uses a four-sample cubic interpolant. Between the middle two samples,
//! its endpoint values are those samples and its endpoint derivatives are
//! respectively the difference of the following and preceding samples at each
//! endpoint (unit sample spacing, **no factor 1/2**). This specifies \[1]'s cubic
//! shape without copying its polynomial implementation; a generic Catmull–Rom
//! routine with half-sized tangents is not identical. Retain four history
//! samples and fractional phase across ordinary output blocks. A source-rate
//! change calls stream frequency setup, which resets interpolation history,
//! phase, output queue and anti-alias filters; DC history is retained. Resetting
//! these on every host callback would be incorrect. (\[1] `cubic.hpp:29–81`,
//! `stream.cpp:6–31`, **single-source (ares)**.)
//!
//! When `Fp≥2*Fhost`, \[1] inserts a sixth-order Butterworth low-pass at
//! `min(25000 Hz, Fhost/2−2000 Hz)` before the cubic resampler. At a 48 kHz
//! host rate this is 22 kHz. It uses three second-order sections at Fp, with
//! Butterworth Q values approximately 0.517638, 0.707107, 1.931852. Below
//! that rate threshold A has **no stream anti-alias low-pass**. Adopt that
//! threshold and response as the reference; this is not an assertion that
//! cubic interpolation is an ideal band-limited converter at every rate ratio.
//! (\[1] `stream.cpp:19–30`, **single-source (ares)**.)
//!
//! A constant centre width therefore has no persistent ~22 kHz carrier to
//! alias into 48 kHz audio. Rectangular-pin integration on the 48 kHz grid
//! retains carrier energy and is not this contract. A filter added after such
//! integration is not an equivalent substitute. Period-varying audio can still
//! have resampling images; “no carrier” does not promise a brick-wall spectrum.
//! (Derived signal property of the adopted level-stream model.)
//!
//! #### 3. Analogue path and gain against Mega Drive sources
//!
//! \[2] §3.4 describes integration of pulses into an audio waveform; \[3] discusses
//! charging the capacitors and gradual changes at sound start/end. \[4] item 20
//! specifies changing R71/R73 from 3 kΩ to 10 kΩ on target 2.0x to improve
//! PWM/FM balance, says production units are modified, and warns that combining
//! maximum levels can distort. These are **official**, not a calibrated transfer
//! function or a PWM/YM2612/PSG gain ratio.
//!
//! **Adopt \[1]'s normalized stream scale, single-source (ares):** PWM has unity
//! stream gain following `S/Q → DC removal → clip ±1`. No additional 8192
//! pin-level multiplier or factor two for bipolar conversion is applied.
//! In a mixer whose normalized unit equals 32768 PCM units, one normalized
//! PWM unit is **32768 PCM units**. A within-region width swing of Q therefore
//! has approximately 32768 PCM units peak-to-peak, or ±16384 about its settled
//! mean; this is not an extra half-gain setting. Use a wide mix accumulator and
//! the existing final saturation after summing sources. Cubic interpolation
//! can overshoot the pre-resampler clip; do not silently add another PWM clamp.
//! (\[1] `pwm.cpp:49–60`, `cubic.hpp:52–71`.)
//!
//! For comparison in **the same ares stream domain**, YM2612 samples are divided
//! by 32768; PSG sums its four unipolar voice levels, divides by four, then
//! multiplies by 0.625. Thus the respective stream gains are PWM 1, YM2612
//! 1/32768 per YM integer unit, PSG 0.625/4 per voice-level unit. These are
//! precise digital normalization rules, **not a statement that all chips have
//! equal acoustic maximum or RMS volume**. \[1] applies first-order 20 Hz high-pass
//! and 2840 Hz low-pass to its YM2612 and PSG streams; **it does not apply those
//! filters to PWM**. (\[1] `opn2.cpp:8–27`, `psg.cpp:1–31`, **single-source (ares)**.)
//!
//! Implementing this PWM contract does not replace Tower of Power's separately
//! measured MD source balance. Convert PWM into
//! the same normalized host mixer domain; do not recalibrate PSG to ares's
//! 0.625 as a side effect. A physical PWM-versus-current-MD-board gain remains
//! U-0007. The ares unity
//! PWM stream gain is the concrete default pending that measurement.
//!
//! No named-hardware PWM frequency-response or PWM/FM/PSG amplitude sweep was
//! found in the inspected \[2], PWM Driver, \[4], repository census, desk 32X/audio
//! notes and baseline implementations. No 32X analogue cutoff/order is claimed
//! as `hw-measured`. Do not label \[1]'s generic resampling filter or YM/PSG
//! 2840 Hz filter as the physical 32X reconstruction network. Board-specific
//! pole frequencies, output voltage/load and mix ratio remain **unknown** under
//! U-0007; they do not block implementing A.
//!
//! #### 4. Empty FIFO, reset and stopped operation
//!
//! A nonempty FIFO advances once per active period. Empty reads retain the
//! last consumed sample independently on each side, so an underrun holds
//! **the input width**, not the previous host sample and not an audio mute.
//! DC removal/resampling continue; a held nonzero width decays toward silence
//! rather than producing a perpetual carrier. \[2] p. 57 is **official** for
//! holding the width; \[1]/\[5]/\[6] agree on holding an output level (**consensus**).
//! \[1]'s decay is **single-source (ares)**. FIFO depth remains three and a full
//! push drops the oldest queued sample (\[2] pp. 25,57; \[1] `m32x.hpp:149–162`).
//!
//! At fresh power-on the controls, cycle, active samples and audio histories
//! are zero; both queues are empty. With outputs disabled the zero stream
//! stays silent. The core preserves PWM reconstruction state across both
//! front-panel reset and SH-2 RES assertion. \[1]'s power routine clears active
//! samples, queue contents, latches and DC state and resets stream
//! frequency/history. **Reset caveat:**
//! its FIFO `flush()` does not explicitly clear the separate last-read fallback.
//! A reused PWM object's warm reset can therefore expose that retained fallback
//! on a later empty read. Preserve that distinction for reference comparison;
//! \[2]'s reset-width-zero statement does not establish this warm-reset effect.
//! (\[1] `pwm.cpp:70–89`, `m32x.hpp:149–162`, **single-source (ares)**; hardware
//! confirmation tracked in U-0054.)
//!
//! When both routes are off, or C=1, \[1] stops FIFO consumption and period IRQ/DMA
//! work, but its audio producer still runs. Disabled routes feed zero before
//! DC removal, allowing a decay transient. C=1 uses Q=1 and can feed a routed
//! held sample into the continuing audio chain even though no new width is
//! consumed. Do not divide by zero, drain a stopped FIFO or force-reset the
//! filter each period. (\[1] `pwm.cpp:13–60,92–96`, **single-source (ares)**.)
//!
//! #### 5. Mono/stereo routing and gain
//!
//! Each destination selects its own FIFO (mode 1), opposite FIFO (mode 2), or
//! zero (mode 0). \[1] treats prohibited mode 3 as zero. When either destination
//! is enabled in mode 1/2 both FIFOs advance. A mono-port write queues the
//! same 12-bit word into both FIFOs; it is not an instruction to sum them.
//! (\[1] `io-internal.cpp:270–295`, `pwm.cpp:24–47`, **single-source (ares)**;
//! mono writes and draining the disabled side also \[2] pp. 24–25, **official**.)
//!
//! No 2× boost, −3 dB pan law or half-volume attenuation is applied for mono.
//! Identical stereo streams have the same per-channel amplitude as either
//! channel alone. \[1] can select one FIFO for both destinations without gain
//! change, even though \[2] prohibits that configuration. DC histories belong
//! to the two **destinations**, so rerouting can produce independent transients.
//! Host mono downmix is a separate presentation operation, not a PWM gain.
//! (\[1] `pwm.cpp:37–60`, **single-source (ares)**.)
//!
//! #### 6. Divergences: do not blend these into the ares contract
//!
//! | Source | Difference from A; disposition |
//! |---|---|
//! | \[2] / development guidance | W−1 unsigned duty and W=0 positive extreme versus \[1]'s signed raw W with DC removal. Retain official register documentation, adopt \[1] for audio, explicitly test W=0 and the 2047/2048 discontinuity. |
//! | `PicoDrive` | Decrements W modulo 4096 on enqueue, clamps the resulting count to P, scales with a fixed-point divisor P+1 and subtracts 32768. Its ordinary full-width swing is about twice \[1]'s. Maps its period buffer to host samples by fixed-point index selection, without \[1]'s cubic/DC chain. Adopt none of these differences (P cited above). |
//! | MAME | Writes raw words at consumption into a 12-bit R2R DAC abstraction with per-side route gain 0.4. No period-normalized signed S/Q and explicit PWM DC-removal chain in this device; therefore its DAC gain 0.4 is not interchangeable with \[1]'s normalization. Its routing callback is FIFO-to-destination, which also differs in prohibited configurations. Adopt A (M cited above). |
//! | Genesis Plus \[8] | No PWM code or advertised 32X branch found in inspected upstream. No reconstruction/gain evidence and no consensus vote. A similarly named frontend using `PicoDrive` would be P evidence, not an independent \[8] model. |
//! | Gens/GS II | No PWM implementation found in inspected source tree. No reconstruction/gain evidence; do not attribute older Gens/GS behaviour to it. |
//! | jgenesis | Clamps raw unsigned W to P and maps to [−1,+1], without \[2]'s W−1. Offers cubic Hermite or windowed-sinc resampling and an optional MD low-pass on PWM. Its conversion includes a note questioning DC treatment. Adopt \[1], not this blend (J cited above). |
//!
//! The rationale for choosing A is the owner's per-system 32X reference
//! selection, consistent with the clean-room baseline policy, not an invented
//! claim that every ares edge case has been measured on silicon.
//!
//! #### For the implementer
//!
//! - **Formula:** one period frame per side, `x=sign_extend_12(W)/Q`,
//!   `Q=max(1,(C−1) mod 4096)`; no W−1 or width-to-cycle clipping in audio.
//! - **Filter/resample:** per-destination DC removal with pole 0.999 at Fp,
//!   clip ±1, conditional sixth-order stream LPF (§2), four-point ares-shaped
//!   cubic to 48 kHz. Never generate the pin carrier in the host audio path.
//! - **Gain:** unity normalized PWM stream; 32768 PCM units per normalized unit.
//!   Sum with current YM/PSG streams in a wide accumulator; final mix saturation.
//! - **Synthetic SH-2 tests:** C=1047, route 1/1, maintain W=524 past 20,000
//!   periods: pre-clip DC residual <10⁻⁸ and no persistent carrier line in the
//!   settled 48 kHz output (allow numeric noise). W=0 from fresh reset is silent
//!   immediately. Check constant-W settling for 1, 2047, 2048 and 4095 too.
//! - **Full-scale square:** C=1047, alternate W=1 and W=1047 in blocks of
//!   22 periods; input level difference is exactly 1 normalized unit. Compare
//!   amplitude/phase to the stated DC+cubic response (not ideal hard ±1 rails).
//!   Test signed 2047→2048 and short-Q clipping separately, including filter
//!   recovery with unclipped history. Tag these expectations `single-source (ares)`.
//! - **Underrun/routing/reset:** enqueue distinguishable widths, stop writes,
//!   verify held width and exponential decay; refill and check the next period.
//!   Mono writes must match separate equal L/R writes without a level boost;
//!   swap, disable and same-source routing must retain independent destination
//!   histories. Check C=0/1/2, source-rate reset of cubic history, no video-block
//!   phase drift, fresh power silence, and the warm-reset fallback caveat (§4).
//!
//! #### Tower of Power deterministic projection
//!
//! The implementation uses Q40 signal/history values, exact `999/1000` DC
//! feedback, and Q48 coefficients for the three Butterworth sections. The
//! coefficient generator uses the bilinear low-pass equations and the three
//! specified Butterworth poles; it emits constants for every eligible integer
//! period in NTSC and PAL. No floating point, FMA, transcendental call or host
//! clock enters sample generation. Each coefficient is rounded within half a
//! Q48 unit. Division of signed fixed-point intermediates truncates toward zero.
//! DC feedback rounding contributes less than `1000 / 2^40` normalized units
//! in steady state; the source division adds less than one Q40 unit.
//!
//! This is a numerical approximation to A, not bit equality with its binary64
//! DSP. The independent direct-form-I floating reference test
//! `top-audio::pwm::tests::square_signed_wrap_and_lowpass_match_reference_within_one_hundredth_pcm_unit`
//! requires less than **0.01 PCM unit before final PCM quantization** for its
//! NTSC/PAL square, signed-wrap and clip-recovery vectors at P=1,2,7,237,239,
//! 240,1046,4095. This is the checked vector error bound, not a proof over all
//! possible infinite input streams. Final signed-16-bit conversion adds less
//! than one PCM unit of quantization. The constant-width test checks DC residual
//! below 10^-8 after 20,000 periods and exact zero for every sample of a settled
//! 48 kHz second. The cubic uses the specified full-difference endpoint
//! slopes with a causal **two-source-period delay**, retained across output
//! blocks. Rate setup clears cubic/low-pass history and phase, preserving DC
//! history; ordinary FIFO underruns and buffer cuts do not clear anything.
//!
//! The native reconstruction history is canonical machine state under
//! ADR-0005 §4. The adaptive 48 kHz-to-device-rate host converter remains outside
//! it. New `SERX` File version 14 carries the reconstruction history; v13
//! pin-integrator fields are decoded and discarded on migration, restarting
//! zeroed reconstruction history at the last canonical PCM grid edge while
//! preserving PWM registers, held widths, queues and timer/DREQ phase. A migrated
//! save can therefore have a short audio transient. Fresh power starts zeroed;
//! current-format save/load is sample-exact. The 32X behaviour epoch is 18.
//! MD, PBC, Mode 1, CD-DA and `MegaSD` source policies are unchanged.
//!
//! # Known unknowns
//!
//! - U-0054 — Exact PWM timing: physical comparator above-period counts, timer
//!   phase after rewrite, and hardware confirmation of the adopted model.
//! - U-0007 — Physical PWM-versus-Mega-Drive board gain, mix ratio, pole
//!   frequencies, output voltage and load.
//!
//! # References
//!
//! 1. ares authors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98):
//!    `ares/md/m32x/pwm.cpp:12–60,70–96`; `m32x.hpp:134–177`; `io-internal.cpp:246–295`;
//!    `ares/ares/node/audio/stream.cpp:6–31,113–125`, `stream.hpp:53–62`;
//!    `nall/nall/dsp/iir/dc-removal.hpp:16–24`; `nall/nall/dsp/resampler/cubic.hpp:29–81`;
//!    `ares/md/opn2/opn2.cpp:8–27`; `ares/md/vdp/psg.cpp:1–31`.
//! 2. Sega, [32X Hardware Manual MAR-32-R4](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf),
//!    §3.4, printed pp. 55–57 (especially p. 57, PDF page 59, visually checked) and output controls pp. 24–25.
//!    Desk archive SHA-256 `4f99f6503dd98e84ea1a6116ae23f6a8284d8caa74c50866493b3b9f911200bb`.
//! 3. Sega, [PWM Driver Ver. 1.06, MAR-61-F-040695](https://drive.google.com/file/d/1n8Z1YbdRGj43scaSjRbL48P19kT7ttIB/view),
//!    "PWM Sound Sources for the 32X" (PDF pp. 3–4) and initialization: offset-binary
//!    development guidance, FIFO cadence and capacitor charging.
//! 4. Sega, Technical Information MAR-41-R8, item 20, printed p. 6; also
//!    [Technical Bulletin #20](https://drive.google.com/file/d/115e1_AHz_BEnB_wQE3F4iLS_gVo5TizM/view),
//!    indexed in [Exodus TechDocs](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html).
//! 5. `PicoDrive` contributors, [PicoDrive at 91a378c503](https://github.com/notaz/picodrive/blob/91a378c503e3ae7fa1966b19b55b18f234b98f60/pico/32x/pwm.c):
//!    `pwm.c:25–45,60–65,94–110,233–263,270–399`.
//! 6. MAME contributors, [MAME at 1e890da911](https://github.com/mamedev/mame/blob/1e890da911532ce47aa63b52fd9e0321c3f7d863/src/mame/shared/mega32x.cpp):
//!    `src/mame/shared/mega32x.cpp:763–837,856–893,1687–1688`.
//! 7. jgenesis contributors, [jgenesis at c00da91eaf](https://github.com/jsgroth/jgenesis/tree/c00da91eaf406d7bef8775a498646b2e2db51d6c/backend/s32x-core/src):
//!    `pwm.rs:182–235,369–384`, `audio.rs:20–62,75–131`. Supplementary comparison, not the selected reference.
//! 8. Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0` and Gens/GS II at
//!    `30101424a629907e3c8bf3c9d044ae63eb0663e0`: recursive source-tree inventory. No 32X PWM
//!    implementation was found in either; the GX branches contained only `master`, and GS2's
//!    32X firmware data (neither downloaded nor read) is not a PWM model.

use top_state::pod_struct;

mod chip;
pub use chip::{Programming, Pwm, PwmPort, PwmView};

#[path = "pwm_coefficients.rs"]
mod coefficients;

const ONE: i64 = 1 << 40;
const S: u64 = 7;

/// Q40 signal history, Q48 biquad coefficients and exact rational clock phase.
/// The device-rate adaptive converter is a separate host concern.
#[derive(Clone, Copy)]
pub struct PwmReconstruction {
    sample_at: u64,
    source_at: u64,
    next: u64,
    period: u16,
    source: [i16; 2],
    previous: [i64; 2],
    dc: [i64; 2],
    sections: [[[i64; 2]; 3]; 2],
    history: [[i64; 4]; 2],
}
pod_struct!(PwmReconstruction {
    1 => sample_at: u64, 2 => source_at: u64, 3 => next: u64,
    4 => period: u16, 6 => source: [i16; 2],
    7 => previous: [i64; 2], 8 => dc: [i64; 2],
    9 => sections: [[[i64; 2]; 3]; 2], 10 => history: [[i64; 4]; 2],
});

impl Default for PwmReconstruction {
    fn default() -> Self {
        Self::new(0)
    }
}

fn product(value: i64, coefficient: i64) -> i64 {
    i64::try_from(i128::from(value) * i128::from(coefficient) / (1i128 << 48)).unwrap()
}

impl PwmReconstruction {
    #[must_use]
    pub const fn new(at: u64) -> Self {
        Self {
            sample_at: at,
            source_at: at,
            next: (at / S + 4095) * S,
            period: 4095,
            source: [0; 2],
            previous: [0; 2],
            dc: [0; 2],
            sections: [[[0; 2]; 3]; 2],
            history: [[0; 4]; 2],
        }
    }

    #[must_use]
    pub const fn grid(&self) -> u64 {
        self.sample_at
    }

    fn coefficients(&self, pal: bool) -> Option<[[i64; 5]; 3]> {
        let index = usize::from(self.period - 1);
        if pal {
            coefficients::PAL.get(index).copied()
        } else {
            coefficients::NTSC.get(index).copied()
        }
    }

    fn consume(&mut self, at: u64, pal: bool) {
        let coefficients = self.coefficients(pal);
        for channel in 0..2 {
            let input = i64::from(self.source[channel]) * ONE / i64::from(self.period);
            self.dc[channel] = input - self.previous[channel] + self.dc[channel] * 999 / 1000;
            self.previous[channel] = input;
            // Clip only here; the DC history above retains its unclipped value.
            let mut value = self.dc[channel].clamp(-ONE, ONE);
            if let Some(coefficients) = coefficients {
                for (state, [b0, b1, b2, a1, a2]) in
                    self.sections[channel].iter_mut().zip(coefficients)
                {
                    let output = product(value, b0) + state[0];
                    state[0] = product(value, b1) - product(output, a1) + state[1];
                    state[1] = product(value, b2) - product(output, a2);
                    value = output;
                }
            }
            self.history[channel].rotate_left(1);
            self.history[channel][3] = value;
        }
        self.source_at = at;
        self.next = at.saturating_add(u64::from(self.period) * S);
    }

    fn before(&mut self, at: u64, pal: bool) {
        while self.next < at {
            self.consume(self.next, pal);
        }
    }

    fn rate(&mut self, at: u64, period: u16) {
        assert!((1..4096).contains(&period));
        if self.period != period {
            self.period = period;
            self.sections = [[[0; 2]; 3]; 2];
            self.history = [[0; 4]; 2];
            self.source_at = at / S * S;
            self.next = self.source_at + u64::from(period) * S;
        }
    }

    /// Register changes update the source for its next period. Disabled/stopped
    /// hardware still drives the reconstruction producer (without draining FIFOs).
    pub fn configure(
        &mut self,
        at: u64,
        period: u16,
        source: [i16; 2],
        next: Option<u64>,
        pal: bool,
    ) {
        self.before(at, pal);
        self.rate(at, period);
        self.source = source;
        if let Some(next) = next {
            if self.next != next {
                // Enabling a stopped timer restarts its S-clock period.
                // Re-anchor interpolation too, rather than extrapolating
                // beyond the four-point interval during the extended gap.
                self.source_at = next - u64::from(period) * S;
                self.next = next;
            }
        }
    }

    /// One actual FIFO consumption edge, including a held width on underrun.
    pub fn frame(&mut self, at: u64, period: u16, source: [i16; 2], pal: bool) {
        self.before(at, pal);
        self.rate(at, period);
        self.source = source;
        self.consume(at, pal);
    }

    /// Four-point Hermite shape with full difference tangents, delayed two
    /// source periods so that no future guest event or host-buffer lookahead is needed.
    ///
    /// # Panics
    /// If time goes backwards or the state has not passed validation.
    #[must_use]
    pub fn sample(&mut self, at: u64, pal: bool) -> [i32; 2] {
        self.level(at, pal).map(|value| {
            // Interpolation overshoot is retained for the final wide mixer sum.
            i32::try_from(i128::from(value) * 32768 / i128::from(ONE)).unwrap()
        })
    }

    fn level(&mut self, at: u64, pal: bool) -> [i64; 2] {
        assert!(at >= self.sample_at);
        while self.next <= at {
            self.consume(self.next, pal);
        }
        self.sample_at = at;
        let duration = u64::from(self.period) * S;
        let phase =
            i64::try_from((u128::from(at - self.source_at) << 40) / u128::from(duration)).unwrap();
        let multiply = |a: i64, b: i64| {
            i64::try_from(i128::from(a) * i128::from(b) / i128::from(ONE)).unwrap()
        };
        self.history.map(|[a, b, c, d]| {
            let slope_b = c - a;
            let slope_c = d - b;
            let quadratic = 3 * (c - b) - 2 * slope_b - slope_c;
            let cubic = 2 * (b - c) + slope_b + slope_c;
            b + multiply(
                phase,
                slope_b + multiply(phase, quadratic + multiply(phase, cubic)),
            )
        })
    }

    #[must_use]
    pub fn valid(&self, grid: u64, cut: u64) -> bool {
        (1..4096).contains(&self.period)
            && self.sample_at == grid
            && grid <= cut
            && self.next > grid
            && self.source_at <= cut
            && self.next > self.source_at
            && self.next - self.source_at <= u64::from(self.period) * S
            && self.source.iter().all(|v| (-2048..2048).contains(v))
            && self
                .previous
                .iter()
                .all(|v| v.unsigned_abs() <= 2048 * ONE as u64)
            && self
                .dc
                .iter()
                .all(|v| v.unsigned_abs() <= 4096 * ONE as u64)
            && self
                .sections
                .iter()
                .flatten()
                .flatten()
                .chain(self.history.iter().flatten())
                .all(|v| v.unsigned_abs() <= 8 * ONE as u64)
    }
}

#[cfg(test)]
#[allow(clippy::float_arithmetic, clippy::cast_precision_loss)]
mod tests {
    use super::*;

    #[test]
    fn reenabled_timer_reanchors_the_cubic_interval_on_the_sh_clock() {
        let mut audio = PwmReconstruction::new(0);
        audio.configure(0, 4095, [73; 2], None, false);
        let at = 4095 * S - 1;
        let next = (at / S + 4095) * S;
        audio.configure(at, 4095, [73; 2], Some(next), false);
        assert_eq!(audio.source_at, at / S * S);
        assert_eq!(audio.next - audio.source_at, 4095 * S);
        assert!(audio.valid(0, at));
        let _ = audio.sample(next - 1, false);
        assert!(audio.valid(next - 1, next - 1));
    }

    // Single-source (ares), reference 603. Constant widths must remove DC, including
    // the signed wrap and values which the old duty path clipped.
    #[test]
    fn constants_settle_without_a_carrier_and_zero_is_immediately_silent() {
        for raw in [0, 1, 524, 2047, -2048, -1] {
            let mut audio = PwmReconstruction::new(0);
            audio.configure(0, 1046, [raw; 2], None, false);
            for i in 0..=20_001 {
                let output = audio.sample(i * 1046 * S, false);
                if raw == 0 || i >= 20_000 {
                    assert_eq!(output, [0; 2], "raw={raw} period={i}");
                }
            }
            assert!(
                audio
                    .dc
                    .iter()
                    .all(|n| n.unsigned_abs() < (ONE / 100_000_000) as u64)
            );
            // Every host sample in a whole settled second is zero, a stronger
            // carrier-absence assertion than an FFT-bin threshold.
            let begin = 20_002 * 1046 * S;
            for i in 0..48_000 {
                assert_eq!(
                    audio.sample(begin + i * 161_079_525 / 48_000, false),
                    [0; 2]
                );
            }
        }
    }

    #[test]
    fn constant_input_settles_to_exact_pcm_zero_with_lowpass_enabled() {
        let period = 237;
        let duration = u64::from(period) * S;
        for (pal, hz) in [(false, 161_079_525), (true, 159_610_272)] {
            let mut audio = PwmReconstruction::new(0);
            audio.configure(0, period, [118, -118], None, pal);
            assert!(audio.coefficients(pal).is_some());
            let transient = audio.sample(8 * duration, pal);
            assert_ne!(transient[0], 0);
            assert_ne!(transient[1], 0);

            let settled = (20_000 * duration * 48_000).div_ceil(hz);
            for index in settled..settled + 48_000 {
                assert_eq!(
                    audio.sample(crate::grid_tick(index, hz), pal),
                    [0; 2],
                    "pal={pal} sample={index}"
                );
            }
        }
    }

    #[test]
    fn underrun_holds_the_input_and_source_changes_preserve_dc_history() {
        let mut implicit = PwmReconstruction::new(0);
        implicit.configure(0, 1046, [524, -73], None, false);
        let mut explicit = implicit;
        for i in 1..=200 {
            let at = i * 1046 * S;
            explicit.frame(at, 1046, [524, -73], false);
            assert_eq!(implicit.sample(at, false), explicit.sample(at, false));
        }
        let dc = implicit.dc;
        implicit.configure(201 * 1046 * S, 4095, [0; 2], None, false);
        assert_ne!(implicit.dc, [0; 2]);
        assert_eq!(implicit.history, [[0; 4]; 2]);
        assert!(implicit.dc[0].unsigned_abs() <= dc[0].unsigned_abs());
    }

    // Independent floating reference: direct-form-I IIR and Hermite basis
    // functions rather than the production transposed sections/Horner form.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn square_signed_wrap_and_lowpass_match_reference_within_one_hundredth_pcm_unit() {
        let mut worst = 0.0f64;
        for pal in [false, true] {
            let hz = if pal { 159_610_272 } else { 161_079_525 };
            for period in [1u16, 2, 7, 237, 239, 240, 1046, 4095] {
                let mut audio = PwmReconstruction::new(0);
                audio.configure(0, period, [0; 2], None, pal);
                let fp = hz as f64 / (7.0 * f64::from(period));
                let coefficients = (fp >= 96_000.0).then(|| {
                    [1.0, 3.0, 5.0].map(|k| {
                        let q = 1.0 / (2.0 * (k * core::f64::consts::PI / 12.0).cos());
                        let angle = 2.0 * core::f64::consts::PI * 22_000.0 / fp;
                        let alpha = angle.sin() / (2.0 * q);
                        let c = angle.cos();
                        [
                            (1.0 - c) / 2.0,
                            1.0 - c,
                            (1.0 - c) / 2.0,
                            -2.0 * c,
                            1.0 - alpha,
                        ]
                        .map(|v| v / (1.0 + alpha))
                    })
                });
                let mut previous = 0.0;
                let mut dc = 0.0;
                let mut filters = [[0.0; 4]; 3];
                let mut history = [0.0; 4];
                let mut next_grid = 1u64;
                for i in 1u64..=4000 {
                    let at = i * u64::from(period) * S;
                    // A unit input swing (1→1047), plus signed wrap and clip recovery.
                    let raw: i16 = match i / 22 % 6 {
                        0 | 2 => 1,
                        1 | 3 => 1047,
                        4 => 2047,
                        _ => -2048,
                    };
                    // Output samples before this input use only earlier history.
                    while crate::grid_tick(next_grid, hz) < at {
                        let tick = crate::grid_tick(next_grid, hz);
                        let phase = (tick - (i - 1) * u64::from(period) * S) as f64
                            / (u64::from(period) * S) as f64;
                        let [a, b, c, d] = history;
                        let expected = ((2.0 * phase.powi(3) - 3.0 * phase.powi(2) + 1.0) * b
                            + (phase.powi(3) - 2.0 * phase.powi(2) + phase) * (c - a)
                            + (-2.0 * phase.powi(3) + 3.0 * phase.powi(2)) * c
                            + (phase.powi(3) - phase.powi(2)) * (d - b))
                            * 32768.0;
                        let actual = audio.level(tick, pal)[0] as f64 * 32768.0 / ONE as f64;
                        let error = (actual - expected).abs();
                        assert!(
                            error < 0.01,
                            "pal={pal} P={period} i={i} actual={actual} expected={expected}"
                        );
                        worst = worst.max(error);
                        next_grid += 1;
                    }
                    audio.frame(at, period, [raw; 2], pal);
                    let input = f64::from(raw) / f64::from(period);
                    dc = input - previous + 0.999 * dc;
                    previous = input;
                    let mut value = dc.clamp(-1.0, 1.0);
                    if let Some(coefficients) = coefficients {
                        for (state, [b0, b1, b2, a1, a2]) in filters.iter_mut().zip(coefficients) {
                            let output = b0 * value + b1 * state[0] + b2 * state[1]
                                - a1 * state[2]
                                - a2 * state[3];
                            *state = [value, state[0], output, state[2]];
                            value = output;
                        }
                    }
                    history.rotate_left(1);
                    history[3] = value;
                }
            }
        }
        assert!(worst < 0.01, "before PCM quantization: {worst}");
    }

    #[test]
    fn chunking_and_stopped_short_periods_are_identical() {
        for period in [1, 2, 1046, 4095] {
            let mut whole = PwmReconstruction::new(0);
            whole.configure(0, period, [73, -31], None, true);
            let mut split = whole;
            for i in 0..1000 {
                let at = crate::grid_tick(i, 159_610_272);
                let expected = whole.sample(at, true);
                if i % 17 == 0 {
                    assert_eq!(split.sample(at, true), expected);
                }
            }
            assert_eq!(
                split.sample(crate::grid_tick(1000, 159_610_272), true),
                whole.sample(crate::grid_tick(1000, 159_610_272), true)
            );
        }
    }
}

#[cfg(test)]
mod coefficient_tests {
    //! Integer arithmetic only, so the result does not depend on the host's
    //! math library or on fused multiply-add.

    use super::*;

    /// Fraction bits of the reference values. A Q48 unit is `1 << 12` here, and
    /// the truncations below add up to less than 0.01 of one.
    const BITS: u32 = 60;
    const UNITY: i128 = 1 << BITS;
    /// pi, rounded down.
    const PI: i128 = 3_622_009_729_038_561_421;

    /// Sum a Taylor series whose first term is `term`, for x to the `power`:
    /// the cosine for (1, 0) and the sine for (x, 1).
    fn taylor(x: i128, mut term: i128, mut power: i128) -> i128 {
        let square = (x * x) >> BITS;
        let mut sum = 0;
        while term != 0 {
            sum += term;
            term = -((term * square) / UNITY) / ((power + 1) * (power + 2));
            power += 2;
        }
        sum
    }

    fn cosine(x: i128) -> i128 {
        taylor(x, UNITY, 0)
    }

    fn sine(x: i128) -> i128 {
        taylor(x, x, 1)
    }

    /// One Q48 unit at the scale of the reference values.
    const Q48_UNIT: i128 = 1 << (BITS - 48);

    /// The generator rounds each exact value to Q48 once, so a coefficient is
    /// at most half a unit from it. The other 0.01 unit covers the truncations
    /// in the reference values computed here.
    const TOLERANCE: i128 = Q48_UNIT / 2 + Q48_UNIT / 100;

    #[test]
    fn all_sections_are_stable_and_match_the_exact_butterworth_filter() {
        for (region, table, hz) in [
            ("NTSC", &coefficients::NTSC[..], 161_079_525i128),
            ("PAL", &coefficients::PAL[..], 159_610_272),
        ] {
            for (period, sections) in (1i128..).zip(table) {
                let angle = 2 * PI * 22_000 * 7 * period / hz;
                let c = cosine(angle);
                for (row, k) in sections.iter().zip([1, 3, 5]) {
                    // sin(angle) / 2Q, where 1 / 2Q is cos(k * pi / 12).
                    let alpha = (sine(angle) * cosine(k * PI / 12)) >> BITS;
                    let exact = [
                        (UNITY - c) / 2,
                        UNITY - c,
                        (UNITY - c) / 2,
                        -2 * c,
                        UNITY - alpha,
                    ]
                    .map(|value| value * UNITY / (UNITY + alpha));
                    for (index, (actual, exact)) in row.iter().zip(exact).enumerate() {
                        let difference = (i128::from(*actual) << (BITS - 48)) - exact;
                        assert!(
                            difference.abs() <= TOLERANCE,
                            "{region} period {period} section k={k} coefficient {index}: \
                             {actual} is {difference}/4096 of a Q48 unit from the exact value"
                        );
                    }
                    let [_, _, _, a1, a2] = *row;
                    assert!(
                        a2.unsigned_abs() < (1u64 << 48)
                            && (1i64 << 48) + a1 + a2 > 0
                            && (1i64 << 48) - a1 + a2 > 0,
                        "{region} period {period} section k={k} is unstable: a1={a1} a2={a2}"
                    );
                }
            }
        }
    }

    /// Pins every bit of the generator's output, because the tolerance above
    /// can let a change of one unit pass. FNV-1a over the little-endian values.
    #[test]
    fn the_tables_are_the_generated_ones() {
        for (region, table, expected) in [
            ("NTSC", &coefficients::NTSC[..], 0x9ecc_2026_f51a_5324_u64),
            ("PAL", &coefficients::PAL[..], 0xc514_06e8_2a35_38ec),
        ] {
            let digest = table
                .as_flattened()
                .as_flattened()
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                });
            assert_eq!(
                digest, expected,
                "{region} table digest is {digest:#x}: if tools/generate-pwm-filter.py \
                 changed on purpose, update the expected value"
            );
        }
    }
}
