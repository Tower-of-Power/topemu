---
system: arcade
component: "PGM IGS023 interrupt phase"
question: "Which edge starts the 62-line divider and what does a write to 700006 do?"
impact: high
impact_note: "Incorrect IRQ4 delivery changes BIOS and game scheduling even when refresh is correct."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5940 — PGM IGS023 interrupt phase

**Question** — Which edge starts the 62-line divider and what does a write to 700006 do?

**Why it matters** — Incorrect IRQ4 delivery changes BIOS and game scheduling even when refresh is correct.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
V:232–281,812–829 and FV:429–487 support continuous counting and control-bit acknowledgement. D0:455–496 and F:1160–1177 choose fixed slices. T:61,171 suggests two acknowledgement locations while D:326 leaves the separate write inert.

**How it could be settled** — Trace HSYNC, IPL and bus strobes across reset, masked periods and 31 frames. Compare isolated 700006 and control writes while IRQ4 is pending.

**Current implementation choice** — No PGM implementation yet.
Use the divider from reset and control-bit acknowledgement. Give 700006 no inferred watchdog timeout.
