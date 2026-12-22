---
system: md
component: "MD VDP horizontal interrupt"
question: "Which internal-V lines reload the horizontal-interrupt counter from $0A?"
impact: medium
impact_note: "borders and the 0x1FF prefetch line"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0119 — Which lines reload the horizontal-interrupt counter

- System: `md`
- Component: MD VDP horizontal interrupt
- Impact: **medium** — which lines fire, including the borders and the prefetch line
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Blank lines reload register `$0A` into the horizontal-interrupt counter and do not decrement it and do not set pending. Which internal-V values count as blank? The three cores that agree on the effect do not use the same threshold. The borders and the `0x1FF` prefetch line are the disputed rows.

## Why it matters

`$0A` = 0 fires every decrementing line. A threshold that is off by the border lines adds or drops interrupts at the top and bottom of the picture, which is where raster splits are easiest to see and easiest to get wrong. The effect itself is no longer the unknown.

## What the references say

- **crates/top-vdp/src/lib.rs, horizontal interrupt** — ares reloads when its vblank flag is set. BlastEm reloads whenever the line state is not ACTIVE. Exodus reloads when the hint-advance V counter is greater than `vblankSetPoint`, and otherwise decrements or, at 0, reloads and sets pending. Confidence: the effect (reload, no decrement, no pending, so the next frame's first active lines obey `$0A`) is `consensus`. The boundary is `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md, V-11** — An earlier draft tagged the reload as `single-source` (ares). BlastEm reloads whenever state is not ACTIVE, and Exodus's next-HINT prediction restarts from the frame start after blank. The spec promoted the effect to `consensus` and left the threshold open.
- **crates/top-vdp/src/lib.rs, claim 33** — Same split: `consensus` for the effect, `unknown` for the boundary.

## How it could be settled

A self-measuring ROM that sweeps `$0A` and records which lines actually fire, against the HV counter, into save RAM. V28 and V30, both regions, and the vertical-border-open case (V30 then V28), which the spec says does *not* reload at the top of the frame (Kabuto) and is a separate specified exception. The threshold the ROM reports replaces all three core predicates.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, horizontal interrupt): reload on every line that is not an active picture line and is not the `0x1FF` prefetch line. That is a stated choice among the three predicates, not a measurement.
