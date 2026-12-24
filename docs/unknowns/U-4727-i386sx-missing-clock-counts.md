---
system: marty
component: "CPU"
question: "How many clocks do real-mode near and far returns and a loop instruction that falls through take on the 80386SX, and when does its prefetch queue refill?"
impact: medium
impact_note: "returns and loops are common, and the queue decides how code timing depends on wait states"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4727 — clock counts the data sheet leaves out

**Question** — How many clocks do real-mode near and far returns and a loop instruction that falls through take on the 80386SX, and when does its prefetch queue refill?

**Why it matters** — Returns and loops are common instructions, and the queue decides how the speed of code depends on the wait states of its memory.

**What the references say** — The clock table of the SX data sheet (240187-008, pp. 81-94) has no usable real-mode count for these returns, and neither it nor the Programmer's Reference Manual (p. 17-104) separates a loop that falls through. The data sheet estimates that fetching adds about 5% to the total of a program (p. 80).

**How it could be settled** — Timed loops on an 80386SX, with the code in memory of known wait states.

**Current implementation choice** — A near return takes `12+m` clocks, the protected count of the SX, and a far return in real mode `18+m`, the count of the 80386. A loop that falls through takes `11+m`, as a taken one. The 5% is not applied.
