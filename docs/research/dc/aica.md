<!-- SPDX-License-Identifier: MPL-2.0 -->
# Dreamcast AICA sound and ARM7DI interface (R-04)

One frame here means one pair of output samples at 44,100 Hz. The comparison
target is the console with effects enabled, using the interpreters where a
reference has several engines. [Plan D1 and D10](plan.md#decisions) put
Flycast first where Sega leaves a gap. A discrepancy with the current
[chip](../../../crates/top-aica/src/lib.rs) describes a test to make before
changing the model. This research changes no sound or timing.

## Evidence

- **S** — Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999.
  `official` refers to the [earlier manual check](README.md) and the sections
  recorded in the linked module headers. This pass compares those tables
  with the sources below. It includes no console measurements.
- **TopEmu** — [state at 4abcb504e3c5947b8471f7bdd821aad1915a5374](https://github.com/Tower-of-Power/topemu/tree/4abcb504e3c5947b8471f7bdd821aad1915a5374/crates).
  The tables checked are `top-aica/src/slot.rs:2-35`,
  `top-aica/src/common.rs:2-49` and `top-aica/src/dsp.rs:2-72`.
  The board runs the ARM in `top-dc/src/sound.rs:151-185,249-259`.
- **F** — [Flycast at 6c97987589022eb883dcdc02c02ed69f1c44d247](https://github.com/flyinghead/flycast/tree/6c97987589022eb883dcdc02c02ed69f1c44d247/core/hw).
  Paths start at `core/hw/`. **Voice** means `aica/sgc_if.cpp`.
- **M** — [MAME at 7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src).
  Paths start at `src/`. **Sound** means `devices/sound/aica.cpp`.
- **W** — [WashingtonDC at 3ec558bef53215c4bf346fff4b564b7f75e0618e](https://github.com/washingtondc-emu/washingtondc/tree/3ec558bef53215c4bf346fff4b564b7f75e0618e/src/libwashdc/hw/aica).
  Paths start at `src/libwashdc/hw/aica/`.
- **K** — [KallistiOS at bc311e9a9c470a6c61df24e86e1465867d629c6d](https://github.com/KallistiOS/KallistiOS/tree/bc311e9a9c470a6c61df24e86e1465867d629c6d/kernel/arch/dreamcast/sound/arm).
  Paths start at `kernel/arch/dreamcast/sound/arm/`. Driver accesses show
  what software expects.

`single-source (F)` identifies a comparison rule, including where another
model disagrees. **Voice** cites Highly Theoretical for filter and pitch
work (lines 17–18). The DSP interpreters share author credits (F
`aica/dsp_interp.cpp:1-10`, M `devices/sound/aicadsp.cpp:1-5`). Treat matching
details there as one lead. `unknown` identifies the remaining hardware
question. Register offsets and bit patterns are hexadecimal. Sample counts,
rates and arithmetic constants are decimal unless marked otherwise.

## Register audit

The [slot](../../../crates/top-aica/src/slot.rs) and
[common](../../../crates/top-aica/src/common.rs) tables give the individual
fields (S §8.4.5, `official`, except the two bypass bits). Each slot has a
128-byte stride. Register words occupy the low half of successive four-byte
locations. The audit found no displacement of a documented field in either
table. Access rights and side effects need separate evidence.

| Offsets | Result of the comparison | Evidence |
| --- | --- | --- |
| Slot `00–0C` | Address in bytes, loop points in samples. Format 0/1 selects signed PCM16/PCM8, 2/3 selects ADPCM/stream. Bit 10 of `00` selects noise in place of sample data (U-5257). Bit 15 consumes all 64 key bits together and clears itself. A set key starts a released voice. Repeating it on a playing voice leaves the attack alone. | F Voice:240-269,743-789,937-952,1079-1096, M Sound:55-65,559-585 (`consensus` for retrigger) |
| Slot `10–24` | Rate, link, pitch, LFO and both sends agree. Pitch uses bits 9–0 and 14–11 of `18`. Bit 10 contributes to neither field. | F Voice:271-320, M Sound:67-92, K `aica.c:148-156` |
| Slot `28–44` | Five 13-bit levels and four five-bit rates agree. At `28`, bit 5 bypasses the filter (`consensus`, K writes `24` with Q=4). Bit 6 bypasses **total level, amplitude envelope and amplitude LFO** together, leaving sends and pan in force (`single-source (F)`). The slot table's “envelope bypass” understates this. | F Voice:325-379,663-684,890-930, M Sound:97-107, K `aica.c:157-160` |
| `2800–2814` | Master, ring, MIDI, slot selection, level and position fields agree. `280C` bit 14 selects the filter monitor. Reading `2810` clears the loop flag. F clears it on a word or high-byte read, lacks filter readback and reports `1FFF` above amplitude `3BF`. Its position cap near loop end is a compatibility measure. | S §8.4.5, F `aica/aica.h:26-68`, Voice:1485-1539, M Sound:119-136, K `aica.c:242-249` |
| `2880–288C` | Inhibit mask, split memory address, register address, clear, direction, length and start agree. Bit 15 of `288C` selects transfer **to** wave RAM. A transfer uses four bytes per count and raises source 4 on completion. | F `aica/aica.h:75-99`, `aica/aica.cpp:111-160`. The duration is unknown (U-5259). |
| `2890–28BC`, `2C00`, `2D00–2D04` | Timer widths, interrupt banks, reset and video bits agree. Only three bits of the request number and bit 0 of the acknowledgement participate in interrupt service. | F `aica/aica.h:8-24,101-212`, `arm7/arm_mem.cpp:46-81`, K `crt0.s:34-45,83-102` |

## ARM clock and address decode

**Clock budget** (`official` for the audio block, `single-source (F)` for the
ARM). S §4.2.2 distinguishes the 33.8688 MHz input, 22.5792 MHz audio block,
67.7376 MHz wave RAM and 25 MHz host interface. One frame spans 768 input
periods. F gives the ARM 512 cycles per frame (22.5792 MHz), runs it before
the sample and carries instruction overrun forward. M gives it 64 cycles
(2.8224 MHz) on the assumption of one grant in eight. These are execution
budgets. Neither measures the core divider, memory waits or FIQ latency.
[U-5250](../../unknowns/U-5250-dc-aica-arm-clock.md) keeps these separate.
F `core/build.h:118-122` (repository root), `arm7/arm7.h:102-104`,
`arm7/arm7.cpp:59-89`, `arm7/arm7_rec.cpp:737-745`, M `mame/sega/dccons.cpp:400,426-429`.

**Reset and mapping** (S §§4.2.2–4.2.3, `official`). The SH-4 sees registers
at `00700000`, its separate RTC at `00710000` and wave RAM at `00800000`.
Writing one to `2C00` bit 0 holds the ARM. Release starts little-endian
ARMv3 execution at zero in supervisor mode with IRQ and FIQ masked
([ARM7DI](../../../crates/top-arm/src/arm7di.rs), ARM DDI 0027D §3.5).
On this bus zero is wave RAM and `00800000` is the register base.
Follow ARM for both masks. F starts with only FIQ masked
(`single-source (F)`, `arm7/arm7.cpp:236-249,285-321`).
For the mapping and reset control see F `aica/aica_if.cpp:111-178`,
`arm7/arm7.cpp:345-351` and
M `mame/sega/dccons.cpp:157-162,195-205`.

**Aliases** (`single-source (F)`). Decode the low 24 address bits. The low
8 MiB repeat the fitted 2 MiB. The high 8 MiB repeat the 32 KiB register
window. ARM word accesses there transfer the low 16 bits. Byte stores can
independently program adjacent slot fields, e.g. pan and level. M maps only
the two physical windows and returns ones in holes. TopEmu currently leaves
a zero-reading hole above the first register window in each 16 MiB. The
32-bit processor configuration excludes a 26-bit address exception. Board
straps and external abort signalling remain [U-5251](../../unknowns/U-5251-dc-aica-arm-aborts.md).
F `core/emulator.cpp:465-471,510` (repository root), `arm7/arm_mem.h:11-45`,
`arm7/arm_mem.cpp:46-81`, `aica/aica_mem.cpp:100-125`, K `aica.c:152-160`,
M `mame/sega/dccons.cpp:195-200`.

## Interrupt service

1. **Generate.** Each 8-bit timer A/B/C counts up every `2^p` frames,
   where *p* is its three-bit prescale. Overflow sets source 6/7/8 in both
   banks. The remaining sources are external input (0), MIDI in (3), internal
   DMA end (4), software (5), MIDI out (9) and one frame (10). F counts
   timers and sets bit 10 before synthesis, then updates the lines. A new
   divider restarts that timer's phase in F. A count-only write preserves it.
   S §8.4.5 (`official` sources and divisors), F `aica/aica.h:270-299,352-399`,
   `aica/aica.cpp:96-109,208-222` (`single-source (F)` phase, U-5255).
2. **Route.** Each bank has enable, pending and write-one-to-clear words,
   starting at `289C` for ARM and `28B4` for SH-4. Writing a one to pending
   bit 5 posts a software request in that bank. The SH-4 sees Holly's AICA
   external line while any enabled source is pending. Clearing one bank
   leaves the other intact. S §8.4.5 (`official`), F `aica/aica.cpp:64-81,164-206`.
3. **Latch.** F picks the lowest numbered enabled pending source. Its bit
   in `28A8`, `28AC`, `28B0` gives the level from least to most significant,
   with sources 7–10 sharing bit 7. A request can carry level zero. It stays
   latched through changes in pending bits. TopEmu currently chooses the
   greatest programmed level and suppresses zero. Priority and zero are
   `single-source (F)`, [U-5253](../../unknowns/U-5253-dc-aica-register-access-details.md).
   F `aica/aica.cpp:20-62`, `arm7/arm_mem.cpp:18-44`.
4. **Service.** FIQ enters at `1C`. Read `2D00` bits 2–0, service the source,
   clear its pending bit at `28A4`, then write one to `2D04` bit 0. This last
   action releases the latch. A still-active source can immediately request
   service again. K programs timer A for level 2, reloads it and clears
   bit 6 before acknowledgement. F `arm7/arm7.cpp:323-333,353-356`,
   `arm7/arm_mem.cpp:18-81`, K `aica.c:21-29,47-49`, `crt0.s:26-45,64-102`
   (`consensus` for FIQ and service sequence, `single-source (F)` for reassertion).

## Slot timing and Yamaha ADPCM

**Sample order** (`single-source (F)`, Voice:608-614,645-699,743-770,826-838,1148-1208).
Use the current pair of samples and fraction for interpolation, filter the
result, then form the direct and DSP sends. Advance the amplitude envelope.
If still playing, advance the filter envelope, source position and oscillator
in that order. The nominal stride is `(1 + FNS/1024) × 2^octave`, with signed
four-bit octave (S §8.1.1.4, `official`). F drops bits below 1/1024 sample
before modulation and again after the pitch multiply. For fraction 0–1023
it floors **each** weighted contribution separately. Two identical samples
of +1 at half phase give 0. M uses 12 fractional bits and shifts the sum
once (Sound:35,349-357,1172-1174). This matters even without looping.

**Decoder** (S §8.1.1.2 and table 8-1, `official` for coding, factors and
width bounds). A byte supplies its low nibble first. Start with predictor 0
and width 127. Bit 3 gives the sign, the other three bits the magnitude
index *m*. Both updates use the incoming width *w*.

- The absolute change is the integer part of `w × (2m + 1) / 8`, limited
  to 32767 **before** applying the sign. Add to the predictor, saturate to
  −32768…32767 and retain that output as the next predictor.
- Multiply *w* by the factor for *m*, discard the fraction, then restrict
  to 127…24576. In units of 1/256 the numerator is 230 for 0–3, then
  307, 409, 512 and 614 for 4 through 7.
- Decode every crossed nibble even when pitch skips audible samples.
  Looking ahead for interpolation must leave the committed state unchanged.

F Voice:97-106,438-455,1041-1057,1098-1145,1200-1206 and M
Sound:369-395,1151-1167 agree on both limits and truncation. W
`adpcm.h:40-65` uses the same width law but lacks the two predictor-path
limits there. Use `single-source (F)` for that disputed clipping rule.
Two synthetic checks distinguish the operations. Byte `80` from reset gives
+15 then 0, with width 127 throughout. With predictor −20000 and width
24576, code 7 gives +12767. Limiting only the final sum gives +26080.
[U-5252](../../unknowns/U-5252-dc-aica-envelope-filter-adpcm.md) tracks the
remaining arithmetic checks.

**Loop seam** (`single-source (F)`, Voice:798-805,1071-1074,1110-1136,1151-1206).
For start below end, treat end as exclusive. In format 3 round it up to a
multiple of four samples first. At the boundary preserve fractional phase
and continue at the start, or stop if looping is disabled. The interpolator
can still see the start as the neighbour of the last sample with looping
disabled. Format 2 restores the predictor and width from **before** the
first start nibble, including for lookahead across the seam. Format 3
carries both forward. For start greater than end F waits until start and
stops even with looping enabled. M agrees on stream alignment and the
distinction between formats (Sound:1093-1099,1159-1165,1193-1218).
W `aica.c:1727-1766` passes the end before resetting the decoder. Sega's
example with matching endpoints cannot distinguish the two seam samples
(S §8.1.1.1). See [U-5254](../../unknowns/U-5254-dc-aica-loop-ends-and-interpolation.md).

## Envelopes

**Rates** (S §§8.1.1.3, 8.4.5, tables 8-5 and 8-14, `official`, see
[envelope](../../../crates/top-aica/src/envelope.rs)). Double the five-bit
stage rate. Unless key scaling is 15, add twice the sum of scaling and
signed octave plus bit 9 of FNS. Limit the result to 0–63. Rates 0 and 1
hold level. Attack at 62 or 63 takes no time. At rate 32 the nominal attack
is 47 ms, full decay 690 ms and filter sweep 2760 ms. F floors the
scaling-plus-octave term at zero before adding the pitch bit. M counts the
octave only once. For rate field 4, scaling 0, octave −2 and FNS 0, the
three indices are 4, 8 and 6 respectively (F Voice:63-76,807-824,
M Sound:109-117,275-298). Use the documented rule for the model.

**Amplitude** (`single-source (F)`, Voice:473-486,722-779,1162-1169,1262-1307,
1357-1383,1444-1453). The monitor counts attenuation upward. Key on starts
at `280`, equivalent to M's complementary level `17F` (Sound:283-315).
F retains 16 fractional bits. Its attack is exponential in attenuation,
where M adds a constant to its level. For a finite nominal attack of *N*
frames the ideal remaining fraction per frame is `640^(-1/N)`. F rounds
the reciprocal of the lost fraction to 16 fractional bits. The decrement
in raw units is the integer quotient of raw attenuation by this rounded
divisor, plus one raw unit. Reaching integer level zero fixes the level at
zero. Normally that begins decay 1. With loop link, reaching the loop start
during address advance triggers decay 1 even if attack is incomplete.
An earlier arrival at full volume waits there.

Decay and release add a constant raw increment, the nearest integer to
`(2^26 − 1) / N` for the corresponding full decay time in frames. After
a decay 1 step the transition threshold is 32 times the five-bit decay
level, inclusive. Decay 2 at `3FF` enters release. Key off sends both
envelopes to release from their current levels. Release at `3FF` stops
the voice. The fractional representation describes F's timing model.
The silicon step pattern is unknown (U-5252).

## Filter

**Cutoff motion** (S §§8.1.1, 8.4.5, `official` targets and times,
F Voice:488-505,730-740,912-931,1309-1355,1444-1453, `single-source (F)`
for stepping). Start at level 0 with cleared history. Move toward levels
1, 2 and 3 in attack and the two decays, then toward 4 on release.
Travel either way and stop exactly at the target. F changes from attack
or decay 1 on an update that **starts** at its target. Decay 2 holds
there. F reuses the amplitude decay increment with 16 fractional bits,
so a full sweep takes about eight decay times. Use Sega's four for the
model. F skips filtering and cutoff motion when bypassed or when Q is 4
and all five levels are at least `1FF8`. M Sound:97-107 names the fields
without a filter model.

**Response** (`single-source (F)`, Voice:108-117,617-653,912-930). A way to
describe the two-pole response is by its correction to linear extrapolation.
Every slot scales the signed interpolated sample by 16 to give a 20-bit
input *x*. A bypassed filter passes *x* unchanged to the mixer, preserving
its sign and scale. For an active filter let *p* and *r* be the last two
signed 20-bit outputs, newest first. In units of one output
step, before rounding, the response is

> 2p − r − A(x + p) − D(p − r) + carry.

The negative input term matters for cancellation against an unfiltered
slot. For integer cutoff *c*, let *e* be its upper four bits and *m* be
512 plus its low nine bits. Coefficients have 30 fractional bits.

- The numerator of *A* is the floor of
  `m × 2^(2e) × floor((m − 1)/8) / 2^17`.
- The numerator of *D* starts at `m × 2^(e+5)`. The resonance adjustment
  is that base times a signed proportion, truncated toward zero. At Q=4
  the proportion is zero. Below 4 it rises by 1/8 per step toward Q=0.
  Above 4 it falls by 1/16 per step to Q=12, then 1/32 to Q=20 and
  1/64 thereafter.
- Floor the response and carry the discarded positive fraction into the
  next frame. Drop incoming carry at exponent zero. Limit the integer
  output to signed 20 bits before feeding it back.

These coefficients specify the reference response for impulse comparisons.
The chip's pole locations, rounding and saturation still need a capture
(U-5252).

## Low-frequency oscillator

S §8.1.1.5 tables 8-8 and 8-9 give wave types and nominal depths
(`official`). F Voice:78-82,507-554,743-770,840-883,1210-1260,1455-1460
gives the following phase convention and arithmetic (`single-source (F)`).

- One 256-position phase feeds independently selected pitch and amplitude
  waves. For rate *n*, the dwell in frames is
  `(8 − (n mod 4)) × 2^(7 − floor(n/4)) − 4`. Rates 0 and 31 give
  1020 and 1. In F a reset write restarts phase. Key on alone does not.
  The manual check in [lfo](../../../crates/top-aica/src/lfo.rs) instead
  calls for holding at zero while reset is asserted.
- Wave 0 rises from 0 to 255. Wave 1 gives 0 then 255 for equal halves.
  Wave 2 rises in twos to 254, repeats the peak and descends in twos.
  Wave 3 is noise. A synthetic phase mapping in F and random table in
  M Sound:1597-1649 do not identify a hardware noise generator.
- **Amplitude.** Use Sega's nominal depths for the model. Depth 0 disables
  modulation. Depth 7 spans 24 dB and each lower nonzero depth halves the
  span (S tables 8-8 and 8-9, `official`). The current model scales wave
  value *v* at nonzero depth *d* to `floor(v × 2^(d−7))` steps of 6/64 dB
  ([lfo.rs](../../../crates/top-aica/src/lfo.rs), lines 25–29 and 87–101).
  F instead adds `floor(v × 2^(d−8))` **total-level** steps of 0.375 dB
  (Voice:670-683,864,1233,1440-1441). At *v* = 255 and *d* = 7 this gives
  127 steps, or 47.625 dB, about twice the documented depth.
- **Pitch.** F uses the same wave shapes centred on 128. At depth zero
  the multiplier is unity. Depths
  1–7 roughly double from 3.61 to 231 cents. For depth limit *b* in cents,
  the pitch ratio is `2^(b × (v−128) / 153600)`, rounded down to a multiple
  of 1/1024. M starts the pitch saw at neutral and its square high
  (Sound:1604-1640,1652-1676). Phase, noise and the pitch curve remain
  [U-5257](../../unknowns/U-5257-dc-aica-noise-and-oscillator-phase.md).

## Mixer and effects

**Routing** (S §8.1.1 and tables 8-10 to 8-12, `official` controls,
F Voice:133-147,645-719,890-910,1437-1442,1552-1589,1605-1633,
M Sound:91-95,1240-1301). Each frame starts with empty direct sums and
16 empty DSP input sums. Each slot feeds stereo and one unpanned DSP bus.
The DSP runs on those sums. Return controls at `2000–2044` use bits 11–8
for level and 4–0 for pan. The first 16 serve the effects, the last two
the disc left and right channels. F supplies the current disc pair to
the DSP before execution. M updates external inputs after execution.
Sega's mono setting ignores pan as in M. F instead averages the two
panned sums before master gain.

**Precision** (`single-source (F)`, same ranges). In steps of 0.375 dB,
add total level, integer amplitude attenuation divided by four with
remainder discarded, and F's amplitude wave contribution above. Add the send's
loss separately for each destination. Level 0 mutes, levels 1–15 lose
eight steps per code below 15. Pan adds eight steps per low-nibble count
on the left if bit 4 is clear, right if set. Count 15 mutes that side.
An attenuation *a* selects the integer part of `32768 × 2^(−a/16)`,
with silence at 255 or above. Multiply the 20-bit filter output or bypass
value once per route. Discard 19 low product bits for direct output and 15
for DSP input. At unity gain a bypassed sample of +1 contributes +1 to
the direct sum and +16 to the DSP bus. Signed shifts round
toward negative infinity. Returns instead apply level and pan as separate
15-fractional-bit gains. Apply master gain on the wide sum, drop two more
bits for 18-bit DAC mode when presenting 16-bit audio, then saturate to
signed 16 bits. Hardware precision and overload behaviour remain
[U-5256](../../unknowns/U-5256-dc-aica-mixer-precision.md).

## DSP steps

**Encoding.** The [DSP register and step tables](../../../crates/top-aica/src/dsp.rs)
agree with F `aica/aica.h:223-265` and `aica/dsp.cpp:67-96` throughout.
Step *s* occupies four low halfwords from `3400 + 16s`. The words select
work registers, operands and memory capture, operations and destinations,
then memory format and address. The last word's bits 14–9 select one of
64 offsets. M `devices/sound/aicadsp.cpp:95-130` ignores bit 14. Use six
bits as required by the table size. S §§8.1.1.8 and 8.4.5 are `official`
for fields and sizes, `single-source (F)` for placement.

**Data dependencies** (F `aica/dsp_interp.cpp:22-150,200-218`,
M `devices/sound/aicadsp.cpp:80-88,160-273,310-323`, `single-source (F)`
for ordering). A program has 128 steps per frame. The following dependencies
distinguish a program from 128 independent multiply-adds.

1. Input indices `00–1F` read 24-bit memory registers, `20–2F` select
   20-bit mix buses scaled by 16 and `30–31` select signed disc inputs
   scaled by 256. In F a simultaneous write to the selected memory register
   leaves this step reading the old value. M forwards the arriving value.
2. X selects work or input. Y selects fraction, this step's signed 13-bit
   coefficient, the previous Y latch's high 13 bits or its bits 15–4
   interpreted unsigned. Floor the signed product divided by 4096 and
   add zero, work or the previous accumulator, optionally negating the
   addend. Read work before writing it. A Y latch loads the current input
   for later steps.
3. The shifter sees the **previous** sum. Modes 0–3 scale by 1, 2, 2, 1
   respectively. The first two saturate to signed 24 bits. M wraps the
   others to 24 bits, F retains wider intermediates. The result feeds
   work, memory writes and effect output. Mode 3 takes the fraction from
   its bottom 12 bits and the address from its top 12. Otherwise use the
   high 13 result bits and high input byte (S table 8-20, `official`).
   F replaces the effect with the result shifted down eight bits. M clears
   effects each frame and adds repeated writes.

**Delay memory** (S §8.1.1.8, `official` odd steps, F `aica/aica_mem.cpp:84-93`,
`aica/dsp_interp.cpp:27-38,84-88,152-217`, `single-source (F)` timing).
Only odd steps, numbered from zero, access RAM. Combine the selected word
offset with an optional low 12 bits of latched address and optional one.
Table mode wraps at 65536 words. Ring mode adds the once-per-frame
down-counter and wraps at `8192 × 2^length_code` words.
The counter also rotates work indices modulo 128. Double the word index
and add the ring base in units of 2048 bytes. Simultaneous read and write
read the old word. A read at step 1 can be stored at step 3. F clears the
interpreter's pending reads and arithmetic latches at frame entry, so
step 127 to step 1 of the next frame needs a separate test.

**Formats** (F `aica/dsp.cpp:24-65`, M `devices/sound/aicadsp.cpp:11-54,275-307`,
`single-source` for packed data). Linear mode transfers the high 16 bits
of a 24-bit sample, restoring eight zero low bits on read. M honours
this selector. F's interpreter always packs. For packed data bit 15 is
the sign, bits 14–11 count redundant sign bits below the sign, capped
at 12, and bits 10–0 hold the fraction. For counts 0–11 omit the first
bit different from the sign and keep the following 11 bits. For 12 keep
the low 11 bits directly. On expansion counts 12–15 all use the small
value form, sign-extending the fraction from the separate sign bit.
[U-5258](../../unknowns/U-5258-dc-aica-dsp-program-encoding.md) records
the differences that a two-write or frame-boundary program can expose.
