---
system: a2600
component: "TIA board attribution"
question: "Can a marking reliably predict Junior, 7800 and clone motion or copy timing?"
impact: low
impact_note: selecting timing by chip marking alone can give a board the wrong motion or copy behaviour
---
# U-1419 — TIA board attribution

**Question** — Can a marking reliably predict Junior, 7800 and clone motion or copy timing?

**Why it matters** — An inferred revision can introduce a persistent sprite offset in otherwise correct games.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Atari Compendium \[1] reports different copy counts and game symptoms on individual specimens (single-source, low for prediction). Stella \[7] and Gopher2600 \[25] model effects separately.

**How it could be settled** — Record board, chip marking and temperature for repeated runs of 2or3, the motion race and delayed graphics probes [16][26]. Compare multiple examples of the same marking.

**Current implementation choice** — Use the standard §12 settings and record explicit revision choices. No automatic changes by title or clone name.
