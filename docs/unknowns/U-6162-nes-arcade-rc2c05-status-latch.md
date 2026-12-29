---
system: arcade
component: "RC2C05 PPU I/O decay latch"
question: "Does reading $2002 on RC2C05-02..-04 refresh bits 4..0 of the internal PPU I/O decay latch with the driven chip ID?"
impact: low
impact_note: "open-bus reads of write-only PPU ports after reading $2002"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6162 — RC2C05 $2002 ID interaction with PPU I/O decay latch

## Question

On `RC2C05-02`, `RC2C05-03`, and `RC2C05-04`, when the PPU drives its fixed
5-bit identification code onto `D4..D0` during a `$2002` read, does that drive
refresh bits `4..0` of the PPU's internal dynamic I/O bus latch (visible on a
subsequent read of a write-only port such as `$2000`, `$2001`, `$2003`, `$2005`,
or `$2006`), or are the ID transistors wired outside the latch node?

## Why it matters

`top-ppu` models per-bit I/O latch refresh masks explicitly (`regs.rs:171`
refreshes only `0xE0` on retail `RP2C02` `$2002` reads). Knowing whether
`RC2C05` refreshes `0xFF` or `0xE0` settles exact open-bus behaviour for
homebrew and diagnostic test ROMs.

## What the references say

Neither NESdev (`N2`), MAME (`M3`), nor Mesen2 (`E1`) cites a hardware
measurement of write-only PPU port reads immediately following a `$2002` read
on an `RC2C05` die. On `RP2C02`, bits `4..0` are undriven during `$2002` reads
so only bits `7..5` refresh the latch (`hw-measured` in `S-NES-PPU`).

## How it could be settled

Write `$00` to `$2003`, read `$2002`, and immediately read `$2003` on a
physical `RC2C05-03` or `RC2C05-04` chip to observe whether bits `4..0` return
`$00` or the chip ID (`$1C`/`$1B`).

## Current implementation choice

No driver yet. Provisional model refreshes `0xFF` on `RC2C05` `$2002` reads
because the PPU actively drives all 8 data pins during the read.
