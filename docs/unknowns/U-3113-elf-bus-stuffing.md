---
system: a2600
component: "ELF bus stuffing"
question: "How exactly does the cartridge force a write byte onto a bus the 6507 is also driving: OR or replace, which register opcode does the hardware choose, which lines can it force, and what does the start-up calibration measure?"
impact: high
impact_note: "the value of every stuffed write and the registers after it."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3113 — ELF bus stuffing

- System — `a2600`
- Impact — high
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

How exactly does the cartridge force a write byte onto a bus the 6507 is also driving: OR or replace, which register opcode does the hardware choose, which lines can it force, and what does the start-up calibration measure?

## Why it matters

`vcsWrite3` and `vcsWrite4` are the fastest way to write a TIA register and a large share of ELF kernels use them. A wrong policy changes the value a TIA register receives when a program breaks the precondition (A, X and Y loaded by the three `ForBusStuff2` calls), and changes what the 6507's registers hold afterwards.

## What the references say

Hardware: a calibration pass of about a dozen frames finds, line by line, which bits the cartridge can force low and which high, builds masks for A, X and Y, then chooses `STA`, `STX`, `STY` or `SAX` per value and drives only the bits that need it (`vcsLib.c`; official, vendor source). Stella skips the calibration, loads zero into A, X and Y, always queues `STA` and ORs the stuffed byte into the data bus. Gopher2600 skips it too, loads `$FF` masks, picks an opcode from a table built with zero correction masks and replaces the byte on the bus with the stuffed one (`memory.go:195-198, 216-219`; single-source).

## How it could be settled

A logic capture of the data bus during `vcsWrite3` with values that the cartridge cannot force; a test ROM that reads back the TIA/RIOT write-port effect; the hardware calibration result log from a PlusCart.

## Current implementation choice

Stella's contract: opcode `$85` (`$8D` for `vcsWrite4`), masks 0, OR with the bus. No calibration. A precondition-breaking program gets the stuffed byte ORed with the register.
