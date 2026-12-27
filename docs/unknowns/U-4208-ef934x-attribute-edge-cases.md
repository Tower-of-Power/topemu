---
system: odyssey2
component: "Thomson EF9340 / EF9341"
question: "How do real EF9340/EF9341 chips handle double-height/width parity, attribute bit 3 flash polarity, illegal codes, the RES pin and R bit 5 (TL)?"
impact: medium
impact_note: "edge-case rendering of text attributes and reset behaviour"
filed_from: "[EF9340/EF9341 specification](../../crates/top-ef934x/src/lib.rs) (issue #2882)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4208 — EF9340/EF9341: attribute, illegal code and reset edge cases

- **Question** — On real EF9340/EF9341 silicon: (1) how does double-height (`A.b4`) slice scaling and `h_parity` interact with `Y0` 2× zoom and mixed normal/double-height rows; (2) how does double-width (`A.b5`) pairing behave across delimiters and end-of-row; (3) is attribute bit 3 (`A.b3`) active-low flash (steady when set) on EF9340; (4) what do illegal graphic codes (`A.b7 = 1`, `B & $E0 == $80`) and unused `M` opcodes (`$C0`/`$E0`) do; and (5) what registers and outputs does the `RES` pin reset and what does `R.b5` (`TL`) select?
- **Why it matters** — Games or terminals mixing double-height, double-width, flashing, delimiters or hardware reset could render corrupted rows or wrong flash states if edge-case rules diverge from silicon.
- **What the references say** — [MAME's `ef9340_1.cpp`](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/ef9340_1.cpp) treats `A.b3 = 1` as steady (no flash), outputs `$FF` for illegal graphic codes, ignores `M & $E0` values `$C0`/`$E0`, leaves `RES` unimplemented as a TODO, and ignores `R.b5` (`single-source (MAME)`). Secondary summaries of the later EF9345 sometimes describe different bit polarity for flash.
- **How it could be settled** — Cross-checking the full EF9340/EF9341 data sheet timing and attribute tables and running a test cartridge on a Videopac+ G7400.
- **Current implementation choice** — `top-ef934x` follows the pinned reference (`single-source (MAME)`) for `A.b3`, double-height/width parity, illegal codes and unused `M` opcodes, stores `R.b5` without altering scanline output, and clears all state on `reset()`.
