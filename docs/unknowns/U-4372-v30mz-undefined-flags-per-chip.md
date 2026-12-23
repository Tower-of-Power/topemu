---
system: wswan
component: "Undefined flags"
question: "Which values do the flags that the manuals leave undefined take on ASWAN, SPHINX and SPHINX2, and which signed quotients does IDIV accept?"
impact: medium
impact_note: "WSCpuTest results; programs that test flags after multiply or divide"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4372 — Per-chip values of the undefined V30MZ flags

- **Question** — Which values do the flags that the manuals leave undefined take on ASWAN, SPHINX and SPHINX2, and which signed quotients does `IDIV` accept?
- **Why it matters** — Programs sometimes branch on a flag the manual calls undefined. The three chips are known to differ in at least one case, so one table is not enough.
- **What the references say** — The `WSCpuTest` README reports that the zero flag after an unsigned multiply is always clear on ASWAN and always set on SPHINX and SPHINX2 (test-measured). It says the program checks the flags of every arithmetic instruction, multiply and divide included, but the README does not print the tables. The WSdev pages give no per-chip flag table.
- **How it could be settled** — Take the expected-value tables from a `WSCpuTest` run on each model and encode them per chip.
- **Current implementation choice** — The documented 80186 results are used. Undefined flags stay unchanged, except the auxiliary carry after logic operations (cleared) and the multiply zero flag (per chip). Overflow after a multi-bit shift follows the one-bit rule on the final result. Signed divide accepts the whole two's complement range (`crates/top-v30mz/src/alu.rs`, `crates/top-v30mz/src/cpu.rs`).
