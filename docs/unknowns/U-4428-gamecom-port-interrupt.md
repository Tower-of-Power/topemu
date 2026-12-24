---
system: gamecom
component: "SM8521 ports"
question: "Which pins and which level or edge request the port interrupt of the SM8521?"
impact: medium
impact_note: "a program that sleeps until a key is pressed would not wake"
filed_from: "[SM8521 peripherals](../../crates/top-sm8521/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4428 — Port interrupt

- **Question** — Which pins and which level or edge request the port interrupt of the SM8521?
- **Why it matters** — The firmware may wait for a key or the stylus in standby.
- **What the references say** — Sharp's SM8521 data sheet gives the interrupt its vector, enable bit and request bit (pp. 24 to 26) and says that ports can interrupt in HALT and STOP (p. 28). It does not say what requests it. MAME (commit `43299ee947b3`) defines the source and never raises it.
- **How it could be settled** — A test program on a console, or the firmware: what it enables before it sleeps.
- **Current implementation choice** — Nothing requests it.
