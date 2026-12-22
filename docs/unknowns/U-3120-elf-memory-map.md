---
system: a2600
component: "ELF address space and faults"
question: "What are the real capacities of text, data, rodata and stack, what happens on a store to flash and on an access outside any region, and what do RAM bytes hold at power-on?"
impact: low
impact_note: "oversized or faulty programs."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3120 — ELF address space and faults

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

What are the real capacities of text, data, rodata and stack, what happens on a store to flash and on an access outside any region, and what do RAM bytes hold at power-on?

## Why it matters

Capacities decide which programs load; the fault policy decides whether a stray pointer crashes, is ignored or silently works. Power-on contents decide uninitialised-read behaviour.

## What the references say

Hardware: 128 KiB SRAM (96 KiB buffer and 32 KiB for the system, as laid out in the firmware linker script), 64 KiB core-coupled RAM for `.bss`, an ELF held in a RAM buffer or in flash; the load buffer and the sections used in place decide where a store lands (`STM32F407VGTX_FLASH.ld`, `elfLib.c`; official, vendor source); what a store to flash or to an unmapped address does on the part was not checked. Stella: 1 MiB, 512 KiB, 512 KiB, 32 KiB, text writable except in strict mode, unmapped access logged except in strict mode. Gopher2600: 64 KiB of SRAM with a randomisable power-on state.

## How it could be settled

Read the hardware linker script and loader for the exact buffer sizes; read the STM32F407 reference manual for flash and bus-fault behaviour; test a stray store on hardware.

## Current implementation choice

The Stella map and capacities; stores to read-only regions ignored and counted; any other unmapped access a program fault; all RAM zero at power-on.
