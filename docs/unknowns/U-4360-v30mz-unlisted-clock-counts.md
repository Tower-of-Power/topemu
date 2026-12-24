---
system: wswan
component: "Clock counts"
question: "What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?"
impact: medium
impact_note: "answered by the reference emulator; the access positions wait for a prefetch model"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4360 — Clock counts missing from the published V30MZ table

- **Question** — What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?
- **Why it matters** — Programs that count clocks between an interrupt and a video register write (raster effects, sample playback) see a shifted result if the entry cost is wrong. The position of an access inside an instruction decides which line or dot a write lands on.
- **What the references say** — The WSdev instruction-set page lists a total per instruction and marks the interrupt-processing count as not yet filled in (single-source). It gives no count for `SALC` or for the undefined opcodes, and no per-access positions. The `WSTimingTest` README measures totals only, by counting lines over a loop (test-measured).
- **What the reference emulator does** — `single-source (Mesen2)`. Interrupt entry has 30 internal clocks, five word accesses (three pushes, two vector reads) and one clock to restart the prefetch queue: 36 in all. `INT`, `INTO`, `BOUND`, the divide error and the single step go through the same entry after their own clocks `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:497-529`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:531-539`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:353-356`. `SALC` takes 8 clocks and an undefined opcode 1 `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:595-599`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:812-815`. A divisor of zero ends the division early, before the interrupt `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:739-767`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1344-1474`. Each access happens at its place in the instruction, and a queue of 16 bytes fills during every other clock; an instruction waits when fewer than two bytes are ready `ref: Mesen2@b9fa69dd:Core/WS/WsCpuPrefetch.cpp:12-72`. The total therefore depends on what ran before.

  Totals where the reference differs from the published table, for register forms or aligned memory:

  | Instruction | Published | Reference |
  |---|---|---|
  | `HLT` | 9 | 12 |
  | `MOV` memory, segment register | 3 | 2 |
  | `POP` register through `0x8F` | 1 | 2 |
  | `CALL` far, direct | 10 | 9 |
  | `CALL` near, direct | 5 | 4 |
  | `LOOP` not taken | 2 | 1 |
  | `LOOPE`, `LOOPNE` not taken | 3 | 2 |
  | `ENTER` level 1 / level 2 | 14 / 23 | 9 / 13 |
  | `LEAVE` | 2 | 3 |
  | `BOUND`, in range | 13 | 14 |
  | `POPA` | 8 | 9 |
  | `IN` from the port in `DX` | 5 | 6 |
  | `CALL` near, register / memory | 5 / 6 | 4 / 5 |
  | `JMP` near, register / memory | 4 / 5 | 5 / 6 |
  | `CALL` far, memory | 12 | 11 |

  An address made of two registers costs the reference one clock; `WSTimingTest` measured two.
- **How it could be settled** — Run `WSTimingTest` style loops around an interrupt source with a known period and around each row of the table above, on the three models.
- **Current implementation choice** — `INTERRUPT_ENTRY_CLOCKS` is 36; the published counts of `INT`, `INTO` and `BOUND` get the 32 clocks they leave out (`INTERRUPT_SEQUENCE_CLOCKS`). `SALC_CLOCKS` is 8 and `UNLISTED_CLOCKS` 1. Where the published table or `WSTimingTest` has a count, it is kept over the reference. The prefetch queue is not modelled, and bus accesses are reported with the running clock count of the instruction (`crates/top-v30mz/src/cpu.rs`).
