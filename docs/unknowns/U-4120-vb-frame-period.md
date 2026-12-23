---
system: vb
component: "Display timing"
question: "What is the exact display frame period, and does it vary by unit?"
impact: high
impact_note: "every frame-paced event"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4120 — Frame period of the display

**Question** — The mirror is a mechanical resonator. Is the 20 ms frame of the documentation exact in processor clocks, or does the chip follow the mirror, with a rate near 50.2 Hz as emulator documentation quotes?

**Why it matters** — Frame pacing, the timer-to-frame ratio that music drivers rely on, and audio/video drift over long sessions.

**What the references say** — The Sacred Tech Scroll gives 50 Hz and 20 ms with events at 0, 3, 8, 10, 13 and 18 ms (doc-recalled). Mednafen's documentation quotes a rate slightly above 50 Hz (single-source, not re-read).

**How it could be settled** — Measure FCLK on a console with a logic analyser over several minutes and units; read the reference emulator's documented constant in the spec ticket.

**Current implementation choice** — 400,000 processor clocks (20 ms) as a board constant in `top-vip`, isolated in one constant so the reference value can replace it.
