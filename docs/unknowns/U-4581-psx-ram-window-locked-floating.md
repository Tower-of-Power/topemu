---
system: psx
component: "RAM size register"
question: "What does an access to a locked or floating part of the first 8 MiB do?"
impact: low
impact_note: "only software that changes the RAM size register"
filed_from: "[Memory control specification](../../crates/top-psx/src/memctl.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4581 — Locked and floating parts of the RAM window

- **Question** — What does an access to a locked or floating part of the first 8 MiB do? The RAM size register can make part of the first 8 MiB locked or floating. Whether a locked address raises a bus error and what a floating address reads is not stated with certainty.
- **Why it matters** — Retail software leaves the firmware's value. Development tools and tests may not.
- **What the references say** — `psx-spx` ("Memory Control", RAM size) lists the eight window values with "locked" and "HighZ" parts. `doc (psx-spx)`.
- **How it could be settled** — A test program that writes each window value and probes the ranges with a bus-error handler installed.
- **Current implementation choice** — The decoder folds the whole first 8 MiB onto main RAM. `RamWindow` reports the sizes so the board can apply them once the behaviour is settled.
