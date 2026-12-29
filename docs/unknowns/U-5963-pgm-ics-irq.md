---
system: arcade
component: "PGM ICS2115 interrupt arbitration"
question: "Which gate controls each IRQ and what wins when a timer expires during a consuming read?"
impact: high
impact_note: "The Z80 can miss a tick or stay in its interrupt handler."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5963 — PGM ICS2115 interrupt arbitration

**Question** — Which gate controls each IRQ and what wins when a timer expires during a consuming read?

**Why it matters** — The Z80 can miss a tick or stay in its interrupt handler.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
FI:615–664,733–789,829–851,1369–1482 reports round-robin service and separate gates. T:837–893 describes a timer gate and fixed idle value. I:939–995,1074–1109 uses different timer scaling.

**How it could be settled** — Align preset reads to expiry while two voices finish. Sweep 4A, 4D and 43 independently. Observe INT and both report lanes, including an idle read after voice zero.

**Current implementation choice** — No PGM implementation yet.
Start with FI, keeping raw pending causes, gated INT and the last voice distinct. Re-evaluate the level after each read.
