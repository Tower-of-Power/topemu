---
system: channelf
component: "F8 3850 CPU"
question: "Which status bits do ASD and AMD leave, and what is the result for non-decimal operands?"
impact: low
impact_note: "decimal score arithmetic normally tests carry and zero only"
filed_from: "[F8 processor specification](../../crates/top-f8/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4061 — Status after the decimal add instructions

**Question** — After `ASD` and `AMD`, do OVF and SIGN reflect the binary sum, the corrected sum, or something else? Is ZERO taken before or after the correction? What does the correction produce when an operand is not valid decimal (or when the program did not add `66` first)?

**Why it matters** — Score and timer arithmetic use these instructions. A program that branches on SIGN or OVF afterwards, or that feeds them unusual operands, would diverge.

**What the references say** — The *F8 Guide to Programming* (§6.4, §6.6) gives the algorithm: binary add, record status, then add ten to each digit that produced no carry, suppressing the carry between digits. Its worked example marks the status at the binary step, and it calls only CARRY and ZERO meaningful, OVF and SIGN "not significant" (official, incomplete). MAME (`src/devices/cpu/f8/f8.cpp:227`, commit `43299ee9`) and ChannelFHawk (`F3850.Operations.cs:143`, commit `b4775057`) take all four bits from the binary sum and correct every operand by the same rule (consensus; neither cites a measurement).

**How it could be settled** — An exhaustive hardware run of all 65,536 operand pairs reporting the result and W, compared with the model.

**Current implementation choice** — All four status bits come from the binary sum; the digit correction follows the manual for every operand value.
