---
system: a2600
component: "ELF start-up order"
question: "In which order do the hardware, Stella and Gopher2600 run the start-up of an ELF program (reset vector, overblank copy, init arrays, bus stuffing set-up, first NOP sled), and does it matter?"
impact: low
impact_note: "initialisers that call host functions."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3115 — ELF start-up order

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

In which order do the hardware, Stella and Gopher2600 run the start-up of an ELF program (reset vector, overblank copy, init arrays, bus stuffing set-up, first NOP sled), and does it matter?

## Why it matters

An initialiser that calls a host function enqueues 6507 bytes at a different place in the stream, and a program that counts frames from power-on sees different line positions.

## What the references say

Hardware: queue `CLD` at `$1000`, a byte at `$1FEF`, the reset vector; copy the overblank routine; run pre-init and init functions while the overblank routine executes; calibrate the bus if `vcsWrite3`/`vcsWrite4` are used; end the overblank; 1,024 NOPs; call `elf_main` (`vcsLib.c:115-131`, `cartridge_emulation_ELF.c:172-223`; official, vendor source). Stella queues the vector, the overblank copy, start and end, then 1,024 NOPs, and runs the init arrays and `elf_main` afterwards (`CartELF.cxx:735-782`). Gopher2600 streams the reset vector bytes and starts the first function on the first access to the reset address.

## How it could be settled

Capture the first few thousand cycles of a hardware start with an init function that calls a host function.

## Current implementation choice

Stella's order. A zero entry of an init array is skipped.
