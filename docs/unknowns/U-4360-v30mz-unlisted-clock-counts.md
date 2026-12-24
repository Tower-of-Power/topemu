---
system: wswan
component: "Clock counts"
question: "What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?"
impact: medium
impact_note: "totals answered by a hardware-measured program; the access positions wait for a prefetch model"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4360 — Clock counts missing from the published V30MZ table

- **Question** — What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?
- **Why it matters** — Programs that count clocks between an interrupt and a video register write (raster effects, sample playback) see a shifted result if the entry cost is wrong. The position of an access inside an instruction decides which line or dot a write lands on.
- **What the references say** — The WSdev instruction-set page lists a total per instruction and marks the interrupt-processing count as not yet filled in (single-source). It gives no count for `SALC` or for the undefined opcodes, and no per-access positions. The `WSTimingTest` program carries the totals its author measured on a WonderSwan Color, as lines counted over 1000 rounds of a loop (test-measured). Its README adds two rules: an address of two registers costs two clocks, but one for `LEA`, `LES`, `LDS` and `POP`, and an address whose register the instruction before changed costs more. It also says that the loop itself takes one clock more than its instructions add up to, without an explanation. The software interrupts, the exceptions and the single step agree with an entry of 36 clocks. The one row with an external interrupt, the serial one, comes to 61 clocks with its handler, where an entry of 36 gives 57; the handler moves `SP` just before a `POP` and an `IRET`, so the four clocks may belong to the entry or to the changed address register.
- **What the reference emulator does** — `single-source (Mesen2)`. Interrupt entry has 30 internal clocks, five word accesses (three pushes, two vector reads) and one clock to restart the prefetch queue: 36 in all. `INT`, `INTO`, `BOUND`, the divide error and the single step go through the same entry after their own clocks `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:497-529`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:531-539`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:353-356`. `SALC` takes 8 clocks and an undefined opcode 1 `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:595-599`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:812-815`. A divisor of zero ends the division early, before the interrupt `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:739-767`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1344-1474`. Each access happens at its place in the instruction, and a queue of 16 bytes fills during every other clock; an instruction waits when fewer than two bytes are ready `ref: Mesen2@b9fa69dd:Core/WS/WsCpuPrefetch.cpp:12-72`. The total therefore depends on what ran before.

  Totals where the reference differs from the published table, for register forms or aligned memory, and what `WSTimingTest` 0.2.0 measured on a WonderSwan Color once its empty loop is taken away:

  | Instruction | Published | Reference | Measured |
  |---|---|---|---|
  | `HLT`, woken at once | 9 | 12 | 12 |
  | `MOV` memory, segment register | 3 | 2 | - |
  | `POP` register through `0x8F` | 1 | 2 | 1 |
  | `CALL` far, direct | 10 | 9 | 10 |
  | `CALL` near, direct | 5 | 4 | 5 |
  | `LOOP` not taken | 2 | 1 | - |
  | `LOOPE`, `LOOPNE` not taken | 3 | 2 | - |
  | `ENTER` level 1 / level 2 | 14 / 23 | 9 / 13 | - |
  | `LEAVE` | 2 | 3 | 3 |
  | `BOUND`, in range | 13 | 14 | 14 |
  | `POPA` | 8 | 9 | 9 |
  | `IN` from the port in `DX` | 5 | 6 | 5 |
  | `CALL` near, register / memory | 5 / 6 | 4 / 5 | - / 6 |
  | `JMP` near, register / memory | 4 / 5 | 5 / 6 | - / 6 |
  | `CALL` far, memory | 12 | 11 | 12 |

  An address made of two registers costs the reference one clock in every instruction.
- **How it could be settled** — Run `WSTimingTest` style loops around an interrupt source with a known period and around the rows above without a measurement, on the three models.
- **Current implementation choice** — `INTERRUPT_ENTRY_CLOCKS` is 36; the published counts of `INT`, `INTO` and `BOUND` get the 32 clocks they leave out (`INTERRUPT_SEQUENCE_CLOCKS`). `SALC_CLOCKS` is 8 and `UNLISTED_CLOCKS` 1. A `WSTimingTest` measurement goes first, then the published table, then the reference. The `instruction_timing` test of `top-machine-wswan` runs the program and compares every row; the rows that still differ are in `crates/top-machine-wswan/tests/timing_differences.txt`. The extra clock of an address register changed just before is one of them (`ADD SI, 2` then `MOV AL, [SI]`). The prefetch queue is not modelled, and bus accesses are reported with the running clock count of the instruction (`crates/top-v30mz/src/cpu.rs`).
