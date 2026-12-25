---
system: cd32
component: "68EC020 multiply and divide"
question: "What values do N, Z, and V take on 68EC020 word/long divide overflow, divide by zero, and aliased long multiply?"
impact: low
impact_note: "edge cases where Motorola PRM leaves condition codes or aliased write order undefined"
filed_from: "[68EC020 multiply and divide kernels](../../crates/top-m68020/src/kernel/muldiv.rs) (issue #3501)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4913 — Undefined flags and aliasing in 68EC020 multiply and divide

- **Question** — For `DIVU.W`, `DIVS.W`, `DIVU.L`, `DIVS.L`, `DIVUL.L`, and `DIVSL.L`, the Motorola manuals leave `N` and `Z` undefined on quotient overflow and `N`, `Z`, and `V` undefined on divide by zero (with `C` always cleared and `X` preserved). For 64-bit `MULU.L`/`MULS.L` with `Dh == Dl`, the stored result is undefined. What does real MC68EC020 silicon leave in `CCR` (especially `Z` on signed 64-bit divide overflow) and in the aliased destination register?
- **Why it matters** — A test program or software checking condition codes after a trapping or overflowing divide, or reusing the same register for both halves of a wide multiply, could observe different bits if silicon diverges from the reference emulator.
- **What the references say** —
  - Motorola *M68000 Family Programmer's Reference Manual* (Rev. 1, pp. 4-92 to 4-99 and 4-135 to 4-140): marks `N`/`Z` undefined on overflow, `N`/`Z`/`V` undefined on divide by zero, and aliased wide multiply results undefined (`official`).
  - WinUAE at `07491870b61a20a4b6febf977dacbc2bec25437e` (`newcpu_common.cpp`, 68020 profile): specifies concrete bit patterns for word and long divide-by-zero and overflow (except `Z` on signed 64-bit divide overflow, which is unresolved), and writes the high half last on aliased wide `MULx.L` (`single-source`).
- **How it could be settled** — Run a targeted test program on a real MC68EC020 (or CD32 console) sweeping divide-by-zero, overflow, signed 64-bit overflow, and `Dh == Dl` wide multiplies, logging `CCR` and destination registers.
- **Current implementation choice** — `crates/top-m68020/src/kernel/muldiv.rs` follows the WinUAE 68020 profile for the defined undefined-flag bit patterns, preserves incoming `Z` on signed 64-bit divide overflow, and provides `apply_mul_l` writing the high half last when `high == low`.
