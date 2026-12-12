<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 32X PWM output reconstruction

- Research/spec stage only; no implementation or game data.
- Date: 2026-12-09.
- Authority: **ares is the owner's reference for 32X**. Adopt the pinned ares
  output model below, including its divergences from Sega's duty description.
- Status: implementable reference contract, pending review and hardware calibration.
- Scope: FIFO sample to host audio. Register, IRQ and DMA timing remain in
  [system.md](system.md#pwm). This supersedes its provisional rectangular-pin
  audio projection, not the register timing contract.

## Evidence and source inventory

Line numbers below refer to these immutable revisions. Confidence attaches to
behaviour, not to the reputation of the whole emulator. An emulator result is
never a hardware measurement.

| Key | Reference and inspected sections |
|---|---|
| A | [ares@99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98): `ares/md/m32x/pwm.cpp:12–60,70–96`; `m32x.hpp:134–177`; `io-internal.cpp:246–295`; `ares/ares/node/audio/stream.cpp:6–31,113–125`, `stream.hpp:53–62`; `nall/nall/dsp/iir/dc-removal.hpp:16–24`; `nall/nall/dsp/resampler/cubic.hpp:29–81`; `ares/md/opn2/opn2.cpp:8–27`; `ares/md/vdp/psg.cpp:1–31` |
| R4 | Sega [32X Hardware Manual MAR-32-R4](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf), §3.4, printed pp. 55–57, especially p. 57 (PDF page 59), and output controls pp. 24–25. The p. 57 scan was visually checked, not inferred from incomplete OCR. Desk archive: `segaretro-32x-official/32xushardwaremanual.pdf`, SHA-256 `4f99f6503dd98e84ea1a6116ae23f6a8284d8caa74c50866493b3b9f911200bb`. |
| D | Sega [PWM Driver Ver. 1.06, MAR-61-F-040695](https://drive.google.com/file/d/1n8Z1YbdRGj43scaSjRbL48P19kT7ttIB/view), “PWM Sound Sources for the 32X” (PDF pp. 3–4), and initialization. Offset-binary development guidance, FIFO cadence and capacitor charging. This is the located sound-development manual; no separately titled “32X Development Manual” PWM chapter was located in the inspected archive/census/Exodus catalogue. |
| TI | Sega Technical Information MAR-41-R8, item 20, printed p. 6; also [Technical Bulletin #20](https://drive.google.com/file/d/115e1_AHz_BEnB_wQE3F4iLS_gVo5TizM/view), indexed in [Exodus TechDocs](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html). |
| P | [PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60](https://github.com/notaz/picodrive/blob/91a378c503e3ae7fa1966b19b55b18f234b98f60/pico/32x/pwm.c): `pico/32x/pwm.c:25–45,60–65,94–110,233–263,270–399`. |
| M | [MAME@1e890da911532ce47aa63b52fd9e0321c3f7d863](https://github.com/mamedev/mame/blob/1e890da911532ce47aa63b52fd9e0321c3f7d863/src/mame/shared/mega32x.cpp): `src/mame/shared/mega32x.cpp:763–837,856–893,1687–1688`. |
| J | [jgenesis@c00da91eaf406d7bef8775a498646b2e2db51d6c](https://github.com/jsgroth/jgenesis/tree/c00da91eaf406d7bef8775a498646b2e2db51d6c/backend/s32x-core/src): `pwm.rs:182–235,369–384`, `audio.rs:20–62,75–131`. Supplementary comparison, not the selected reference. |
| GX / GS2 | Genesis Plus GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0 and Gens/GS II@30101424a629907e3c8bf3c9d044ae63eb0663e0: recursive source-tree inventory. No 32X PWM implementation found in either. GX's advertised repository branches contained only `master`; no 32X branch was present. GS2 contains 32X firmware data, which was neither downloaded nor read; that is not a PWM model. Older Gens/GS is a different project and is not counted as GS2 evidence. |

## 1. Sample value: distinguish Sega duty from the adopted audio model

R4 p. 57 describes an unsigned amplitude count `(W−1) mod 4096`: W=1
means count zero (negative extreme), and W=0 means count 4095 (positive
extreme). The period is `P=(C−1) mod 4096` SH-2 clocks. C=0 gives P=4095;
C=1 stops PWM consumption. D describes offset-binary PCM conversion and a
nonzero silence code for unsigned source PCM. **Confidence: official.**

For interpreting a physical duty average, an in-range count halfway through
P is the nominal centre: W=P/2+1 when representable (C=1047 gives W=524).
The ideal bipolar duty expression would be `2*count/P−1`. This is a
mathematical interpretation of R4, **not the adopted ares conversion**; the
physical comparator at above-period counts is still unmeasured (U-0054).

**Adopt A, single-source (ares), for output reconstruction:** mask each
written sample to 12 bits and interpret that bit pattern as a signed
12-bit integer S: 0…2047 are nonnegative; 2048…4095 represent −2048…−1.
At each PWM period select the routed held sample and form

`x = S / Q`, where `Q=max(1, (C−1) mod 4096)`.

There is **no W−1 adjustment, no subtraction of P/2, no unsigned width
clamp to P, and no gain dependent on FIFO write frequency** in this model.
The float denominator in A is binary32; its audio/DC processing is binary64.
Independent fixed-point arithmetic must document its numerical tolerance.
(A `m32x.hpp:149–174`, `pwm.cpp:13–14,37–60`.)

| Raw width | A input x before DC removal | Consequence |
|---|---|---|
| 0 | 0 | Zero input, unlike R4's maximum positive duty count. |
| 1 | 1/Q | No special negative-extreme mapping. |
| 524, C=1047 | 524/1046 | About 0.501 before DC removal; approaches silence after settling. |
| W≥C, W<2048 | W/Q, potentially >1 | No width saturation; DC removal happens before amplitude clipping. |
| 2047 → 2048 | 2047/Q → −2048/Q | Signed wrap discontinuity; do not smooth it or substitute unsigned duty. |
| 4095 | −1/Q | Not a positive extreme in A. |

This whole table is **single-source (ares)** and deliberately records the
manual divergence. The ares output has no unique fixed “silence width”:
**any constant held width becomes zero after DC removal settles**. W=0 is
also zero immediately from a cold audio state. The half-period width is a
useful nominal silence stimulus, not the input zero point of A. For widths
in one signed region, audio changes scale as ΔW/Q, not 2ΔW/Q. For example,
a symmetric two-level waveform separated by ΔW has a nominal AC peak
ΔW/(2Q), before filter response/clipping. (A and D as above.)

## 2. Carrier removal, DC and host-rate conversion

A, P and M deliver sample levels at period consumption events (or retain a
DAC level until its next update); none feeds a reconstructed pin pulse
train to the audio stream. Adopt that abstraction, **consensus**. Exact
centering, scaling and interpolation are **not consensus** (see §6).
Filling a FIFO is not an output update: queued writes take effect when
consumed, including batches of three written at one timestamp.
(A `pwm.cpp:24–60`; P `pwm.c:94–110`; M `mega32x.cpp:794–837`.)

The adopted signal chain for each destination channel is:

1. Select the signed held sample and divide by Q (§1).
2. Apply DC removal at PWM rate, with transfer function
   `H(z)=(1−z⁻¹)/(1−0.999z⁻¹)`, initially zero history.
3. Clip that DC-removed value to [−1,+1]. Keep the **unclipped** DC-filter
   history; do not feed clipping back into it.
4. Apply the stream's anti-alias low-pass when triggered below.
5. Cubic-resample those values to the host rate; mix at that rate.

Steps 1–5 and their ordering are **single-source (ares)** (A `pwm.cpp:49–60`,
`dc-removal.hpp:16–24`, `stream.cpp:113–125`, `stream.hpp:53–62`). A constant
input step x from reset produces `x*0.999^n` before clipping. At about
22 kHz the DC pole corresponds to roughly 3.5 Hz, not a 20 Hz high-pass;
its physical frequency changes with the PWM rate. The numbers are an
emulator filter definition, not measured 32X component values.

The input rate is `Fp=F_SH2/Q`, with `F_SH2=3*F_MD_master/7`, using the
selected region's clock. For C=1047 use the actual F_SH2/1046, not rounded
22,000 Hz. Produce one stereo input frame per period, including held
values on underrun. Host sample times follow an accumulated fractional
Fp/Fhost phase, not a per-video-frame sample-count estimate. (A
`pwm.cpp:60–62,92–96`; `cubic.hpp:29–81`, **single-source (ares)**.)

A uses a four-sample cubic interpolant. Between the middle two samples,
its endpoint values are those samples and its endpoint derivatives are
respectively the difference of the following and preceding samples at each
endpoint (unit sample spacing, **no factor 1/2**). This specifies A's cubic
shape without copying its polynomial implementation; a generic Catmull–Rom
routine with half-sized tangents is not identical. Retain four history
samples and fractional phase across ordinary output blocks. A source-rate
change calls stream frequency setup, which resets interpolation history,
phase, output queue and anti-alias filters; DC history is retained. Resetting
these on every host callback would be incorrect. (A `cubic.hpp:29–81`,
`stream.cpp:6–31`, **single-source (ares)**.)

When `Fp≥2*Fhost`, A inserts a sixth-order Butterworth low-pass at
`min(25000 Hz, Fhost/2−2000 Hz)` before the cubic resampler. At a 48 kHz
host rate this is 22 kHz. It uses three second-order sections at Fp, with
Butterworth Q values approximately 0.517638, 0.707107, 1.931852. Below
that rate threshold A has **no stream anti-alias low-pass**. Adopt that
threshold and response as the reference; this is not an assertion that
cubic interpolation is an ideal band-limited converter at every rate ratio.
(A `stream.cpp:19–30`, **single-source (ares)**.)

A constant centre width therefore has no persistent ~22 kHz carrier to
alias into 48 kHz audio. Rectangular-pin integration on the 48 kHz grid
retains carrier energy and is not this contract. A filter added after such
integration is not an equivalent substitute. Period-varying audio can still
have resampling images; “no carrier” does not promise a brick-wall spectrum.
(Derived signal property of the adopted level-stream model.)

## 3. Analogue path and gain against Mega Drive sources

R4 §3.4 describes integration of pulses into an audio waveform; D discusses
charging the capacitors and gradual changes at sound start/end. TI item 20
specifies changing R71/R73 from 3 kΩ to 10 kΩ on target 2.0x to improve
PWM/FM balance, says production units are modified, and warns that combining
maximum levels can distort. These are **official**, not a calibrated transfer
function or a PWM/YM2612/PSG gain ratio.

**Adopt A's normalized stream scale, single-source (ares):** PWM has unity
stream gain following `S/Q → DC removal → clip ±1`. No additional 8192
pin-level multiplier or factor two for bipolar conversion is applied.
In a mixer whose normalized unit equals 32768 PCM units, one normalized
PWM unit is **32768 PCM units**. A within-region width swing of Q therefore
has approximately 32768 PCM units peak-to-peak, or ±16384 about its settled
mean; this is not an extra half-gain setting. Use a wide mix accumulator and
the existing final saturation after summing sources. Cubic interpolation
can overshoot the pre-resampler clip; do not silently add another PWM clamp.
(A `pwm.cpp:49–60`, `cubic.hpp:52–71`.)

For comparison in **the same ares stream domain**, YM2612 samples are divided
by 32768; PSG sums its four unipolar voice levels, divides by four, then
multiplies by 0.625. Thus the respective stream gains are PWM 1, YM2612
1/32768 per YM integer unit, PSG 0.625/4 per voice-level unit. These are
precise digital normalization rules, **not a statement that all chips have
equal acoustic maximum or RMS volume**. A applies first-order 20 Hz high-pass
and 2840 Hz low-pass to its YM2612 and PSG streams; **it does not apply those
filters to PWM**. (A `opn2.cpp:8–27`, `psg.cpp:1–31`, **single-source (ares)**.)

Implementing this PWM contract does not replace Tower of Power's separately
measured [MD source balance](../md/audio-mix-profiles.md). Convert PWM into
the same normalized host mixer domain; do not recalibrate PSG to ares's
0.625 as a side effect. A physical PWM-versus-current-MD-board gain remains
[U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md). The ares unity
PWM stream gain is the concrete default pending that measurement.

No named-hardware PWM frequency-response or PWM/FM/PSG amplitude sweep was
found in the inspected R4, PWM Driver, TI, repository census, desk 32X/audio
notes and baseline implementations. No 32X analogue cutoff/order is claimed
as `hw-measured`. Do not label A's generic resampling filter or YM/PSG
2840 Hz filter as the physical 32X reconstruction network. Board-specific
pole frequencies, output voltage/load and mix ratio remain **unknown** under
U-0007; they do not block implementing A.

## 4. Empty FIFO, reset and stopped operation

A nonempty FIFO advances once per active period. Empty reads retain the
last consumed sample independently on each side, so an underrun holds
**the input width**, not the previous host sample and not an audio mute.
DC removal/resampling continue; a held nonzero width decays toward silence
rather than producing a perpetual carrier. R4 p. 57 is **official** for
holding the width; A/P/M agree on holding an output level (**consensus**).
A's decay is **single-source (ares)**. FIFO depth remains three and a full
push drops the oldest queued sample (R4 pp. 25,57; A `m32x.hpp:149–162`).

At fresh power-on the controls, cycle, active samples and audio histories
are zero; both queues are empty. With outputs disabled the zero stream
stays silent. A's power routine clears active samples, queue contents,
latches and DC state and resets stream frequency/history. **Reset caveat:**
its FIFO `flush()` does not explicitly clear the separate last-read fallback.
A reused PWM object's warm reset can therefore expose that retained fallback
on a later empty read. Preserve that distinction for reference comparison;
R4's reset-width-zero statement does not establish this warm-reset effect.
(A `pwm.cpp:70–89`, `m32x.hpp:149–162`, **single-source (ares)**; hardware
confirmation tracked in U-0054.)

When both routes are off, or C=1, A stops FIFO consumption and period IRQ/DMA
work, but its audio producer still runs. Disabled routes feed zero before
DC removal, allowing a decay transient. C=1 uses Q=1 and can feed a routed
held sample into the continuing audio chain even though no new width is
consumed. Do not divide by zero, drain a stopped FIFO or force-reset the
filter each period. (A `pwm.cpp:13–60,92–96`, **single-source (ares)**.)

## 5. Mono/stereo routing and gain

Each destination selects its own FIFO (mode 1), opposite FIFO (mode 2), or
zero (mode 0). A treats prohibited mode 3 as zero. When either destination
is enabled in mode 1/2 both FIFOs advance. A mono-port write queues the
same 12-bit word into both FIFOs; it is not an instruction to sum them.
(A `io-internal.cpp:270–295`, `pwm.cpp:24–47`, **single-source (ares)**;
mono writes and draining the disabled side also R4 pp. 24–25, **official**.)

No 2× boost, −3 dB pan law or half-volume attenuation is applied for mono.
Identical stereo streams have the same per-channel amplitude as either
channel alone. A can select one FIFO for both destinations without gain
change, even though R4 prohibits that configuration. DC histories belong
to the two **destinations**, so rerouting can produce independent transients.
Host mono downmix is a separate presentation operation, not a PWM gain.
(A `pwm.cpp:37–60`, **single-source (ares)**.)

## 6. Divergences: do not blend these into the ares contract

| Source | Difference from A; disposition |
|---|---|
| R4 / development guidance | W−1 unsigned duty and W=0 positive extreme versus A's signed raw W with DC removal. Retain official register documentation, adopt A for audio, explicitly test W=0 and the 2047/2048 discontinuity. |
| PicoDrive | Decrements W modulo 4096 on enqueue, clamps the resulting count to P, scales with a fixed-point divisor P+1 and subtracts 32768. Its ordinary full-width swing is about twice A's. Maps its period buffer to host samples by fixed-point index selection, without A's cubic/DC chain. Adopt none of these differences (P cited above). |
| MAME | Writes raw words at consumption into a 12-bit R2R DAC abstraction with per-side route gain 0.4. No period-normalized signed S/Q and explicit PWM DC-removal chain in this device; therefore its DAC gain 0.4 is not interchangeable with A's normalization. Its routing callback is FIFO-to-destination, which also differs in prohibited configurations. Adopt A (M cited above). |
| Genesis Plus GX | No PWM code or advertised 32X branch found in inspected upstream. No reconstruction/gain evidence and no consensus vote. A similarly named frontend using PicoDrive would be P evidence, not an independent GX model. |
| Gens/GS II | No PWM implementation found in inspected source tree. No reconstruction/gain evidence; do not attribute older Gens/GS behaviour to it. |
| jgenesis | Clamps raw unsigned W to P and maps to [−1,+1], without R4's W−1. Offers cubic Hermite or windowed-sinc resampling and an optional MD low-pass on PWM. Its conversion includes a note questioning DC treatment. Adopt A, not this blend (J cited above). |

The rationale for choosing A is the owner's per-system 32X reference
selection, consistent with the clean-room baseline policy, not an invented
claim that every ares edge case has been measured on silicon.

## For the implementer

- **Formula:** one period frame per side, `x=sign_extend_12(W)/Q`,
  `Q=max(1,(C−1) mod 4096)`; no W−1 or width-to-cycle clipping in audio.
- **Filter/resample:** per-destination DC removal with pole 0.999 at Fp,
  clip ±1, conditional sixth-order stream LPF (§2), four-point ares-shaped
  cubic to 48 kHz. Never generate the pin carrier in the host audio path.
- **Gain:** unity normalized PWM stream; 32768 PCM units per normalized unit.
  Sum with current YM/PSG streams in a wide accumulator; final mix saturation.
- **Synthetic SH-2 tests:** C=1047, route 1/1, maintain W=524 past 20,000
  periods: pre-clip DC residual <10⁻⁸ and no persistent carrier line in the
  settled 48 kHz output (allow numeric noise). W=0 from fresh reset is silent
  immediately. Check constant-W settling for 1, 2047, 2048 and 4095 too.
- **Full-scale square:** C=1047, alternate W=1 and W=1047 in blocks of
  22 periods; input level difference is exactly 1 normalized unit. Compare
  amplitude/phase to the stated DC+cubic response (not ideal hard ±1 rails).
  Test signed 2047→2048 and short-Q clipping separately, including filter
  recovery with unclipped history. Tag these expectations `single-source (ares)`.
- **Underrun/routing/reset:** enqueue distinguishable widths, stop writes,
  verify held width and exponential decay; refill and check the next period.
  Mono writes must match separate equal L/R writes without a level boost;
  swap, disable and same-source routing must retain independent destination
  histories. Check C=0/1/2, source-rate reset of cubic history, no video-block
  phase drift, fresh power silence, and the warm-reset fallback caveat (§4).

## Tower of Power deterministic projection

The implementation uses Q40 signal/history values, exact `999/1000` DC
feedback, and Q48 coefficients for the three Butterworth sections. The
coefficient generator uses the bilinear low-pass equations and the three
specified Butterworth poles; it emits constants for every eligible integer
period in NTSC and PAL. No floating point, FMA, transcendental call or host
clock enters sample generation. Each coefficient is rounded within half a
Q48 unit. Division of signed fixed-point intermediates truncates toward zero.
DC feedback rounding contributes less than `1000 / 2^40` normalized units
in steady state; the source division adds less than one Q40 unit.

This is a numerical approximation to A, not bit equality with its binary64
DSP. The independent direct-form-I floating reference test
`top-audio::pwm::tests::square_signed_wrap_and_lowpass_match_reference_within_one_hundredth_pcm_unit`
requires less than **0.01 PCM unit before final PCM quantization** for its
NTSC/PAL square, signed-wrap and clip-recovery vectors at P=1,2,7,237,239,
240,1046,4095. This is the checked vector error bound, not a proof over all
possible infinite input streams. Final signed-16-bit conversion adds less
than one PCM unit of quantization. The constant-width test checks DC residual
below 10^-8 after 20,000 periods and exact zero for every sample of a settled
48 kHz second. The cubic uses the specified full-difference endpoint
slopes with a causal **two-source-period delay**, retained across output
blocks. Rate setup clears cubic/low-pass history and phase, preserving DC
history; ordinary FIFO underruns and buffer cuts do not clear anything.

The native reconstruction history is canonical machine state under
ADR-0005 §4. The adaptive 48 kHz-to-device-rate host converter remains outside
it. New `SERX` File version 14 carries the reconstruction history; v13
pin-integrator fields are decoded and discarded on migration, restarting
zeroed reconstruction history at the last canonical PCM grid edge while
preserving PWM registers, held widths, queues and timer/DREQ phase. A migrated
save can therefore have a short audio transient. Fresh power starts zeroed;
current-format save/load is sample-exact. The 32X behaviour epoch is 18.
MD, PBC, Mode 1, CD-DA and MegaSD source policies are unchanged.
