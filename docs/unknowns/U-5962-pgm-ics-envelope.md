---
system: arcade
component: "PGM ICS2115 gain and envelope"
question: "Which integer step, pan gain, saturation and rounding rules determine the final serial sample?"
impact: medium
impact_note: "Small rounding errors accumulate into different ramp completion times and channel balance."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5962 — PGM ICS2115 gain and envelope

**Question** — Which integer step, pan gain, saturation and rounding rules determine the final serial sample?

**Why it matters** — Small rounding errors accumulate into different ramp completion times and channel balance.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
T:735–819,895–901 gives fitted laws and a rollover observation. I:172–206,250–374,427–482 and FO:350–365,472–481,493–606 supply models without establishing every rounding stage.

**How it could be settled** — Log level reads and serial DAC output for a constant synthetic input, increment sweeps, zero-length ramps, hard pan, centre and overlapping loud voices.

**Current implementation choice** — No PGM implementation yet.
Keep all 26 level bits and wide sums. Use deterministic integer approximations to the reported laws with explicit rounding tests.
