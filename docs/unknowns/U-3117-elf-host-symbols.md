---
system: a2600
component: "ELF host symbols"
question: "Which host symbols must exist beyond the hardware table, what do `ColorLookup`, `vcsNop3`, `vcsPokeRomByte`, `vcsSetNextAddress` and `__aeabi_memcpy` do, which random range does `randint` return, and which type does PAL60 map to in `ColorLookup`?"
impact: medium
impact_note: "which images link."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3117 — ELF host symbols

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Which host symbols must exist beyond the hardware table, what do `ColorLookup`, `vcsNop3`, `vcsPokeRomByte`, `vcsSetNextAddress` and `__aeabi_memcpy` do, which random range does `randint` return, and which type does PAL60 map to in `ColorLookup`?

## Why it matters

A title that links a symbol the table lacks is refused (the contract is the hardware's), but a title built against an emulator's table would need the extra names. `ColorLookup` is exported by both emulators and not by the hardware firmware read.

## What the references say

Hardware table: `memset`, `memcpy`, `ReverseByte`, the `vcs*` functions, `randint`, the four non-volatile storage stubs and the GPIO pointers (`cartridge_emulation_ELF.c:28-97`; official, vendor source). Stella adds `ColorLookup` and not `vcsRead6`. Gopher2600 adds `ColorLookup`, `vcsNop3`, `vcsPokeRomByte`, `vcsSetNextAddress`, `SnoopDataBus`, `__aeabi_memset`, `__aeabi_memcpy`. Stella and Gopher2600 return a 32-bit random word; the hardware calls C `rand`. For PAL60 Stella selects the PAL colour table and Gopher2600 the NTSC one.

## How it could be settled

Search released ELF images for undefined symbols; read the firmware history for `ColorLookup`.

## Current implementation choice

All hardware symbols plus `ColorLookup` (extension; PAL60 uses the NTSC map). `randint` returns `0..=$7FFF_FFFF` from a seeded deterministic generator. The Gopher2600-only names are not exported.
