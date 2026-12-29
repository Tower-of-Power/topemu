---
system: arcade
component: "PGM ICS2115 host timing"
question: "When do split writes become visible to an active voice and what happens if the selector changes between lanes?"
impact: high
impact_note: "Lost writes affect pitch, envelope initialization and BIOS polling."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5960 — PGM ICS2115 host timing

**Question** — When do split writes become visible to an active voice and what happens if the selector changes between lanes?

**Why it matters** — Lost writes affect pitch, envelope initialization and BIOS polling.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
FI:678–789,890–930,1322–1364 reports a staging latch. T:607–635 describes lanes and unreliable busy. I:545–700,735–922 updates fields on individual accesses.

**How it could be settled** — Issue low-only, high-only and alternating selector writes around a voice visit. Read back through both aliases while logging busy, IRQ and serial output.

**Current implementation choice** — No PGM implementation yet.
Use the staged synthesizer pair and direct global bytes. Preserve a pending low byte in state.
