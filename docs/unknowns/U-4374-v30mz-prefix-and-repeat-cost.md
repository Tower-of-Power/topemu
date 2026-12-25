---
system: wswan
component: "Prefixes"
question: "How many clocks do the segment, LOCK and repeat prefixes cost, and what does a repeated string instruction cost per element and for a zero count?"
impact: resolved
impact_note: "answered by a hardware-measured program; speed of block copies and fills"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4374 — Clock cost of V30MZ prefixes and repeated string instructions

- **Question** — How many clocks do the segment, `LOCK` and repeat prefixes cost, and what does a repeated string instruction cost per element and for a zero count?
- **Why it matters** — Block moves and fills are the bulk of many frame loops. A per-element error accumulates into visible timing drift.
- **What the references say** — The WSdev instruction-set page gives "0-1" clocks for each prefix, flagged as differing from the data sheet, without the rule, and its section on the repeat prefixes is empty (single-source). The string instructions are listed with single-element counts (5, 6, 4, 3, 3 for move, compare, scan, load, store).
- **What the reference emulator does** — `single-source (Mesen2)`. A prefix costs nothing by itself; its byte can only delay the prefetch queue. A repeat prefix adds five clocks before the first element, also when the count is zero. Each element then costs 7 clocks for `MOVS`, 6 for `STOS`, `LODS`, `INS` and `OUTS`, 9 for `SCAS` and 10 for `CMPS` `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1641-1845`. Interrupts are taken between elements and save the address of the first prefix; the five clocks are paid again on return `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:43-58`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:497-508`. A single step inside a repeated instruction saves an address after the prefixes, which would lose them.
- **What the hardware does** — `test-measured (WSTimingTest 0.2.0)`. The program times every repeated string instruction with a count of 0, of 1 and of 1000 on a WonderSwan Color. All 54 rows agree with the five clocks and the per-element counts of the reference. `LOCK`, `REP` and `REPNE` before a `NOP` cost nothing.
- **How it could be settled** — Settled for the totals. A prefix byte can also make the instruction wait for the queue (U-4360).
- **Current implementation choice** — As the reference, with one difference kept on purpose: a single step inside a repeated instruction saves the address of the first prefix, as an interrupt does (`crates/top-v30mz/src/cpu.rs`).
