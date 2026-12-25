---
system: cd32
component: "68EC020 exceptions"
question: "Does a format error on the 68EC020 write a four-word frame or a short bus-fault frame?"
impact: medium
impact_note: "the format-error handler sees a different stacked frame"
filed_from: "[68EC020 exception frames](../../crates/top-m68020/src/exception.rs) (issue #3524)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4970 — Stack frame written by a format error

- **Question** — When `RTE` or `cpRESTORE` detects a format error, does the processor write the four-word frame of format `$0` or the sixteen-word short bus-fault frame of format `$A`?
- **Why it matters** — The handler inspects the stacked frame. A wrong size or a missing special-status word sends recovery down the wrong path.
- **What the references say** — MC68020/MC68EC020 User's Manual, section 6.1.8: a format error "saves a short bus fault stack frame" (official). The same manual, table 6-5, lists Format Error among the exceptions that use the four-word frame, with the stacked program counter pointing at the `RTE` or `cpRESTORE` instruction (official). Section 6.1.12 says a format error during `RTE` creates "a normal four-word or a bus fault stack frame" below the rejected frame (official). The three statements do not agree.
- **How it could be settled** — A test program on a 68020 or 68EC020 that forces `RTE` of an unknown format and reads the format word of the new frame, or a processor tester compared with hardware (ticket T-1).
- **Current implementation choice** — The four-word frame of table 6-5. The rejected `RTE` frame stays intact, and the stacked program counter is the address of `RTE`.
