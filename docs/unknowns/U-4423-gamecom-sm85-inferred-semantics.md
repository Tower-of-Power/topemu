---
system: gamecom
component: "SM85CPU semantics"
question: "Which flags does each SM85CPU instruction change, and are the byte orders and edge rules this core assumes correct?"
impact: high
impact_note: "every conditional branch depends on it"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4423 — Flag results and other inferred semantics

- **Question** — Which flags does each SM85CPU instruction change, and which reading is right where the sources disagree?
- **Why it matters** — A wrong flag rule or byte order breaks control flow silently.
- **What the references say** — The Sharp data sheets define the PS1 bits and give no flag table per instruction. The SM8521 data sheet (`official`, SHA-1 `ddc2db232633a036daf5c2937f2ec6a848435a94`, pp. 9, 13, 14, 20, 54) confirms big-endian words in both register file and memory, general registers overlapping RAM at `0000h..007Fh`, and bit addressing `b` using `R`, `n(r)` and `DAp` (`FF00h..FFFFh`). On `n(r)` indexed addressing (issue #4347), Table 2 (p. 9) and Table 5 (p. 54) list `n(r)` (`n = 00h..FFh`, `r = R1..R7`) as targeting `Memory (0000h..00FFh) [byte]` — the same tables also list `R`, `RR`, `@r`, `(r)+` and `-(r)` as `0000h..00FFh`. By contrast, MAME (`single-source (MAME)`, commit `43299ee947b34307404b8c726a19cefd1357d1ad`, `src/devices/cpu/sm8500/sm85ops.h` `ARG_rmb` lines 37..42) adds the byte displacement and register value into a 16-bit effective address with no 8-bit mask, so the address can leave page zero (`0100h..01FEh`). MAME also gives a flag rule for each instruction, worked out without a processor manual. Four of its rules conflict with the definition of V as signed overflow or with its own other rules: ADC, ADDW and ADCW compute V with the subtract formula; INC and INCW set V when the value wraps to zero, and DEC and DECW when it wraps from zero; the pre-decrement mode through a byte register uses the old pointer in the arithmetic and move forms and the new one in `5A` and `5B`; the general registers are a separate memory, which a program cannot reach by address, while the data book says that they are RAM.
- **How it could be settled** — The SM8500 series instruction manual, or instruction tests on a console (for `n(r)`: read/write through `n(r)` with `n + r >= 100h` and check whether page zero wraps or `0100h..01FEh` is accessed).
- **Current implementation choice** — The MAME flag sets are used. V is signed overflow everywhere. Pre-decrement uses the new pointer. The registers are the RAM the data book describes. Neither the register window nor `n(r)` indexed addressing (`Sm85::through_register` in `crates/top-sm85/src/exec.rs`) is wrapped when it passes `00FFh`, keeping the MAME baseline because the disagreement on `n(r)` is not decidable without the instruction manual or hardware (issue #4347).
