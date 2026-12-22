---
system: md / pbc
component: "Slot selection"
question: "Which cartridge signal feeds PLA input I2 on 315-5342?"
impact: medium
impact_note: cartridge entry state
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0442 — Power Base Converter slot selection and cartridge entry

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which cartridge signal feeds PLA input I2 on 315-5342? What disables the boot overlay, which slot wins with both media inserted, and what bytes remain at $C000 and $DFFF?

## Why it matters

Software starts with a populated stack and may use $C000 as a memory-control shadow.

## What the references say

MacDonald's PLA investigation establishes the bootstrap's existence (hw-measured). FluBBa reports HL $E001, SP $DFFF, R $04 and $DFFF containing $06 at cartridge entry (single-source). One account puts $06 at $C000, whereas normal stack byte ordering places the high byte there. Card enable was untested in the cited setup. [PBC investigation](https://www.smspower.org/forums/14084-PowerBaseConverterInfo), [hardware notes §4](https://www.smspower.org/uploads/Development/smstech-20021112.txt). GPGX presets the three registers. `ref: Genesis-Plus-GX@2499cd3:core/genesis.c:363-375` (single-source).

## How it could be settled

On a named PBC board trace I2, select and write strobes. Sample both RAM locations at cartridge entry and repeat with a card and cartridge present.

## Current implementation choice

Use the reported register values, $00 at $C000 (mirrored at $E000) and $06 at $DFFF. Treat slot selection and entry RAM on other revisions as unknown.
