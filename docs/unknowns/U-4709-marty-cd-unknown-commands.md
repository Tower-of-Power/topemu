---
system: marty
component: "CD"
question: "What do the CD controller commands 81h, 86h, 1Fh and 9Fh do besides answering?"
impact: low
impact_note: "software that depends on their effect"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4709 — CD commands 81h, 86h, 1Fh and 9Fh

**Question** — What do the CD controller commands 81h, 86h, 1Fh and 9Fh do besides answering?

**Why it matters** — Software that depends on their effect.

**What the references say** — the *FM TOWNS Technical Databook* (3rd ed.), page 223, says the command formats are not published. The two emulators name the codes and mark their purpose as unknown. the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) records the answers: 86h gives 00 and the state, 1Fh gives 00, 9Fh is refused.

**How it could be settled** — Disassembly of the system ROM's CD routines, described in our own words.

**Current implementation choice** — The answer that the public test discs expect, and no other effect.
