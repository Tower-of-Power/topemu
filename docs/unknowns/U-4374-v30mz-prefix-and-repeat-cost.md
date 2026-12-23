---
system: wswan
component: "Prefixes"
question: "How many clocks do the segment, LOCK and repeat prefixes cost, and what does a repeated string instruction cost per element and for a zero count?"
impact: medium
impact_note: "speed of block copies and fills, which most programs use"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4374 — Clock cost of V30MZ prefixes and repeated string instructions

- **Question** — How many clocks do the segment, `LOCK` and repeat prefixes cost, and what does a repeated string instruction cost per element and for a zero count?
- **Why it matters** — Block moves and fills are the bulk of many frame loops. A per-element error accumulates into visible timing drift.
- **What the references say** — The WSdev instruction-set page gives "0-1" clocks for each prefix, flagged as differing from the data sheet, without the rule, and its section on the repeat prefixes is empty (single-source). The string instructions are listed with single-element counts (5, 6, 4, 3, 3 for move, compare, scan, load, store).
- **How it could be settled** — Time repeated string instructions of several lengths with `WSTimingTest` style loops and fit the fixed and per-element parts.
- **Current implementation choice** — `PREFIX_CLOCKS` is 0. Each element costs the single-element count; a repeat with a zero count costs `UNLISTED_CLOCKS`. Elements run one per step so interrupts are taken between them (`crates/top-v30mz/src/cpu.rs`).
