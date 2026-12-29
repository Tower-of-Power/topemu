---
system: arcade
component: "CoJag host CPU interrupt wiring"
question: "Does CoJag 68EC020 autovector IPL6 or supply a CPLD vector, and are any other R3041 hardware IRQ lines wired?"
impact: high
impact_note: "host interrupt entry and vector dispatch"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6134 — 68EC020 IPL6 IACK mode and R3041 hardware IRQ lines

## Question

On the 68EC020 CoJag board (`A053538`+`A053448`), does the `XC7354` CPLD assert `/AVEC` (vector 30 / `$78`) or drive a board vector byte during an IPL6 interrupt acknowledge cycle? On the R3041 board (`A055451`), is TOM `INT1` the only external hardware interrupt wired (`IRQ4` / `IP6`), or are any other `IP2..IP7` inputs connected (e.g. watchdog, IDE, or R3041 `Compare`)?

## Why it matters

Retail Jaguar's TOM has no `/VPA` pin and supplies fixed vector `$40` on IPL2 (J). Using the wrong IACK response on 68EC020 jumps to the wrong exception handler, and missing an R3041 `IP` line breaks interrupt delivery.

## What the references say

M3 237–250 (`single-source (MAME)`) routes TOM `INT1` to `M68K_IRQ_6` on `cojag68k` and `INPUT_LINE_IRQ4` on `cojagr3k`. M1 1696–1713 installs `cpu_space_map` (vector `$40` on IPL2) only for retail `jaguar`, leaving `cojag68k` on default MC68EC020 autovectoring. No other host IRQ line is driven in M1/M3/M4.

## How it could be settled

Check `/AVEC` and `D7..D0` during IPL6 IACK in the `EC20X32` schematic (TM-405 Chapter 5) and check all six `INT[5:0]` pins on `79R3041` in the `A055451` schematic, or inspect the installed exception vectors in CoJag ROMs.

## Current implementation choice

No driver yet. `top-m68020` already supports both `autovector_interrupt()` and `vectored_interrupt(data, port)`; plan defaults to IPL6 autovector on 68EC020 and `IP6` (`IRQ4`) on R3041 pending confirmation.
