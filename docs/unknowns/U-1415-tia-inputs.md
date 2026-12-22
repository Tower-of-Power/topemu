---
system: a2600
component: "TIA input timing"
question: "Which short trigger pulses latch between reads, and how much charge survives a short dump?"
impact: medium
impact_note: polling can miss short presses and a short dump can advance a paddle reading
---
# U-1415 — TIA input timing

**Question** — Which short trigger pulses latch between reads, and how much charge survives a short dump?

**Why it matters** — Polling can miss a trigger press. A partially discharged paddle capacitor can cross the threshold several lines early.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Atari \[2] describes a low-catching latch (official). The board contract \[27] delivers timestamped pin-6 transitions. Stella \[20] samples on read and models residual charge (single-source, medium). MAME \[5] also samples buttons on reads. [U-1451](U-1451-paddle-rc-constants.md) covers the RC constants and INPT power-on state.

**How it could be settled** — Rearm with VBLANK D6 clear, enable latching and pulse pin 6 low entirely between reads. Sweep width and phase, then repeat with a read during the pulse as a control. At fixed paddle resistance and initial voltage, shorten the dump and record residual voltage and time to the first high read.

**Current implementation choice** — Capture low asynchronously at the pin timestamp while D6 is set. Use capture on read only for Stella comparisons. Retain the residual charge after an incomplete dump and preserve both charge and latch history across frame cuts (§9).
