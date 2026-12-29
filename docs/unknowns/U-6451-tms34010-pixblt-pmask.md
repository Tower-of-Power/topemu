---
system: arcade
component: "TMS34010 PIXBLT / PMASK"
question: "What is the exact ST.PB interrupt-resume granularity and PMASK interaction with arithmetic PPOP modes (ADDS, SUBS, MAX, MIN)?"
impact: medium
impact_note: "mid-blit interrupt latency and plane-masked arithmetic blits"
filed_from: "[TMS34010 specification](../../crates/top-tms34010/src/lib.rs) ([README](../research/midway-mk/README.md#9-initial-unknowns-list-u-6450u-6489))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6451 — TMS34010 PIXBLT interrupt granularity and arithmetic PMASK interaction

- **Question** — At what exact pixel/word boundary does `PIXBLT`/`FILL`/`LINE` sample interrupts to set `ST.PB`, and how does `PMASK` interact with carry/saturation/comparison inside arithmetic `PPOP` modes (`ADD`, `ADDS`, `SUB`, `SUBS`, `MAX`, `MIN`)?
- **Why it matters** — Games that interrupt long `PIXBLT` transfers on `DPYINT` or `INT1` observe updated `B`-file registers inside the ISR and resume on `RETI`; plane-masked arithmetic pixel ops depend on whether `PMASK` gates only the final writeback or also the arithmetic operand width.
- **What the references say** — TI *TMS34010 User's Guide* (SPVU001A §§7.4, 9, p. 170) documents `ST.PB` resume and post-`PPOP` transparency + `PMASK` write inhibition (`official`), but does not specify per-cycle microcode preemption boundaries or whether `PMASK` clips arithmetic inputs before saturation/comparison.
- **How it could be settled** — Run a synthetic TMS34010 test program on hardware executing `PIXBLT` with `PMASK != 0` across `ADD`/`ADDS`/`SUB`/`SUBS`/`MAX`/`MIN` and triggering `DI` mid-blit to inspect `B0..B7` and `ST.PB`.
- **Current implementation choice** — Yield `PIXBLT`/`FILL`/`LINE` after each pixel (preserving exact `GfxContinuation` state across a nested continuation stack and updating live `B` registers with `ST.PB = 1` so `RETI` resumes cleanly even if an ISR runs its own graphics ops), evaluate arithmetic `PPOP` at `PSIZE` width, and apply `PMASK` and post-`PPOP` transparency to the active planes before writeback. When `DPYCTL.SRT = 1`, pixel writes issue a single masked-and-shifted `from_shiftreg` write cycle without a preceding read (avoiding a spurious `to_shiftreg`, matching TI SPVU001A §8.5 row-transfer writes).
