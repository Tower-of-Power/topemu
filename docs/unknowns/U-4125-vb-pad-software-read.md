---
system: vb
component: "Game pad"
question: "How many Soft-Ck writes does a software read of the pad need?"
impact: low
impact_note: "no retail title is known to use it"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4125 — Software game pad read

**Question** — The documentation reports 16 and 33 writes in different places.

**Why it matters** — Homebrew that reads the pad by software.

**What the references say** — Sacred Tech Scroll, game pad section, read in full on 2026-12-24 (doc-verified): the pad needs a 0 followed by a 1 for each button, "for a total of 33 writes"; the paragraph before says 16.

**How it could be settled** — A test program on a console.

**Current implementation choice** — One bit each time Soft-Ck goes from 1 to 0, 16 bits in all. A first write that only sets the idle level makes 33.
