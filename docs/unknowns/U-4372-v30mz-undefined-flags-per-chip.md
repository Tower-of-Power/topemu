---
system: wswan
component: "Undefined flags"
question: "Which values do the flags that the manuals leave undefined take on ASWAN, SPHINX and SPHINX2, and which signed quotients does IDIV accept?"
impact: resolved
impact_note: "answered by the WSCpuTest program"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4372 — Per-chip values of the undefined V30MZ flags

- **Question** — Which values do the flags that the manuals leave undefined take on ASWAN, SPHINX and SPHINX2, and which signed quotients does `IDIV` accept?
- **Why it matters** — Programs sometimes branch on a flag the manual calls undefined. The three chips are known to differ in at least one case, so one table is not enough.
- **What the references say** — The `WSCpuTest` README reports that the zero flag after an unsigned multiply is always clear on ASWAN and always set on SPHINX and SPHINX2 (test-measured). Version 0.7.1 of the README also states the flags of every arithmetic, shift, rotate, multiply, divide and adjust instruction, and the program checks them (test-measured). They are the ones in the table below. It leaves the zero flag after a failed `DIV` or `IDIV` open. The WSdev pages give no per-chip flag table.
- **What the reference emulator does** — `single-source (Mesen2)`. One set of results for the three chips, apart from the zero flag after an unsigned multiply.

  | Instruction | Undefined results |
  |---|---|
  | `MUL` | `AF PF SF` clear; `ZF` clear on ASWAN and set on the colour chips |
  | `IMUL`, all forms | `AF PF SF` clear, `ZF` set |
  | `DIV` | `AF PF SF` clear; `CF OF` equal to the carry of the last multiply (byte form) or clear (word form); `ZF` set when the remainder is zero and the quotient odd. After an error `ZF` keeps its value |
  | `IDIV`, byte form | `AF CF OF` clear; `SF ZF PF` describe the quotient. After an error `PF SF` are clear, `ZF` keeps its value and `CF OF` equal the carry of the last multiply |
  | `IDIV`, word form | as `DIV`, word form |
  | `AAA`, `AAS` | `OF` clear, `PF` set, `ZF` equal to `AF`, `SF` its opposite |
  | `DAA`, `DAS` | `OF` as the byte additions leave it |
  | `AAM` | `AF CF OF` clear. With an operand of zero, before the divide error: `AF PF SF` clear, `ZF` set when `AL` is below `0x40`, `CF OF` equal to the carry of the last multiply |
  | `AAD` | all six of the byte addition it does |
  | Shifts | `AF` clear; `OF` by the one-bit rule on the last step, also for a count of zero, which recomputes `SF ZF PF` too |
  | Rotates | `OF` by the same rule, also for a count of zero |

  Lines: `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:693-810`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1268-1474`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1511-1613`. `IDIV` accepts quotients from -127 to 127 (or -32767 to 32767). The most negative dividend over zero raises no error and answers `AL = 0x81`, `AH = 0` (`AX = 0x8001`, `DX = 0`) `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1344-1425`.
- **How it could be settled** — Read the zero flag after a divide error on each model; the rest is measured.
- **Current implementation choice** — As the reference. The `cpu_programs` tests of `top-machine-wswan` run the groups of `WSCpuTest` (`crates/top-v30mz/src/alu.rs`, `crates/top-v30mz/src/cpu.rs`).
