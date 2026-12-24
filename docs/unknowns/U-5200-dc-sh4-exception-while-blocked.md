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
- **What the references say** — The SH-4 Software Manual, exception handling chapter, states that an exception raised with BL set makes the processor branch to the reset address `0xA0000000` and describes the processing as the same as a manual reset (*official*, high for the branch target). Our reading of the text does not settle whether EXPEVT keeps the code of the raised exception or takes `0x020`; secondary write-ups disagree (*inferred*, low). User break is treated differently from other exceptions under BL (*official*, medium).
- **How it could be settled** — Re-read the exception flow figure and the "exception requests and BL bit" section of the manual with the page in hand; then a test program on hardware that sets BL, raises an address error, and has a replacement boot vector record EXPEVT, SSR and SPC.
- **Current implementation choice** — `exception::enter` returns `Outcome::BlockedReset` carrying the code of the raised exception and leaves every register untouched. No engine consumes it yet; the engine that does must pick a behaviour and cite this unknown.
