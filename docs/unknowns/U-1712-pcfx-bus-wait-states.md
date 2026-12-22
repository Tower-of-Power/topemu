---
system: pcfx
component: bus timing
question: "What does a bus access really cost on a PC-FX?"
impact: medium
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1712 — What does a bus access really cost on a PC-FX

- System — `pcfx`
- Impact — medium
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

What are the real wait states of each region and port, including write buffering, the per-line bus hold and the system-board wait registers?

## Why it matters

Game speed, raster-timed writes and test-program cycle counts depend on them.

## What the references say

- The pinned reference adds only the table in the specification: DRAM page miss +3, ROM +2, chip ports +4/+2, apertures +4/+2 (`single-source (Mednafen)`); the DRAM and ROM figures also match the gate-array manual (`official`). Its own source comments that the port write wait may stand in for a buffered 4-clock wait.
- The board manual describes a normal I/O write of 6 cycles with a one-entry write buffer that frees the CPU after 2 cycles when empty (`official`).
- PCFXemu records console measurements: a hold of about 22 clocks once per scan line that stalls DRAM stores, cache-off fetches, timer reads and `HuC6272` read data; posted I/O writes near 6 clocks and reads near 7.5; a slower timer read; system-board registers at ports 0D00 (refresh mask) and 0D40 (extra I/O wait states) (`hw-measured`, one project).

## How it could be settled

Time timer-bracketed loops on a console for each region and port, with the cache on and off.

## Current implementation choice

Implement the reference table only. Ports 0D00-0DFF read 0 and ignore writes.
