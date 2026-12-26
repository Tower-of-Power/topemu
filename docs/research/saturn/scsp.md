<!-- SPDX-License-Identifier: MPL-2.0 -->
# Saturn SCSP tables and effect DSP (R-08)

At 44,100 output samples per second, the SCSP clocks 32 slots and runs
128 effect steps per sample (S p. 11, table 2.2). The envelope and LFO
schedules below use **output samples** as their unit, even when a slot
plays its source at another pitch.

## Evidence and notation

- **S** — Sega, [*Saturn SCSP User's Manual*](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf),
  ST-77-R2-052594 on the cover. Citations use printed pages (add 12 for
  the PDF). Claims attributed to S are **official**.
- **M** — [Mednafen 1.32.1](https://mednafen.github.io/releases/files/mednafen-1.32.1.tar.xz),
  `src/ss/scsp.inc`, interpreter path. M numbers below are source lines.
- **Y** — [Ymir at e12c8689](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core).
  File references below start at `libs/ymir-core/`. Headers are in
  `include/ymir/hw/scsp/` and C++ files in `src/ymir/hw/scsp/`.

Following [plan D1](plan.md), use **single-source (Mednafen)** for the
derived rules and examples unless Sega specifies them. Y provides a
cross-check. Independence of the two models is unverified, particularly
for the DSP arithmetic. No example below is a hardware measurement.
All signed divisions that discard bits round down. Bit ranges include
both ends. A suffix `h` denotes hexadecimal.

## Envelope

[U-4840](../../unknowns/U-4840-saturn-scsp-envelope-rates.md) tracks the
remaining attack and timing questions. S pp. 41–45 (figures 4.14–4.17)
specifies four five-bit rates, attenuation from 0 to 1023, the upper five
bits used for DL, attack hold and the loop link. S pp. 43 and 73 describe
KRS and pitch separately. They supply no per-sample increment table.

**Rate selection** (M 1006–1036, 1467–1491, Y `scsp_slot.hpp:25–38,658–665,821–879`).
Take the rate of the current segment. A programmed zero gives no steps
even with scaling. Otherwise add signed OCT (−8 to +7) to KRS and limit
that adjustment to 0…15. KRS = Fh forces the adjustment to zero. FNS
contributes nothing. Call the sum of rate and adjustment R. Y's six-bit
table index is twice R capped at 63, so the odd rows below 63 are
unreachable by that calculation.

A new attack starts at attenuation 640, except that R ≥ 32 starts at zero.
Changing to R ≥ 32 during attack suppresses further steps in M, even if
the level is still nonzero. Y has a separate unsigned clamp for the
attack threshold. For AR = 17, KRS = 0, OCT = −1 that check turns −1
into 255 before limiting it to 15. Y therefore starts at zero where M
starts at 640. Use M's signed adjustment for both decisions.

**Deriving the schedule** (M 152–153, 1006–1065, 1415–1416, 1472–1491,
1677). Let n count output samples from zero across key events. A binary
counter increment changes all bits up to and including the lowest set bit
of the new count. For nonzero n let z be the number of trailing zeros in n.
The slow rates select that bit or a pair of adjacent positions. Let g be
the decay increment, zero on samples without a step.

- For 1 ≤ R < 24 put k = floor((24 − R) / 2). An even R gives g = 1
  when z = k. An odd R gives g = 1 when z = k + 1 or k + 2. Neither
  fires at n = 0. For example, rate 22 fires at 2 and 6 modulo 8,
  rate 23 at 2, 4 and 6. Reducing either rate by two doubles every
  interval.
- From R = 24 up, only even n fire, including zero. Each pair of rates
  doubles the base increment, starting at 1 for 24 and stopping at 8
  for 30 and above. For 25, 27 and 29 double that base again on n
  divisible by four. Thus rate 27 gives 4, 2, 4, 2 on successive
  even samples. Y's reachable rows give the same increments at a given
  counter value (Y `scsp_slot.hpp:750–849`). Y passes its sample count
  plus one (`scsp.cpp:1326–1327`), so compare counter phases explicitly.

On a step, decay and release add g up to 1023. Attack subtracts
`ceil((attenuation + 1) × g / 16)` down to zero. For example, g = 1
takes 640 to 599. The segment decision uses the level **before** the
step. Decay 1 ends when its upper five bits equal DL. Attack ends at
zero or, with LPSLNK set, on the loop condition instead. EGHOLD presents
zero attenuation while the attack runs (M 1036–1065, 1631–1638).

## Low-frequency oscillator

[U-4841](../../unknowns/U-4841-saturn-scsp-lfo-steps.md) covers phase
and noise. S pp. 76–79, figure 4.52 and tables 4.21–4.24 give the reset
control, nominal Hz, waveform sketches, and depths in dB and cents.
Pitch and amplitude share the periodic oscillator. Noise is exempt from
frequency control and reset.

**Recovering the divider** (M 1138–1149, Y `scsp_slot.hpp:590–592,647–648,672–680`).
A cycle has 256 phase positions. The fast end of table 4.21 gives
172.3, 86.1, 57.4 and 43.1 Hz in descending frequency. Dividing
44,100 by 256 and each frequency gives approximately 1, 2, 3 and
4 samples per position. In the preceding group the counts become
6, 8, 10 and 12 in the same order. The spacing doubles and the first
count follows the same rule as the rest once four is added to each
count. For LFOF = 4q + r with 0 ≤ r < 4 this gives

`samples per position = (8 − r) × 2^(7 − q) − 4`.

Multiply by 256 for the period. At 00h that is 261,120 samples
(0.16889 Hz), at 13h it is 9,216 (4.78516 Hz), at 1Fh it is 256
(172.265625 Hz). All 32 frequencies round to the printed precision.
The slow end alone is ambiguous. For example, both 1,019 and 1,020
samples per position round to 0.17 Hz. M's divider and Y's counts
select 1,020.

**Phase and depth** (M 1072–1149, 1615–1638, Y `scsp.cpp:1144–1185,1288–1336`).
For phase p = 0…255, the following constructions use the two half
cycles or four quarters of the sketches on S p. 78. They give the
models' even-valued endpoints before depth scaling.

- Sawtooth uses p rounded down to even. Amplitude reads it unsigned,
  pitch as a signed byte, so pitch jumps from +126 to −128 at p = 128.
- Square holds 0 then 254 for amplitude and +126 then −128 for pitch,
  half a cycle each.
- Amplitude triangle is twice the distance to the nearer end of
  0…255. Pitch triangle is that same triangle advanced 64 positions
  modulo 256, then reduced by 128. It starts at zero, peaks at +126
  at 63 and 64 and reaches −128 at 191 and 192.

Sensitivity zero disables that output. Otherwise divide by
`2^(7 − sensitivity)` and round down. Amplitude adds attenuation.
For documented FNS, multiply the scaled pitch by
`floor((1024 + FNS) / 16)` and divide by 64, rounding down again.
Add this to the pitch mantissa before octave scaling (M 451–454,
1128–1135, 1615). Table 4.24 gives nominal effects, not integer gains.

M samples pitch before advancing the oscillator and amplitude after.
LFORE pins phase to zero at the advance while the divider keeps running.
M starts with one sample left and loads the current frequency on expiry.
Y starts with zero elapsed and compares against the current interval
each sample. A live frequency write can therefore move the next edge
in Y while M finishes its old interval (M 113–125, 460–465, 1138–1149,
1615–1625, Y `scsp_slot.cpp:45–47,79–80`, `scsp_slot.hpp:396–399,672–680`).

M seeds a shared 17-bit noise register with 1. Each slot shifts it
right once between pitch and amplitude, inserting the XOR of old bits
0 and 5 at bit 16. Use the low byte rounded down to even, signed for
pitch. Y also uses those taps but inverts bit 7 for noise pitch
(M 152, 1091–1093, 1123–1125, 1622–1625, Y `scsp.cpp:93,1105,1177,1321`).

## FM displacement

[U-4842](../../unknowns/U-4842-saturn-scsp-fm-rounding.md) tracks two
rounding decisions. S pp. 46, 54 and 66–68 (tables 4.15 and 4.17,
figures 4.29 and 4.40–4.41) describe the two signed stack inputs,
their average and the return into range. Use the numeric rows of
table 4.17. At 1,024 samples per cycle, π means 512 samples at MDL
9, despite the adjacent prose naming Ah. Levels 0…4 give zero.
Each higher level doubles the excursion from 32 at 5 to 32,768 at Fh.

**Derivation** (M 1573–1613, Y `scsp.cpp:1204–1227,1240–1257,1279`).
Write Sₓ for the full signed sum of the two 16-bit inputs and m for
MDL ≥ 5. The average is Sₓ / 2 and full scale is 32,768. Applying the
table's excursion of 2^m samples and retaining five fractional bits
gives `floor(Sₓ × 2^(m − 11))` units of 1/32 sample. M adds twice
that integer to the six-bit interpolation fraction. The low six bits
give the interpolation weight. Interpret the integer part **after**
the carry as signed 11-bit, wrapping over −1,024…+1,023. The second
fetch uses the next slot's fraction for its own carry. M flags the
slot 31 to 0 reverse-loop boundary as uncertain (1568–1573).

Y clears the low bit of the sum before scaling and narrows the signed
offset before adding the carry. Two probes separate these operations.

- X = 1, Y = 0, m = 15, zero fraction gives +1/2 sample in M and
  zero in Y. For a sum of −1 the predictions are −1/2 and −1.
- To isolate the carry, use X = 4094, Y = 0, m = 14 and fraction 32/64.
  The displacement is 1023.5. M wraps to −1024 and Y advances to
  +1024. Distinct guard samples on the two sides expose the difference.

## Effect DSP

[U-4843](../../unknowns/U-4843-saturn-scsp-dsp-format.md) covers the
remaining bus and delay-memory questions. S pp. 11, 31–33, 103 and
106–107 give the storage layout, signal widths and ring sizes. Figure
5.1 names controls but does not assign their instruction bit positions.

### Program and work memories

Offsets are bytes from the SCSP register base. From S figures 4.5–4.7
and §5.2, COEF starts at 700h (64 words, bits 15…3), MADRS at 780h
(32 word addresses), MPRO at 800h (128 steps of eight bytes each).
The four successive words of a step run from bits 63…48 down to 15…0.
Table 2.2 says 60 program bits and figure 5.1 labels MPRO as 54 bits.
The two decoders below account for 60 of the 64 bus bits. They leave
63, 44, 15 and 7 unused. The diagram alone cannot settle that discrepancy.

S figure 4.7 shows a four-byte stride for each of the following R/W
arrays. The first word holds the low part right-justified. The second
holds the remaining 16 bits. For example, a TEMP value of ABCDEFh
reads as 00EFh then ABCDh in M and Y.

| Array | Base | Count | First word | Second word |
| --- | --- | ---: | --- | --- |
| TEMP | C00h | 128 | 7…0 | 23…8 |
| MEMS | E00h | 32 | 7…0 | 23…8 |
| MIXS | E80h | 16 | 3…0 | 19…4 |

Both models accept CPU accesses by index while processing, ignore
writes to unused bits and return zeros there. Their bus handlers do not
establish contention timing. M warns about continuous TEMP writes.
EFREG at EC0h holds 16 output words. S p. 107 excludes CPU access to
EXTS at EE0h–EE3h. M allows reads only, while Y allows both reads
and writes (M 800–943, 1221, Y `scsp.hpp:438–469,600–651`).
For MIXS, M runs the DSP before clearing
the sums and collecting new sends. Y alternates two banks and exposes
the DSP read bank to CPU accesses (M 1452–1455, 1662–1663,
Y `scsp_dsp.hpp:60–68,174–182`, `scsp.hpp:456–463,630–641`).

### Step fields and arithmetic

The map uses the control widths from S figure 5.1 and the bit positions
agreed by M 1191–1259 and Y `scsp_dsp_instr.hpp:7–45`. Bit numbers
refer to the full 64-bit step. Grouping by bus word gives 15 + 15 +
16 + 14 active bits.

| Word | Controls from high to low |
| --- | --- |
| 0 | 62…56 TEMP read offset, 55 TEMP write enable, 54…48 TEMP write offset |
| 1 | 47 X select, 46…45 Y select, 43…38 input address, 37 MEMS write enable, 36…32 MEMS destination |
| 2 | 31 table addressing, 30 RAM write, 29 RAM read, 28 EFREG write, 27…24 EFREG destination, 23 address latch, 22 fraction latch, 21…20 shift mode, 19 Y latch, 18 negate B, 17 zero B, 16 B select |
| 3 | 14…9 coefficient index, 8 NOFL, 6…2 MADRS index, 1 add address latch, 0 add one |

**Operands** (M 1257–1295, 1320–1336, Y `scsp_dsp.hpp:60–88,105–119`).
TEMP offsets include the descending sample counter modulo 128. Input
addresses 00h…1Fh select MEMS, 20h…2Fh select MIXS expanded by four
low zeros and 30h…31h select EXTS expanded by eight. Both models retain
the previous input for 32h…3Fh. X selects TEMP or input, signed 24-bit.
Y codes 0…3 select the fraction latch, COEF, saved Y bits 23…11 or
zero followed by saved Y bits 15…4. The Y latch takes the input for
later steps. Interpret the multiplier's Y operand as signed 13-bit.

B selects TEMP or the previous accumulator. Negation applies to B
alone and zero overrides both choices. The new accumulator is
`floor(X × Y / 4096) + B` reduced modulo 2^26. This has two guard
bits beyond the 24-bit data path. For example, X = −1, Y = 1 and
B = 0 produce −1. Saturation happens at the shifter.

**Output** (M 1299–1316, 1339–1348, 1396–1401,
Y `scsp_dsp.hpp:90–103,121–129,162–168`). The shifter consumes the
**previous** signed 26-bit accumulator. Modes 0 and 1 saturate to
−8,388,608…8,388,607. Modes 2 and 3 keep the low 24 bits. Modes 1
and 2 double before that reduction. Thus an accumulator of 400000h
gives 7FFFFFh in mode 1 and 800000h in mode 2. TEMP receives all 24
bits and EFREG the top 16 when enabled.

Mode 3 latches the low 12 output bits as fraction and the high 12 as
address when requested. The multiplier zero-extends that fraction to
13 bits, so FFFh means +4095. Other modes take fraction bits 23…11 from
the output and sign-extend input bits 23…16 to a 12-bit address.
The current multiply and memory address use the old latches.

### Delay memory

**Address and latency** (S p. 103, table 4.41 and p. 107, M 179–180,
1345–1406, Y `scsp_dsp.hpp:127–168,174–182`). Add the optional signed
12-bit address and optional one to MADRS in word units. Table mode
keeps the low 16 bits. Ring mode adds the descending sample counter
and wraps at `8192 × 2^RBL` words. The counter starts at zero in M
and decrements once per pass modulo the ring length. Add the base
of `4096 × RBP` words and keep 19 address bits. M processes a request
from step t at t + 1. A read can first be written to MEMS at t + 2,
after that step's input selection. Simultaneous requests and MEMS
writes without a corresponding read remain uncertain (M 40–44,
1261–1267).

**Conversion** (M 1158–1189, 1351–1355, 1384–1392,
Y `scsp_dsp.hpp:21–48,131–135,153–160`). NOFL set transfers the
upper 16 bits and restores eight zero low bits on read. Otherwise
the word carries sign s at bit 15, exponent e at 14…11 and payload
at 10…0. It compresses repeated sign bits of a two's-complement
sample. No rounding bias is added.

- To encode, count consecutive copies of the sign immediately below
  bit 23, stopping at 12. This count is e. For e below 12 the next
  bit must differ from the sign, so it need not be stored. Keep the
  eleven bits below that transition. At e = 12 keep bits 10…0 directly.
- To decode e = 0…11, form a signed 13-bit number from s, its
  complement and the eleven payload bits, then multiply by
  `2^(11 − e)`. For e = 12…15 sign-extend the eleven payload bits
  **with s as the separate sign bit**, giving a signed 12-bit value.
  Thus 13…15 alias 12 on read and never arise on write.

For example, zero packs to 6000h and −1 to E7FFh. The most negative
sample (800000h) packs to 8000h. The largest positive sample has
exponent zero and an all-ones payload, so 7FFFFFh packs to 07FFh
and reads back as 7FF800h. These are predictions for SCSP-13.
