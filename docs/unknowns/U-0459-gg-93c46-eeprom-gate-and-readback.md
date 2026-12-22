---
system: gg
component: "Serial EEPROM"
question: "Which signal exposes the GG 93C46 at $8000, does control bit 7 reset the interface, and who drives data bits 7–3 on a read?"
impact: medium
impact_note: cartridge saves
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0459 — Game Gear serial EEPROM enable and readback

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which signal exposes the GG 93C46 at $8000, does control bit 7 reset the interface, and who drives data bits 7–3 on a read?

## Why it matters

Serial EEPROM software can read back a different byte even with the same serial data-out level.

## What the references say

GPGX selects the serial interface for reads and writes when bit 3 of $FFFC is set. Bit 7 resets the interface. Read bits 7–3 are zero, bit 2 reports chip select, bit 1 is high, and bit 0 reports serial data-out. `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:2275-2325`, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_93c.c:245-248` (single-source). MiSTer accepts serial-line writes at $8000 and exposes the read interface whenever either chip select is active or the mapper window is enabled. Its five high read bits retain the corresponding bits of the last serial-port write. `ref: mister-sms@bb77fbd:rtl/cart_eeprom.vhd:81-123` (single-source).

## How it could be settled

On an identified board, vary chip select and window enable independently with different upper-bit patterns. Observe the bus and serial pins across a control reset.

## Current implementation choice

For explicitly selected EEPROM boards choose the mapper-enabled window, zero upper read bits and control-bit-7 reset. The competing read gate and bus drive remain open.
