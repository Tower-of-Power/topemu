---
system: wswan
component: "Clock counts"
question: "What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?"
impact: medium
impact_note: "totals answered by a hardware-measured program; the restart of the prefetch queue is fitted to it, without a known mechanism"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4360 — Clock counts missing from the published V30MZ table

- **Question** — What does the V30MZ charge for interrupt entry and for the instructions the published table leaves out, and at which clock of an instruction does each bus access happen?
- **Why it matters** — Programs that count clocks between an interrupt and a video register write (raster effects, sample playback) see a shifted result if the entry cost is wrong. The position of an access inside an instruction decides which line or dot a write lands on.
- **What the references say** — The WSdev instruction-set page lists a total per instruction and marks the interrupt-processing count as not yet filled in (single-source). It gives no count for `SALC` or for the undefined opcodes, and no per-access positions. The `WSTimingTest` program carries the totals its author measured on a WonderSwan Color, as lines counted over 1000 rounds of a loop (test-measured). Its README adds two rules: an address of two registers costs two clocks, but one for `LEA`, `LES`, `LDS` and `POP`, and an address whose register the instruction before changed costs more. It also says that the loop itself takes one clock more than its instructions add up to, without an explanation, and that a transfer to an odd address takes one more. The software interrupts, the exceptions and the single step agree with an entry of 36 clocks. Its source has shorter loops with counts from the console, for 1000 rounds in lines of 256 clocks: `DEC CX; JNZ` 19, `DEC CX; NOP; NOP; JNZ` 31, the empty loop `NOP; NOP; NOP; IN AL, DX; DEC CX; JNZ` 54, and that loop with three `CLI` and two `NOP` more 109. Against the sums of the published counts the first has no extra clock and the others have one.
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
- **The fitted rule** — A fetch takes one clock. A transfer ends with its first fetch, and nothing comes for the next two clocks. An instruction takes a byte as soon as there is one, and a taken short jump reads its displacement in its third clock. The calls have the counts of the reference; an address costs a clock for a register changed just before only if it has one register, and never in `LEA`. With this, 400 of the 401 rows of `WSTimingTest` 0.2.0 agree with the console within the one line its author allows (`hw-measured` for the rows, `single-source` for the rule). The row that does not is one of the two of `LDS AX, [BX+SI]`, four lines too few, one clock; the row differed before the queue was modelled too. The table has the rules that were tried, before the counts of the calls and of the address registers were corrected, which accounts for seven rows of the first line. Its columns are the clocks of a fetch, the clocks without a fetch behind a transfer, the bytes the queue must hold for an opcode and for the bytes behind it, and the clock of a taken short jump that reads the displacement.

  | Fetch | Pause | Opcode | Behind it | Displacement | Rows that disagree |
  |---|---|---|---|---|---|
  | 1 | 2 | 1 | 1 | third | 8 |
  | 1 | 2 | 1 | 2 | third | 10: also the row of three jumps and `INT 3` |
  | 1 | 2 | 1 | 1 | second | 48 |
  | 1 | 1 | 2 | 1 or 2 | either | 48 or 49 |
  | 1 | 0 | 2 | 2 | second | 375 |
  | 1 | 1 | 1 | 1 | third | 377 |
  | 1 | 3 | 1 | 1 | third | 381 |
  | 2 | 1 | 1 | 1 | third | 42 |
  | 2 | 0 | 2 | 1 | third | 75 |

  The reference waits for two bytes and has no pause. Its `IN` from the port in `DX` takes six clocks, which gives the loop its missing clock, but the row for a second `IN` then has one too many, and `DEC CX; NOP; NOP; JNZ` one too few.
- **How it could be settled** — A description of the fetch unit of the chip, or loops that place a bus access, an odd address and a slow cartridge in each of the first clocks behind a transfer, on the three models. Whether the pause also passes while the instruction uses the bus is told only by the calls, whose counts were fitted together with it.
- **Current implementation choice** — The fitted rule (`crates/top-v30mz/src/queue.rs`). `INTERRUPT_ENTRY_CLOCKS` is 36; the published counts of `INT`, `INTO` and `BOUND` get the 32 clocks they leave out. `SALC_CLOCKS` is 8 and `UNLISTED_CLOCKS` 1. A `WSTimingTest` measurement goes first, then the published table, then the reference, which also gives the place of each bus access in its instruction. The `instruction_timing` test of `top-machine-wswan` compares every row; the one that still differs is in `crates/top-machine-wswan/tests/timing_differences.txt`.
