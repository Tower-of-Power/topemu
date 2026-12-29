---
system: arcade
component: "PGM Cabinet wiring"
question: "How do expansion harnesses, D12 and switch polarity vary, and is a scanned mahjong panel documented on PGM?"
impact: medium
impact_note: "A second service input or a matrix row cannot be recovered from a merged joystick state."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5942 — PGM Cabinet wiring

**Question** — How do expansion harnesses, D12 and switch polarity vary, and is a scanned mahjong panel documented on PGM?

**Why it matters** — A second service input or a matrix row cannot be recovered from a merged joystick state.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
D:107–193,366–447,5791 uses standard controls even for Dragon World II. T:204–290 differs on switch meanings and labels a reset bit. Neither establishes a matrix pinout.

**How it could be settled** — Identify PCB and harness revisions, photograph legends and log raw words for each contact and DIP. Look for an operator wiring sheet before assigning matrix strobes.

**Current implementation choice** — No PGM implementation yet.
Use D polarity, distinct contacts and the standard four-player expansion. Leave matrix and reset bindings unassigned.
