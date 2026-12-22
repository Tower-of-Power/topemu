---
system: a2600
component: "TIA object start"
question: "Which reset and scale changes cancel a pending copy at the blank boundary?"
impact: medium
impact_note: a reset near blank release can add or remove a sprite copy
---
# U-1412 — TIA object start

**Question** — Which reset and scale changes cancel a pending copy at the blank boundary?

**Why it matters** — Double and triple sprites and narrow missiles can vanish or move one CC.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Stella \[14]\[15] models pending starts and scale changes by age (single-source, medium). Gopher2600 \[25] describes heat sensitivity. Stolberg \[26] distinguishes two and three columns (single-source, medium).

**How it could be settled** — Sweep RESPx, RESMx and RESBL before and after each start, at both blank exits, with each NUSIZ scale. Log first and last collision against a one-pixel probe cold and warm.

**Current implementation choice** — Use §§4–5 with late reset disabled. Preserve partially emitted copies and pending divider changes.
