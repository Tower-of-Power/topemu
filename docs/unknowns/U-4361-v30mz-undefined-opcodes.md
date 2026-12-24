---
system: wswan
component: "Undefined opcodes"
question: "How long are the undefined V30MZ opcodes (0x0F, 0x63-0x67, 0xF1), what does 0xF1 do, and what happens for the undefined encodings of the opcode groups?"
impact: resolved
impact_note: "answered by the reference emulator; only programs that execute undefined opcodes"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4361 — Length and effect of the undefined V30MZ opcodes

- **Question** — How long are the undefined V30MZ opcodes (`0x0F`, `0x63-0x67`, `0xF1`), what does `0xF1` do, and what happens for the undefined encodings of the opcode groups?
- **Why it matters** — A wrong length desynchronises the instruction stream after an undefined opcode. No licensed program is known to need them; test programs do.
- **What the references say** — The WSdev interrupt page says undefined opcodes and the coprocessor escapes act as no-operations and raise no exception (single-source). The `WSCpuTest` README lists `0x0F`, `0x63-0x67`, `0x9B` and `0xD8-0xDF` among the cases it tests and says `0xF1` is untested, possibly a mode-flag instruction (test-measured, lengths not stated in the README). Nothing documents `LEA` with a register operand, far `CALL` / `JMP` with a register operand, or `0xFE` / `0xFF` with an unused register field.
- **What the reference emulator does** — `single-source (Mesen2)`. The undefined opcodes, `0xF1` included, are one byte and one clock without effect. The escapes `0xD8-0xDF` read one more byte, whatever its value, and take one clock `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:568-578`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:812-815`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1847-2136`. `LEA`, `LDS`, `LES` and the far forms of `0xFF` with a register operand build an address from other register pairs: `BX+AX`, `BX+CX`, `BP+DX`, `BP+BX`, `SP+SI`, `BP+DI`, `BP+SI`, `BX+DI` for `rm` 0 to 7; encodings 2, 3 and 6 use the stack segment and the others the data segment `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:633-667`. `BOUND` with a register uses its value for both limits `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:580-593`. `0xF6` / `0xF7` with field 1 does nothing and reads no immediate `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:969-988`. `0xFE` with fields 2 to 6 works on words as `0xFF` does; field 7 does nothing `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:990-1055`. Shift operation 6 writes zero and keeps the flags `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:939-967`.
- **How it could be settled** — Read the per-opcode results of `WSCpuTest` on hardware; single-step each opcode followed by distinguishable bytes.
- **Current implementation choice** — As the reference (`crates/top-v30mz/src/cpu.rs`, `crates/top-v30mz/src/table.rs`).
