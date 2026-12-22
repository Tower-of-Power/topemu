---
system: a2600
component: "TIA frame boundary"
question: "How short a VSYNC pulse locks a receiver at each horizontal phase?"
impact: high
impact_note: a misplaced frame cut changes when input is sampled and audio is split
---
# U-1411 — TIA frame boundary

**Question** — How short a VSYNC pulse locks a receiver at each horizontal phase?

**Why it matters** — A misplaced frame cut changes movie input boundaries and audio segmentation.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Atari \[2] recommends at least two lines (official). Stella \[12] counts wraps, Gopher2600 \[13] counts HSYNC endings and MAME \[5] acts on rise (single-source each, medium).

**How it could be settled** — Sweep assertion and release across line wrap and HSYNC for pulses of one to three lines. Record vertical retrace on named CRTs and capture devices, including missing and held sync.

**Current implementation choice** — [ADR-0020](../adr/0020-atari-2600-family.md) cuts on the fall after two wraps and forces a boundary at 675 wraps if no fall qualifies. The receiver threshold remains unmeasured.
