---
system: wswan
component: "Undefined opcodes"
question: "How long are the undefined V30MZ opcodes (0x0F, 0x63-0x67, 0xF1), what does 0xF1 do, and what happens for the undefined encodings of the opcode groups?"
impact: low
impact_note: "only programs that execute undefined opcodes"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4361 — Length and effect of the undefined V30MZ opcodes

- **Question** — How long are the undefined V30MZ opcodes (`0x0F`, `0x63-0x67`, `0xF1`), what does `0xF1` do, and what happens for the undefined encodings of the opcode groups?
- **Why it matters** — A wrong length desynchronises the instruction stream after an undefined opcode. No licensed program is known to need them; test programs do.
- **What the references say** — The WSdev interrupt page says undefined opcodes and the coprocessor escapes act as no-operations and raise no exception (single-source). The `WSCpuTest` README lists `0x0F`, `0x63-0x67`, `0x9B` and `0xD8-0xDF` among the cases it tests and says `0xF1` is untested, possibly a mode-flag instruction (test-measured, lengths not stated in the README). Nothing documents `LEA` with a register operand, far `CALL` / `JMP` with a register operand, or `0xFE` / `0xFF` with an unused register field.
- **How it could be settled** — Read the per-opcode results of `WSCpuTest` on hardware; single-step each opcode followed by distinguishable bytes.
- **Current implementation choice** — One byte is consumed for `0x0F`, `0x63-0x67` and `0xF1`; the escapes consume their `ModRM` field; undefined group encodings and register-operand far transfers do nothing (`crates/top-v30mz/src/cpu.rs`, `crates/top-v30mz/src/table.rs`).
