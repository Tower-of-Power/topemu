---
system: dc
component: "SH-4 exception model"
question: "What do EXPEVT, SSR, SPC, SGR and the on-chip modules hold after a general exception is raised while SR.BL is set?"
impact: medium
impact_note: "crash paths of programs that fault inside a handler; debugger reports"
filed_from: "[SH-4 exception model](../../crates/top-sh7750/src/exception.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5200 — SH-4 exception raised with SR.BL set

- **Question** — A general exception (not an interrupt) is raised while SR.BL = 1. The processor goes to the reset target. Which code does EXPEVT hold afterwards (the code of the exception that was raised, or the manual reset code), are SSR, SPC and SGR written, and are the on-chip modules reset as in a manual reset?
- **Why it matters** — Software that faults inside an exception handler before clearing BL restarts through the boot ROM. What the boot ROM then reads decides whether the console restarts cleanly. A debugger also wants to report the original cause.
- **What the references say** — SH7750 hardware manual (R01UH0456EJ0702) §5.5.3 (*official*, high): the registers of the processor and of the other modules are set to their states following a manual reset, and the processor branches to `0xA0000000`. Table 5.1 gives EXPEVT the value `0x020` after a manual reset; the text does not name EXPEVT for this case (*official*, medium). It calls SSR, SPC and SGR undefined after a reset. A user break is treated differently (§20).
- **How it could be settled** — A test program on hardware that sets BL, raises an address error, and has a replacement boot vector record EXPEVT, SSR and SPC.
- **Current implementation choice** — `chip::Sh7750` does a manual reset: the modules are reset, EXPEVT holds `0x020`, and SSR, SPC and SGR keep their values. The step returns `Event::Blocked` with the original exception for a debugger.
