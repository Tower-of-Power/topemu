---
system: sms
component: "YM2413 DAC mux"
question: "While the rhythm-enable byte is only partly filled, which code is on MO and RO, and what circuit sources the idle sign? The steady-state map is specified."
impact: medium
impact_note: "mode-change frames and idle slots"
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0480 — YM2413 pin map during a rhythm transition, and the idle sign

- System: `sms`
- Component: YM2413 (OPLL) DAC mux
- Impact: **medium** — steady-state samples and the shared pre-pedestal code are specified; a mode change and the idle-sign circuit are not
- Source keys: see *What the references say*.

## Question

While `$0E` bit 5 is only partly shifted into the rhythm-enable delay, which code is on MO and which is on RO? Separately: the idle driver emits a sign byte derived from the pre-pedestal code. Is that sign produced by the arithmetic shift in the die schedule, or by a different circuit on a YM2413?

## Why it matters

The steady-state map is no longer open. Melody MO carries the nine carriers. Rhythm MO carries channels 1–6. Rhythm RO's active producing slots are 0, 1, 2, 6, 7 and 13–17, five of them stored replays. A test that compares a clock-call's return against andete's column without subtracting the four-step pipeline will still look like a mismatch. The frames in which the delay word is neither empty nor full, and the provenance of the idle sign, are the remainder.

## What the references say

- [andete’s steady-state mux measurements](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md#L50-L82) — `hw-measured` on a YM2413. Melody columns 3, 4, 5 / 9, 10, 11 / 15, 16, 17 are the producing-operator coordinate. His rhythm row is melody-on-MO plus drums-on-RO together, not an RO-only map. The second copy stays identical if parameters change between the slots. He remeasured distinct +0 and −0.
- **YM2413 Application Manual §III-4** — `official`. Percussion is output twice because it would otherwise sit lower than melody.
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:828-886,955-1002`** — `single-source`. One shared pre-pedestal code feeds both drivers. A non-negative code is incremented. An idle YM2413 driver emits the sign of that same code. YM2413B and YMF281B emit 0. The five replay registers are written when the first copy is formed, whether or not rhythm is enabled. Once each returned pair is labeled with the operator that produced it, the rhythm-pin steps match andete's active set.

## How it could be settled

Clock a YM2413 from a known reset, enable rhythm on a known operator step, and capture MO and RO for the next two frames. Repeat with a negative-only waveform so the idle sign can be separated from the +1 pedestal.

## Current implementation choice

none yet (no SMS FM code). The spec's steady-state map is the producing-slot table, and the idle sign follows the shared code until a capture says otherwise. Compare both pins on transition rows against the provisional schedule at `single-source` confidence. The missing silicon capture leaves this question open. See the `comparison policy` (`crates/top-ym2413/src/lib.rs`).
