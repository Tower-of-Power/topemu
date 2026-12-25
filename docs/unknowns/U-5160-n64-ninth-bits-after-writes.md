---
system: n64
component: RDRAM
question: "Which ninth bits do writes by the processor and by the transfers leave, and what do writes in the EBus mode store?"
impact: medium
impact_note: "coverage and depth of pixels that a program wrote without the RDP, so edges in the picture"
filed_from: "[RDRAM module](../../crates/top-n64/src/rdram.rs) (ticket R-SPEC-IO)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5160 — Ninth bits after writes

## What is known

The N64brew wiki page *MIPS Interface* (community documentation, read
2026-12-24) says that the ninth bits seem to repeat the sign of each byte, and
asks for tests. ares and the software reference renderer instead give both
ninth bits of a halfword the lowest bit of that halfword. For a single byte
ares clears the bit at an even address and takes the lowest bit of the byte at
an odd one.

For the EBus mode the page gives the mapping of the four bits of a word, and
does not know what a write leaves in the normal eight bits.

## Current code path

`Rdram::store` in `crates/top-n64/src/rdram.rs` follows ares. A write in the
EBus mode stores the bytes as well as the ninth bits, also as in ares.

## How to settle

A program on the console that writes each size with the processor, and blocks
with each transfer, then reads the ninth bits in the EBus mode.
