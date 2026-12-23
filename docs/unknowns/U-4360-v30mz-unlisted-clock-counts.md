---
system: wswan
component: "Clock counts"
question: "What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?"
impact: medium
impact_note: "timing of interrupts and of raster effects that depend on them"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4360 — Clock counts missing from the published V30MZ table

- **Question** — What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?
- **Why it matters** — Programs that count clocks between an interrupt and a video register write (raster effects, sample playback) see a shifted result if the entry cost is wrong. The position of an access inside an instruction decides which line or dot a write lands on.
- **What the references say** — The WSdev instruction-set page lists a total per instruction and marks the interrupt-processing count as not yet filled in (single-source). It gives no count for `SALC`, for the undefined opcodes or for the memory forms of `DIV` and `IDIV`, and no per-access positions. The `WSTimingTest` README measures totals only, by counting lines over a loop (test-measured).
- **How it could be settled** — Run `WSTimingTest` style loops around an interrupt source with a known period and around each unlisted instruction on the three models; compare with the reference emulator once it is pinned.
- **Current implementation choice** — `INTERRUPT_ENTRY_CLOCKS` equals the `INT n` count (10), `UNLISTED_CLOCKS` is 1, the memory forms of divide add one clock to the register forms, and bus accesses are reported with the running clock count of the instruction (`crates/top-v30mz/src/cpu.rs`).
