---
system: arcade
component: "IDT 79R3041 COP0 and caches"
question: "Which IDT 79R3041 COP0 features (BusCtrl, PortSize, Config, Count/Compare) and I/D cache behaviours do CoJag R3041 games depend on?"
impact: high
impact_note: "top-r3000 R3041 generalization contract"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6133 — IDT 79R3041 COP0 registers and cache semantics on CoJag

## Question

Which fields of the IDT 79R3041-specific COP0 registers (`BusCtrl` reg 2, `Config` reg 3, `Count` reg 9, `PortSize` reg 10, `Compare` reg 11) and 2 KiB I-cache / 512 B write-through D-cache (including `SR.IsC`/`SR.SwC`, partial-word stores, and bus-width packing) are exercised by CoJag GUTS firmware and games?

## Why it matters

`top-r3000` currently implements only PlayStation's little-endian LSI CW33300 (4 KiB I-cache, no D-cache, PlayStation breakpoint COP0 registers). Generalizing `top-r3000` for CoJag requires knowing whether `Count`/`Compare` drives timer interrupts, whether `PortSize` or `BusCtrl` changes observable bus widths/waits, and how GUTS flushes caches around GPU/IDE DMA-like transfers into shared DRAM.

## What the references say

R3K (`official`) defines the 79R3041 2 KiB I-cache, 512 B write-through D-cache, 4-deep read/write buffers, fixed `+0x4000_0000` `kuseg` mapping, and COP0 regs 2/3/9/10/11. M6 10–12, 64–75, 254–257, 351–387 (`single-source (MAME)`) instantiates `R3041` with `PRId = 0x0700`, 2 KiB I-cache, 512 B D-cache, partial-word cache store, and registers COP0 `BusCtrl`/`Config`/`Count`/`PortSize`/`Compare` in state, while explicitly listing "R3041 features" as TODO (no active `Count`/`Compare` timer interrupt or `PortSize` packing logic implemented).

## How it could be settled

Inspect GUTS 2.06CJ / 2.07CJ / 2.02CJ reset and interrupt routines against the IDT79R3041 Hardware Reference Manual, and verify cache coherency and `Count`/`Compare` reads on hardware or trace captures.

## Current implementation choice

No driver yet. Plan R2 specifies full big-endian MIPS-I, `PRId = 0x0700`, 2 KiB I-cache, 512 B write-through D-cache, IDT `kuseg` translation, and readable/writable R3041 COP0 registers, gating timer/port-size side effects on hardware verification.
