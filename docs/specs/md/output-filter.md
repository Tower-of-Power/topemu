<!-- SPDX-License-Identifier: MPL-2.0 -->
> This page is temporary. It moves into the module header of `crates/top-audio/src/md.rs` with the implementation (issue #133), and this file is deleted then.

# Spec — md/output filter: the analogue low-pass of each console model

Behaviour spec written under the two-stage clean-room pipeline
([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)).

- System / chip: `md`, board output stage, for `top-audio`
- Status: the arithmetic, the coefficient table and the saved-state type are implemented in `crates/top-audio/src/md/filter.rs`, whose module header now carries this specification. The Mega Drive clock block saves the filter state (`MACH` revision 8, native Files 9) and the audio front end runs it on kept samples when a board is selected. Nothing selects a board yet: the session option, and the adjusted PSG percentages of this page's "State and compatibility" section are still to do, so every machine starts in bypass. The filter is saved but stays outside the state hash (decided 2026-12-23).
- Scope: FM and PSG between the chips and the console's audio jack. [Mix presets](audio-mix-profiles.md) hold the levels. [U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md) holds what is still open.
- Provenance: the author read the audio source of BlastEm, Genesis Plus GX and ares, so another agent implements this stage.

## Result in brief

1. On Model 1 VA1, VA2, VA3, VA6 and VA6.5, FM and PSG pass one first-order low-pass at 3.2 to 3.7 kHz.
2. Model 1 VA7, every measured Model 2, the Nomad, the X'Eye and the CDX add a second-order low-pass on FM only.
3. Filter at the existing 48 kHz grid, with integer coefficients and integer history. The default board (Model 1 VA3) gets one pole at 3240 Hz.
4. Audio from the Mega CD and 32X joins after this filter.
5. The history is machine state. It must not depend on host volumes, mutes or whether anyone listens. Section [State](#state-and-compatibility) says how.

## Behaviour

### Signal path

```text
FM left  ──► FM prefilter ──► shared filter ──► × FM %  ──┐
FM right ──► FM prefilter ──► shared filter ──► × FM %  ──┤
PSG mono ───────────────────► shared filter ──► × PSG % ──┼─► sum ─► saturate ─► 48 kHz PCM
Mega CD, 32X, cartridge audio (unfiltered here) ──────────┘
```

"Shared" means that both sources see the same response. Whether a board does it with one circuit or two is not known, and it makes no difference to a linear filter.

- First-order section: `H(s) = 1 / (1 + s/w)`, `w = 2π·f`.
- Second-order section: `H(s) = 1 / (1 + s/(Q·w) + (s/w)²)`.

### Filter of each preset

All values are nominal corners rounded to 10 Hz. The fit columns give the rms error in dB of the best-fit curve against the recording. "Same as shared" means that FM shows no further filter.

| Preset | Shared filter | FM prefilter | PSG % with filter | PSG fit | FM fit | Confidence |
|---|---|---|---:|---:|---:|---|
| model1_va3 (default) | 1st, 3240 Hz | same as shared | 100 | 0.06 | 0.28 (absolute) | `hw-measured`, two units |
| model1_va1 | 1st, 3700 Hz | same as shared | 99 | 0.05 | 0.08 | `hw-measured`, one unit |
| model1_va2 | 1st, 3630 Hz | same as shared | 91 | 0.05 | 0.20 | `hw-measured`, one unit |
| model1_va6_jp | 1st, 3230 Hz | same as shared | 94 | 0.06 | 0.04 | `hw-measured`, one unit |
| model1_va6_us | 1st, 3410 Hz | same as shared | 99 | 0.06 | 0.05 | `hw-measured`, one unit |
| model1_va65 | 1st, 3230 Hz | same as shared | 95 | 0.05 | 0.05 | `hw-measured`, one unit |
| model1_va7 | 1st, 3130 Hz | 2nd, 4690 Hz, Q 0.84 | 94 | 0.52 | 0.53 | `single-source`, noisy recording |
| model2_va0 | 1st, 3700 Hz | 2nd, 4920 Hz, Q 1.18 | 81 | 0.06 | 0.26 | `single-source`, linear part only |
| model2_va1 | 1st, 3750 Hz | 2nd, 5120 Hz, Q 1.18 | 82 | 0.06 | 0.26 | `single-source`, linear part only |
| model2_va18 | 1st, 3740 Hz | 2nd, 5140 Hz, Q 1.18 | 90 | 0.06 | 0.26 | `single-source`, linear part only |
| model2_va23 | 1st, 3440 Hz | 2nd, 7400 Hz, Q 1.11 | 71 | 0.07 | 0.24 up to 10 kHz | `hw-measured`, one unit |
| model2_va3 | 1st, 3630 Hz | 2nd, 6900 Hz, Q 1.06 | 80 | 0.05 | 0.15 | `hw-measured`, one unit |
| model2_va4 | 1st, 3920 Hz | 2nd, 6440 Hz, Q 1.01 | 93 | 0.10 | 0.15 | `hw-measured`, one unit |
| nomad | 1st, 3850 Hz | 2nd, 6400 Hz, Q 1.06 | 83 | 0.05 | 0.13 | `hw-measured`, one unit |
| xeye | 2nd, 9400 Hz, Q 0.86 | 2nd, 5550 Hz, Q 1.01 | 80 | 0.12 | 0.19 | `hw-measured`, one unit |
| cdx | 2nd, 17200 Hz, Q 0.48 | 2nd, 6280 Hz, Q 1.12 | 60 | 0.04 | 0.18 | `hw-measured`, one unit |

- **Units differ.** Two VA3 units gave 3247 and 3226 Hz. The Japanese and US VA6 differ by 5 %, about as much as two revisions do. A corner describes the recorded unit.
- **PSG %.** The FM prefilter lifts 1 kHz by about 0.1 to 0.25 dB. The existing percentages were measured at the jack near 1 kHz, so the last column multiplies them by the prefilter gain at 1010 Hz to keep the measured balance. With the filter bypassed the current percentages stay in force.
- **LM324 boards** (VA7, Model 2 VA0, VA1 and VA1.8). Their treble loss grows with level, so no linear filter fits them over the whole range. For the three Model 2 boards the table holds the linear part: PSG up to 5 kHz and FM fundamentals up to 6 kHz. The rest is [U-3830](../../unknowns/U-3830-md-lm324-output-stage-level-dependence.md).
- **Not presets today.** Two Genesis 3 units (VA1 and VA2, mono) fit a second-order shared filter near 9.1 kHz with Q 1.0 and 1.2, and a first-order FM filter near 7 to 8 kHz (0.7 to 0.8 dB rms). A Genesis 3 preset is outside this spec, because its level balance is not measured ([U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md)).
- **VA3 mono AV jack.** It fits a pole at 3020 Hz and a second near 59 kHz. A connector choice is outside this spec ([U-0134](../../unknowns/U-0134-md-board-headphone-vs-av-gain.md)).
- **High-pass.** None, as in BlastEm. The recordings show coupling corners mostly between 6 and 24 Hz, but they include the recording interface ([U-3831](../../unknowns/U-3831-md-output-coupling-high-pass.md)).
- **Custom preset.** It keeps the filter of the preset it was started from.
- **No recording** exists for Model 1 VA0, VA4 and VA5 or Model 2 VA2. They have no preset. If one is added first, use the VA3 filter for Model 1 and the VA3 row of Model 2 for VA2, marked `unknown`.

### How the values were measured

The input is the MDFourier recording set of 14 June 2020 [1], 48 kHz, 16-bit stereo, left channel. Its [published generator](https://github.com/ArtemioUrbina/240pTestSuite/blob/5f55ddaa9daafef48aded7b09dd98102657bc44b/240psuite/Genesis/240p/mdfourier.c) gives the schedule. Counting NTSC fields from the first sync pulse, FM starts at field 40 (96 notes of 20 fields) and PSG at field 1960 (40 tones of 20 fields, requested at 500 Hz steps). Amplitudes come from a Hann window, zero-padded to 32768 points.

- **PSG.** A square wave has a fixed fundamental level at any pitch, and its harmonic `k` is `1/k` of it. So the fundamentals of 40 tones and their odd harmonics give the response of the PSG path directly, with no model of another chip. The two agree within 0.1 dB on the boards with one pole, which shows that those boards are linear.
- **FM, absolute.** One patch plays at eight octaves, so its fundamental level is constant apart from the envelope. VA3 fundamentals from 250 Hz to 10 kHz, with the chip's 53.267 kHz sample hold removed, fit one pole at 3150 to 3190 Hz (0.28 to 0.36 dB rms). The PSG pole of the same recording is 3236 Hz. The other fitted Model 1 boards agree within 4 %.
- **FM, other boards.** Divide each board's harmonics by those of the VA3 recording, which cancels the patch, then multiply by the VA3 pole. Take the median per sixth of an octave and fit the prefilter with the shared filter held at the PSG result.

The FM values therefore rest on the VA3 pole. An error there moves every FM prefilter slightly.

**Component check.** An equal-resistor Sallen-Key low-pass has `Q = ½·√(C1/C2)`. The nominal capacitors in the [board mixer header](../../../crates/top-audio/src/lib.rs) are 5.6 nF and 1.0 nF for Model 2 VA0/VA1, which gives Q 1.18; the free fit gave 1.19 to 1.22. For Model 2 VA3 they are 5.6 nF and 1.2 nF, which gives Q 1.08; the free fit gave 1.06. The corners then imply 13.3 kΩ and 8.9 kΩ. The topology and the resistors are inferred, not read from a schematic, so this supports the fit but is not a second measurement.

## Arithmetic

### Where it runs

Run it once per 48 kHz grid sample, after the FM and PSG base conversion of `MdMixer::sample_projected_base` and before the percentages. The canonical grid is the same on every host, and both sources already exist there as integers. Filtering at 53.267 kHz (FM) and 223.7 kHz (PSG) would need two coefficient sets per region and more work per second. The difference is below the error table at the end of this section.

### Section

Every section, first or second order, uses the same recurrence. `x` and `y` are signed 64-bit values in PCM counts with 16 fraction bits. Coefficients have 24 fraction bits.

```text
acc  = b0·x[n] + b1·x[n-1] − a1·y[n-1] − a2·y[n-2]
y[n] = (acc + 2^23) >> 24          (arithmetic shift)
```

- Input: the base value of the source, an integer count after today's truncation, shifted left by 16.
- Output of the last section: `(y + 2^15) >> 16`. Then apply the percentage with today's truncation, add the expansion inputs and saturate once.
- `b0 + b1 = 2^24 + a1 + a2` holds exactly, so constant input comes out unchanged. The settled DAC levels of the [mix spec](audio-mix-profiles.md#implementation-and-acceptance) (−5034, 316, 505, 547, 5856) do not move.
- Range: with FM at its limits (±32737) and random full-scale switching, the sum of the term magnitudes stayed below 2^57 for every preset, so `i64` does not overflow.

### Coefficients

Compute them offline, commit the integers and keep the formula beside them, as the PSG low-pass table does. The runtime uses no floating point. With `Fs = 48000`:

- First order at `f`: `p = exp(−2πf/Fs)`, `a1 = −p`, `a2 = 0`. Choose `b0` and `b1` so that DC gain is 1 and the magnitude equals the analogue one at 12 kHz.
- Second order at `f`, `Q`: `θ = 2πf/Fs`, `d = 1/(2Q)`. `a2 = exp(−2dθ)`. `a1 = −2·exp(−dθ)·cos(θ·√(1−d²))`, with `cosh` and `√(d²−1)` when `d > 1`. Choose `b0` and `b1` so that DC gain is 1 and the magnitude at `f` equals `Q`.
- Both choices have a closed form. Let `S = 1 + a1 + a2`, `φ` the matching frequency in radians per sample, `M` the wanted magnitude and `D = |1 + a1·e^(−iφ) + a2·e^(−2iφ)|²`. Then `K = (S² − M²·D) / (4·sin²(φ/2))`, `b0 = (S + √(S² − 4K)) / 2` and `b1 = S − b0`.
- Round `b0`, `a1` and `a2` to the nearest integer after scaling by 2^24. Derive `b1` from the exact DC identity.

| Preset | Shared `b0, b1, a1, a2` | FM prefilter `b0, b1, a1, a2` |
|---|---|---|
| model1_va3 | 5190780, 608288, −10978148, 0 | — |
| model1_va1 | 5767038, 673558, −10336620, 0 | — |
| model1_va2 | 5681520, 663927, −10431769, 0 | — |
| model1_va6_jp | 5177871, 606817, −10992528, 0 | — |
| model1_va6_us | 5407709, 632957, −10736550, 0 | — |
| model1_va65 | 5177871, 606817, −10992528, 0 | — |
| model1_va7 | 5047873, 591977, −11137366, 0 | 3418545, 929565, −20507274, 8078168 |
| model2_va0 | 5767038, 673558, −10336620, 0 | 4060872, 1119972, −21316868, 9720496 |
| model2_va1 | 5827656, 680372, −10269188, 0 | 4339016, 1199535, −20745873, 9507208 |
| model2_va18 | 5815564, 679013, −10282639, 0 | 4367084, 1207587, −20688683, 9486138 |
| model2_va23 | 5445502, 637244, −10694470, 0 | 7562181, 2153386, −14071785, 7010136 |
| model2_va3 | 5681520, 663927, −10431769, 0 | 6716855, 1892320, −15323953, 7155912 |
| model2_va4 | 6030886, 703138, −10043192, 0 | 5958966, 1663395, −16436627, 7281772 |
| nomad | 5947737, 693839, −10135640, 0 | 6000118, 1678780, −16709999, 7611681 |
| xeye | 9294246, 2644955, −8849886, 4011871 | 4735361, 1308176, −18905743, 8172064 |
| cdx | 10650864, 2346701, −3933690, 154039 | 5932152, 1661790, −17236305, 8053031 |

Error of the digital filter against the analogue formula: a one-pole preset is within 0.13 dB up to 15 kHz and 0.74 dB too bright at 20 kHz. A cascade is within 0.32 dB up to 15 kHz and 2.0 dB at 20 kHz, where FM is already more than 25 dB down.

The FM path keeps its existing projection droop (0.51 dB frame hold plus about 0.63 dB interval average at 10 kHz, per [ADR-0005 §4](../../adr/0005-presentation-enhancement-integrity.md)). The hold belongs to the measured response as well; the interval average does not and stays uncompensated.

## State and compatibility

The points below are the parts that differ from the existing volume presets.

### Selection

- Add a filter field to each preset row: `bypass` or the two sections above. The interface is a small enum, one value per preset, plus `Bypass = 0`. Two presets with equal coefficients still keep their own value.
- Add one host option next to the mix preset: "Board filter", on or off, on by default. Off means `Bypass`.
- Bypass must run today's code path, giving today's bytes.
- The filter is **host-side output shaping**, not machine state that a comparison binds (decision of 2026-12-23, [ADR-0005 amendment](../../adr/0005-presentation-enhancement-integrity.md)). The selected value and the history go in the saved state, so that a load continues the sound. They stay out of the state hash, the movie header and the netplay handshake: nothing in the machine reads them, and two players may listen through different boards. The volume percentages stay host controls.
- Changing the filter during play is a host event at a grid sample. It clears a `seeded` flag. The next sample sets all history to its own input, scaled, so no click or slow settling appears. Power-on uses the same rule.

### History that does not depend on the host

An IIR filter remembers its input. Three host choices can reach that memory. The state hash reads the whole filter as the unseeded bypass, so none of them makes two correct machines hash differently. The rules below are about sound and cost:

1. **Volumes.** Filter FM and PSG separately and apply percentages afterwards. That is why the shared section runs on three signals (FM left, FM right, PSG) and not on the two mixed ones.
2. **Mutes.** The saved history only ever holds the unmuted sources. While any channel mute is active it is unseeded, and a second history outside the saved state filters the audible sum. The first sample after the mute changes or after a load seeds the history that it uses.
3. **Discarded audio.** A run that discards audio pays nothing: `advance_before` skips the PSG projection and the filter, and leaves the history unseeded. The next kept sample seeds it.

### What moves

| Item | Change |
|---|---|
| `MACH` chunk | New layout in the next free version (8 on 2026-12-23, since 7 is taken): the filter value, the `seeded` flag and 13 `i64` values. FM needs 5 per side (prefilter input, two prefilter outputs, two shared outputs), PSG needs 3. Append the row to `schemas/md.lock`. |
| Older Files | `MACH` up to v7 load as `Bypass`, unseeded. They continue with the sound they were saved with, and the session may then apply the user's preset as an event. |
| Families | Every composition that stores the Mega Drive timing block changes its saved bytes: Mega Drive, 32X, Mega CD, 32X CD, Mega LD and the Power Base Converter. |
| Identity tests | The Mega Drive family rows of `standalone_ids`, and `file_replay` fixtures that name `MACH` 6. |
| PCM goldens | Every Mega Drive family PCM digest taken with the default preset. Tests that check levels should select `Bypass`, so their expected numbers stay valid. |
| CPU and video behaviour | None. No behaviour epoch of a chip changes. |
| Movies and netplay | A recording made before the change replays as `Bypass`. |

## Cost

Estimated by counting operations, not measured:

| Preset group | Work per 48 kHz sample | Host instructions per sample | Per second |
|---|---|---:|---:|
| Bypass | one predictable branch | 2 | 0.1 million |
| Model 1, one pole | 3 first-order sections | about 60 | 3 million |
| Model 2 and Nomad | 3 first-order and 2 second-order | about 100 | 5 million |
| X'Eye, CDX | 5 second-order | about 110 | 5 million |

For scale, the PSG low-pass already does 126 multiplications for each sample while a tone plays. Runs that discard audio skip both that low-pass and this filter.

## Claims, citations and confidence

| # | Claim | Citation | Confidence |
|---|-------|----------|------------|
| 1 | Corner, Q and fit error of each preset | MDFourier recordings of 14 June 2020 [1], own analysis above. File per preset in the [mix table](audio-mix-profiles.md) | per row above |
| 2 | FM and PSG share one pole on Model 1 VA1, VA2, VA3, VA6 and VA6.5 | same | `hw-measured` |
| 3 | Model 2 VA1.8 raises FM by about 3 dB between 2 and 8 kHz against VA3 and lowers it by 6 dB above 10 kHz | MDFourier report [2], §5.6 | `hw-measured` |
| 4 | The CDX PSG lacks the Model 1 low-pass, and its FM rolls off near 9 kHz | MDFourier report [2], §5.9 | `hw-measured` |
| 5 | Expansion audio does not pass the FM/PSG pole | recordings [1], console jack against Mega CD RCA; see [U-3832](../../unknowns/U-3832-md-expansion-audio-response.md) | `hw-measured` ratio, `single-source` conclusion |
| 6 | BlastEm applies one first-order low-pass to each source at its native rate, 3390 Hz for every model by default, configurable, with no high-pass | ref: blastem@2b2a182f4522:render_audio.c:245-260,341-346; genesis.c:35; default.cfg:370 [3] | `single-source (BlastEm)` |
| 7 | Genesis Plus GX applies an optional first-order low-pass to the finished mix at the output rate. Its default strength keeps 60 % of the previous sample, which is about 3.9 kHz at 48 kHz. The option is off unless selected | ref: Genesis-Plus-GX@2499cd3e3d:core/system.c:249-285; libretro/libretro.c:1045-1046,1816-1834 [4] | `single-source` |
| 8 | ares applies a 20 Hz first-order high-pass and a 2840 Hz first-order low-pass to FM and PSG separately, for every model | ref: ares@b80f67d38312:ares/md/opn2/opn2.cpp:14-15; ares/md/vdp/psg.cpp:7-8 [5] | `single-source` |
| 9 | "Model 1 is first order, Model 2 is second order" | [Libretro forum thread](https://forums.libretro.com/t/genesis-plus-gx-where-is-the-audio-lowpass-filter/12169) | `single-source`; claims 1 and 2 support it for FM, except VA7 |

## Divergences

- **BlastEm, 3390 Hz, against 3240 Hz measured on VA3.** The difference is at most 0.4 dB. Hardware measurement outranks an emulator, so the preset uses 3240 Hz. BlastEm's structure (first order, FM and PSG alike, no high-pass) matches the Model 1 recordings.
- **ares, 2840 Hz.** Lower than the headphone or line corner of every fitted Model 1.
- **One filter for all models.** All three emulators do this. It is wrong for Model 2 FM: VA3 of Model 2 is 2.3 dB brighter than a VA3 Model 1 at 5 kHz and 4 dB darker at 10 kHz.
- **Filtering the finished mix** (Genesis Plus GX) contradicts claim 5.

## Open questions

- Level-dependent treble on LM324 boards → [U-3830](../../unknowns/U-3830-md-lm324-output-stage-level-dependence.md)
- Coupling corners → [U-3831](../../unknowns/U-3831-md-output-coupling-high-pass.md)
- Mega CD and 32X input response → [U-3832](../../unknowns/U-3832-md-expansion-audio-response.md)
- Boards without a recording, unit spread, absolute level → [U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md)

## Test expectations

Every test uses synthetic input.

1. **Coefficients.** A test-only floating-point calculation reproduces each table row from the named corner and Q, and checks the DC identity.
2. **Response.** Feed sines through each preset. Gains relative to a 20 Hz tone must match these within 0.1 dB. Confidence inherits from the preset row.

   | Preset, source | 1 kHz | 5 kHz | 10 kHz | 15 kHz |
   |---|---:|---:|---:|---:|
   | model1_va3, FM and PSG | −0.40 | −5.31 | −10.25 | −13.39 |
   | model2_va1, FM | −0.09 | −2.82 | −19.38 | −30.04 |
   | model2_va3, FM | −0.22 | −3.05 | −14.24 | −24.86 |
   | model2_va3, PSG | −0.32 | −4.64 | −9.37 | −12.45 |
   | xeye, FM | +0.17 | +1.27 | −11.03 | −24.06 |

3. **DC.** After full-scale noise, each constant −5034, 316, 505, 547 and 5856 returns exactly, with no remaining movement.
4. **Bypass.** PCM bytes equal those of the current mixer for the same input.
5. **State.** Split a run that keeps its audio at arbitrary points and through save and load, on NTSC and PAL, with the default preset and with one cascade. PCM and state bytes must be equal.
6. **Host independence.** State hashes are equal with different volumes, with mutes toggled, with audio consumed or discarded, and with different boards selected. Saved bytes may differ in the filter fields only.
7. **Migration.** A File of each older `MACH` version loads as `Bypass` and keeps its PCM.

## References

1. Artemio Urbina and contributors, [MDFourier Genesis and Sega CD recordings, 14 June 2020](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip).
2. Artemio Urbina, [MDFourier report](https://junkerhq.net/MDFourier/files/mdfourier.pdf), edition of 11 December 2026.
3. Michael Pavone, [BlastEm at 2b2a182f4522](https://www.retrodev.com/repos/blastem/file/2b2a182f4522/render_audio.c).
4. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0).
5. ares authors, [ares at b80f67d38312](https://github.com/ares-emulator/ares/tree/b80f67d38312648d197762121c3a27b02c0887db).
