---
system: arcade
component: "Cubo CD32 expansion NVRAM"
question: "What chip, size, address mapping, and retention contract does the expansion NVRAM use on later Cubo CD32 boards?"
impact: medium
impact_note: "determines SaveDecl size, erased fill, and bookkeeping persistence"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6276 — Cubo CD32 expansion NVRAM

## Question

On Cubo CD32 revisions equipped with expansion NVRAM beyond Akiko's retail
1 KiB AT24C08-class I²C EEPROM, what part number, byte capacity, bus width,
address or serial protocol, and erased/power-on fill are used?

## Why it matters

Arcade bookkeeping, credits, high scores, and operator settings must persist
accurately across cold boots under ADR-0070 without corrupting or merging into
Akiko's retail 1 KiB EEPROM save file.

## What the references say

- **Retail CD32** (`R5`, `R12`, `consensus`): 1 KiB AT24C08-class I²C EEPROM
  connected to Akiko `$30`/`$32`, already modelled in `top-akiko/src/eeprom.rs`.
- **C5, C6, C8** (`single-source`): WinUAE 3.6.0 notes and MAME `cubo.cpp`
  update summaries explicitly report additional NVRAM (MAME notes mention
  8-bit NVRAM hookups) on Cubo CD32 hardware. Part number and exact size were
  not verified in the summaries reviewed here.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Read the part marking on an expanded Cubo CD32 PCB (and check whether it is
battery-backed SRAM, parallel NVRAM, or serial EEPROM/I²C), cross-checked
against pinned `cubo.cpp` and WinUAE Cubo code.

## Current implementation choice

No driver yet. Plan reserves a separate `SaveDecl` slot for expansion NVRAM
alongside the 1,024-byte Akiko EEPROM.
