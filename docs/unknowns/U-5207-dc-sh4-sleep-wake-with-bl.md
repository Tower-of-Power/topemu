---
system: dc
component: "SH-4 power-down"
question: "Does an interrupt end SLEEP while SR.BL is set, and is it then accepted?"
impact: resolved
impact_note: "answered by an official manual; a console check remains"
filed_from: "[SH-4 instruction step](../../crates/top-sh7750/src/cpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5207 — Waking from SLEEP with SR.BL set

- **Question** — The core executes SLEEP with SR.BL set and an interrupt request arrives. Does the core wake, and does it enter the handler, continue after SLEEP, or stay asleep? Does SR.IMASK mask the wake-up?
- **Why it matters** — A program may block interrupts, test a flag and sleep. If the request does not wake the core the program hangs.
- **What the references say** — The core accepts interrupts in sleep mode even with SR.BL set, and runs the handler (*official*, high): STMicroelectronics, *SH-4, ST40 System Architecture, Volume 1: System* (ADCS 7153464G), section 6.6.1 and figure 8. In the same figure the level still has to be above SR.IMASK. This is the manual of a licensed SH-4, not of the SH7750 itself.
- **How it could be settled** — A test program on hardware with a timer interrupt, SR.BL set, and SLEEP.
- **Current implementation choice** — As the manual says: `Cpu::interrupt` and `Cpu::nmi` ignore SR.BL while the core sleeps, and SR.IMASK still masks. SSR receives the SR with BL set.
