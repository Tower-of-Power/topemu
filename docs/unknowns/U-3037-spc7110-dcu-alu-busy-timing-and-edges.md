---
system: snes
component: "SPC7110 DCU / ALU"
question: "What are SPC7110 DCU (`$480C.7`) and ALU (`$482F.7`) busy durations, `$482F.0`/`$482E` side effects, unsigned multiply width, and signed `$80000000 / -1` overflow results?"
impact: medium
impact_note: "polling loops, math routines reusing `$4820–$4823`, and non-panicking signed edge cases"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3037 — SPC7110 DCU/ALU busy timing, `$482F`/`$482E` semantics, unsigned multiply width, and signed division overflow

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

What are the exact master-clock busy durations for SPC7110 decompression startup (`$480C.7`) and ALU multiply/divide (`$482F.7`), what sets and clears `$482F.0`, does writing `$482E` clear `$4820–$482D`, and what do real SPC7110 chips produce for unsigned multiplication with non-zero `$4822–$4823` and for signed division overflow (`$80000000 / -1`)?

## Why it matters

Polling loops reading `$480C` or `$482F`, math routines reusing `$4820–$4823` after 32-bit division without zeroing `$4822–$4823`, and edge-case signed arithmetic tests depend directly on these behaviours.

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/SPC7110/Spc7110.cpp:317-360,400-415`, pin `20ba206`) completes DCU startup, multiply, and divide synchronously with zero busy latency (`$480C.7 = 1` immediately, `$482F.7 = 0` immediately), sets `$482F.0 = 1` on multiply without clearing it on divide, does not clear `$4820–$482D` on `$482E` writes, and multiplies the full 32-bit dividend field instead of low 16 bits in unsigned multiply (`Spc7110.cpp:323`, an apparent implementation bug).
- ares (`ares/sfc/coprocessor/spc7110/spc7110.cpp:173-220`, `dcu.cpp:16-25`, `alu.cpp:1-83`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/spc7110/`, pin `8e80d2f`) assert busy for 20 master clocks on DCU start, 30 master clocks on multiply (also setting `$482F.0`), and 40 master clocks on divide, use 16-bit `$4820–$4821` for both unsigned and signed multiply, and do not clear `$4820–$482D` on `$482E` writes.
- MAME 0.289 (`src/devices/bus/snes/spc7110.cpp:1100-1495`, tag `mame0289`) clears `$480C.7` and `$482F.7` on read, clears `$4820–$482D` on `$482E` write (following older Fullsnes notes), and uses 16-bit operands for unsigned multiply.
- None of the references settle signed `$80000000 / -1` on silicon (C++ `int32_t / int16_t` invokes UB/SIGFPE on x86 hosts); Fullsnes (`fullsnes.txt:11012`) explicitly marks `-80000000h / -1` as `<unknown>`.

## How it could be settled

Run a timing and ALU edge-case test ROM on an `SHVC-LDH3C-01` or `SHVC-BDH3B-01` board polling `$480C`/`$482F` immediately after writes to `$4806`/`$4825`/`$4827`, testing unsigned multiply with `$4822–$4823 = $FFFF`, testing `$482E` write preservation, and observing `$4828–$482D` after signed `$80000000 / $FFFF`.

## Current implementation choice

Follow Mesen2's immediate completion (`$480C.7 = 1`, `$482F.7 = 0`, `$482F.0` latched on multiply) and `$482E` preservation (`single-source (Mesen2)`), adopt the consensus 16-bit multiplicand (`$4820–$4821`) for unsigned multiplication (`consensus` across ares/bsnes/MAME/Fullsnes), and return deterministic non-panicking quotient `$80000000` / remainder `$0000` for signed `$80000000 / -1`.
