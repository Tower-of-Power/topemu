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

**Question** — The mirror is a mechanical resonator. Is the 20 ms frame of the documentation exact in processor clocks, or does the chip follow the mirror?

**Why it matters** — The frame rate of every title: 50.0 Hz or about 50.27 Hz.

**What the references say** — Sacred Tech Scroll, read in full on 2026-12-24 (doc-verified): 20 ms, 50 Hz, with both eyes at fixed times inside the frame. Mednafen 1.32.1 (`src/vb/vip.cpp:1393-1430`): four equal parts of 384 columns by 259 clocks, 397,824 clocks in all (single-source).

**How it could be settled** — A capture of the servo clock or of the time between two FRAMESTART interrupts on a console.

**Current implementation choice** — 400,000 clocks in one constant of `top-vip`, with the event times of the documentation.
