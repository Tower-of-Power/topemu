---
system: md
component: "Board audio path"
question: "What are the absolute output level, the expansion mix ratios and the unmeasured boards' filters (Model 1 VA0/VA4/VA5, Model 2 VA2)?"
impact: medium
impact_note: "the low-pass of the recorded boards is settled; see the output filter specification"
---
# U-0007 — Analog audio path per board: filters, mix ratios, output stages

- System: `md`
- Component: Board audio path
- Impact: **medium** — VISION requires selectable per-board audio; the low-pass of the recorded boards is settled
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For each board revision, what are the analog filter topology and cutoff, the PSG/FM (and Mega CD / 32X) mix ratios, and the headphone vs AV output differences?

## Why it matters

VISION requires every replicable sound-chip/board variant. Today there is no official frequency-response data for any board and community claims contradict each other, so any filter we shipped was a guess until the 2026-12-23 analysis below.

## What the references say

- **docs/research/docs-census.md, §12 and §9.2** — status `unknown` (no derived spec). Community claims conflict: 'MD2 is much more filtered' (Libretro forum) versus 'MD1 has the heavier filter' (Vogons); a 1st-order vs 2nd-order claim is `single-source` and contradicted elsewhere.
- **docs/research/docs-census.md, §9.2** — PSG/FM mix ratio 'not publicly known' officially; schematic-derived and emulator-tuned figures disagree (Exodus about -16 dB class estimates, Regen 1.00/1.55); status `unknown`. Early MD1 headphone preamp overdrive reported by ConsoleMods (`single-source`).
- **docs/research/test-rom-census.md, §2.3** — MDFourier published hardware recordings (2020-06-14 MD/Mega CD set) are the only downloadable real-hardware audio goldens (`hw-measured`).

- **MDFourier recordings, own analysis (2026-12-23)**, `hw-measured` for the recorded units: the [output filter specification](../../crates/top-audio/src/md/filter.rs) fits the FM and PSG low-pass of 16 boards.

## Settled on 2026-12-23

The [output filter specification](../../crates/top-audio/src/md/filter.rs) answers the low-pass part of the question for the boards that have a usable recording:

- Model 1 VA1, VA2, VA3, VA6 and VA6.5 have one first-order low-pass, 3.2 to 3.7 kHz, shared by FM and PSG.
- Model 2, Nomad, X'Eye and CDX add a second-order low-pass on FM only. Model 1 VA7 belongs to this group.
- So both community claims have a basis. PSG rolls off alike on most boards, Model 2 FM keeps more level up to about 5 kHz, and it falls much faster above that.

Still open here: Model 1 VA0, VA4 and VA5 and Model 2 VA2 (no usable recording), the FM/PSG balance of the Genesis 3 (its recordings are mono), differences between units, the absolute output level, and the output differences in [U-0134](U-0134-md-board-headphone-vs-av-gain.md). Separate entries hold the [LM324 level dependence](U-3830-md-lm324-output-stage-level-dependence.md), the [coupling corners](U-3831-md-output-coupling-high-pass.md) and the [expansion input response](U-3832-md-expansion-audio-response.md).

## How it could be settled

Document first: derive filter topology from service-manual schematics (docs-census §4, §11 item 4). Then hardware-lab measurement: MDFourier tone ROM per board, analysed against the published reference recordings; store nothing in save RAM (audio capture is the artefact). Emulator captures must use the published MDFourier tolerances, not bit-equality.

## Current implementation choice

The MD development profile now fits its midband PSG/FM level to the US
Model 1 VA3 headphone specimen. The 500 Hz and 1 kHz MDFourier pairs
independently give a 12-fold reduction in the former PSG gain. The third
pair and two other boards quantify the limits of this fit. The spec
records the stimulus, amplitudes, method and confidence.
[Baseline relative level](../../crates/top-audio/src/lib.rs).

Absolute output voltage, connector load and expansion gains remain open.
The broadband low-pass is specified but not implemented. The [stereo preset table](../specs/md/audio-mix-profiles.md)
lists the measured specimens. Model 1 VA0/4/5, Model 2 VA2 and Wondermega
lack an identified comparable stereo pair here. Genesis 3 recordings are
mono. Additional specimens, loaded versus unloaded outputs and a DAC test
are needed to distinguish revision effects from unit and connector variation. The
software reconstructs complete 24-slot FM pin frames and band-limits the PSG before
summing and saturating at 48 kHz.

The Aero Fighters 2 investigation
separates a digital multiplex-carrier alias from absolute output gain.
The reconstruction fixes the former without changing gain. The presets
measure relative FM/PSG fundamentals; they do not establish an absolute
DAC-to-PCM scale. Black-box emulator levels alone are not a calibrated
DAC-to-jack measurement.

With the 32X attached, the serial board integrates each enabled PWM
output pin over the 48 kHz grid step and adds it at ±8192 PCM units per
pin before the same saturation (a disabled pin adds zero). This gain is
a placeholder for the board's PWM/FM balance (TI item 20). Strict
inspection reports it on every PWM period.

## 32X reconstruction reference (2026-12-09)

The [PWM output contract](../../crates/top-audio/src/pwm.rs) selects ares
(single-source) for the next implementation: period-rate signed sample levels,
DC removal and cubic resampling, with unity normalized PWM stream gain
(32768 PCM units per normalized unit). This is an explicit emulator baseline,
not a measured PWM/FM ratio. It supersedes the provisional ±8192 rectangular
pin projection as the target; this docs-only change does not alter current code.
No 32X cutoff, physical output voltage or calibrated expansion mix ratio was
found in the inspected sources. Those board measurements remain open.

## Discrete MD source level (2026-12-10)

| Question | Adopted contract | Confidence |
|---|---|---|
| DAC versus one FM channel | Equal driven code gives equal excursion. DAC FF is +254 against a positive FM ceiling of +255. | `consensus`, [YM transfer and independent references](../../crates/top-opn2/src/lib.rs) (note 7) and [canonical level](../../crates/top-audio/src/lib.rs) |
| Passband gain into canonical 48 kHz signed PCM | Use BlastEm VA3's slope of 316/15 counts per channel step. The next MD projection scales the reference FM and PSG levels by 79/15 together. | `single-source (BlastEm)` for digital gain, [controlled check](../../crates/top-audio/src/lib.rs) (Aero Fighters 2) |
| Volts per code at a loaded jack, DC coupling, broadband response and clipping by revision | Open. Isolate FM, DAC and PSG on the same board, connector, load and fixed capture gain. Include midpoint, both polarities and a passband tone. | `unknown`, [board tests](../../crates/top-audio/src/lib.rs) |

New machines implement that reference scale with MACH v6; old Files retain
their selected raw-slot or complete-frame ×32 projection. The
[mixer acceptance tests](../specs/md/audio-mix-profiles.md#implementation-and-acceptance)
and validation cover the change. The 32X and Mega CD expansion inputs have
separate gains.
