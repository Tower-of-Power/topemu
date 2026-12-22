---
system: a2600
component: "TIA read pins"
question: "Do unused D6 and D7 outputs actively drive zero or merely decay low on each board?"
impact: medium
impact_note: software that reads unused bits can branch on the wrong bus value
---
# U-1414 — TIA read pins

**Question** — Do unused D6 and D7 outputs actively drive zero or merely decay low on each board?

**Why it matters** — A bus merge based only on documented fields changes indexed reads and diagnostics.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). The official map \[2] leaves functions unused. Stella, Gopher2600 and MAME \[5]\[8] return zero there (consensus, high). The indexed-read report \[19] expects D6 low on inputs (single-source, medium).

**How it could be settled** — Precede every mirror read with both high and low residue using the indexed probe. Measure D6/D7 voltage and settling time into known weak loads on named boards.

**Current implementation choice** — Model an effective $C0 mask on every read, zero-fill unassigned upper bits and retain the last bus byte on D5..0.
