---
system: md
component: "MD VDP interrupts"
question: "Does a level-4 acknowledge clear a pending vertical interrupt?"
impact: medium
impact_note: "ares cites Fatal Rewind; no second source"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0103 — Does a level-4 acknowledge clear a pending vertical interrupt?

- System: `md`
- Component: MD VDP interrupts
- Impact: **medium** — ares cites Fatal Rewind as requiring it; no second source was read
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

If a horizontal interrupt and a vertical interrupt are both pending, does acknowledging the level-4 (horizontal) interrupt clear the vertical pending bit instead of the horizontal one?

## Why it matters

A handler that acknowledges horizontal and expects vertical to stay pending will drop a frame interrupt if the quirk is real, or will spin if an emulator invents the quirk and the software does not. One title is named. That is not a measurement.

## What the references say

- **crates/top-vdp/src/lib.rs, horizontal interrupt** — "if horizontal and vertical are both pending, ares clears the vertical pending bit on a level-4 acknowledge instead of the horizontal one. The comment names Fatal Rewind as the software that requires it." Confidence: `single-source`. Listed because one core's comment is not a measurement.
- **docs/research/reviews/spec-vdp-review-muse.md** — The review did not adopt or reject this comment. It is outside the findings that were re-checked against four cores (status-latch clear and blank-line reload were the interrupt-adjacent items, and both were settled the other way).

## How it could be settled

A self-measuring ROM: arrange one line where both pending bits are set, execute the level-4 acknowledge, and store which pending bit remained, against the HV counter, into save RAM. Run it on hardware. Fatal Rewind is a workload check after that, not the proof.

## Current implementation choice

The current choice is implemented in `crates/top-vdp/src/lib.rs` (`Level4Ack`). The Mega Drive selects it in `crates/top-md/src/board.rs` (`vdp_config`).

Spec interim (`crates/top-vdp/src/lib.rs`, acknowledge quirk): not adopted. A level-4 acknowledge clears the horizontal pending bit. Do not clear vertical pending on that acknowledge unless the ROM says so.
