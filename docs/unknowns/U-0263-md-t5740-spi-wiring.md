---
system: md
component: "T-5740 SPI"
question: "What are the register, lane, pin and part mappings?"
impact: medium
impact_note: "T-5740 saves"
---
# U-0263 — T-5740 SPI EEPROM wiring

- System: `md`
- Impact: **medium** — save access on T-5740 cartridge revisions

## Question

Which `/TIME` offsets, lane strobes and data bits carry SPI chip select,
clock, data in and data out? Which parts and reset behavior apply per PCB?

## Why it matters

The family identifier can prevent a stale header from selecting SRAM.
Serial save access still needs the actual cartridge wiring and chip.

## What the references say

[Cartridge spec X1](../../crates/top-cart/src/flash.rs)
identifies the product family, `/TIME` read and write paths and a
512 Kbit-class 25-series device (`single-source`). The specified evidence
gives no register or pin map for this board. Pier Solar's SPI wiring
applies to a separate profile.

## How it could be settled

Identify the fitted part and trace the `/TIME`, byte strobe, data bus and
SPI pin transitions during one read and one write on a named revision.

## Current implementation choice

Header selection returns `NeedsProfile` for the T-5740 product family,
including images that declare parallel RAM. No T-5740 SPI wiring is modeled.
