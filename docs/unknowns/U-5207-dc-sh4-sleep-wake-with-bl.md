---
system: dc
component: "SH-4 power-down"
question: "Does an interrupt end SLEEP while SR.BL is set, and is it then accepted?"
impact: medium
impact_note: "programs that sleep with interrupts blocked would never wake"
filed_from: "[SH-4 instruction step](../../crates/top-sh7750/src/cpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5207 — Waking from SLEEP with SR.BL set

- **Question** — The core executes SLEEP with SR.BL set and an interrupt request arrives. Does the core wake, and does it enter the handler, continue after SLEEP, or stay asleep? Does SR.IMASK mask the wake-up?
- **Why it matters** — A program may block interrupts, test a flag and sleep. If the request does not wake the core the program hangs.
- **What the references say** — The public SH instruction summary (<https://shared-ptr.com/sh_insns.html>) says only that the core leaves the power-down state when it receives an interrupt request (*secondary*, medium), and refers to the hardware manual for the rest. The power-down chapter of the hardware manual has not been read for this point.
- **How it could be settled** — Read the power-down and interrupt chapters of the SH7750 hardware manual; then a test program on hardware with a timer interrupt, SR.BL set, and SLEEP.
- **Current implementation choice** — `Cpu::interrupt` applies the same rule asleep as awake: a masked request is not accepted and the core stays asleep.
