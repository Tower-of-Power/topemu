---
system: md
component: "PSG live period compare and rate-3 phase"
question: "Which ASICs compare against the live period and clock rate-3 noise from Tone2's actual rising edge?"
impact: medium
impact_note: "sweep mid-cycle periods, noise reset phase and rate-3 selection"
---
# U-0132 — PSG live period compare and rate-3 phase

- System: `md`
- Component: PSG live period compare and rate-3 phase
- Impact: **medium**

## Question

Which ASICs compare against the live period and clock rate-3 noise from Tone2's actual rising edge?

## Why it matters

Mid-count period changes and transitions into rate 3 change the placement of tone and noise edges.

## What the references say

- Nuked-PSG@d15a168c67 `ympsg.c:109–186` uses a live compare and selects Tone2 polarity in rate 3. R42 measured this model's 8→4 and 8→12 half-cycles (`single-source` and die-derived).
- ares@1875ec6ec4 `ares/component/audio/sn76489/sn76489.cpp:22–35,52–68` uses reload-only timing and a separate noise phase. GPGX@2499cd3e3d `core/sound/psg.c:269–304,480–540` retains the scheduled tone edge and copies Tone2's next-edge timestamp to noise on rate-3 selection (`single-source` for each model).
- 3de-spec (2026-11-30): in Nuked-PSG@d15a168c67, the first visit step after a noise-control data clock samples the newly selected source. It shifts the LFSR once when that sample is high and the previous sample, taken from the old source, was low. The clear follows at the next visit step. Traced at 16 write phases in `t3-noise-write-phase`. Slips 14 and 15 of that sweep show no pre-clear shift. See [Write pipeline phase](../../crates/top-psg/src/lib.rs) (`single-source`).

## How it could be settled

Sweep writes across a long half-cycle in both directions. Record edge times from the earliest available chip output. Drive tone and noise at distinguishable levels, select/deselect rate 3 at known phase offsets, and compare shift/reset phase as well as frequency. Repeat across ASIC families.

## Current implementation choice

Use a live compare and sample the selected noise clock in the YM7101 reference
profile. The TPOT rate-3 trace in the [PSG manifest](../../corpus/oracles/psg.sha256)
shows a shift on both source changes before the noise-write clear, even when
Tone2 has no simultaneous rising edge (single-source model observation).
Does the mux transition itself clock noise on silicon, and on which revisions?
The reference model shifts on a sampled low-to-high transition of the mux.
