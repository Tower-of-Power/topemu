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

PicoDrive, Genesis Plus GX and MAME place the T-5740 SPI pins at the Pier
Solar registers: `$A13009` D0 data in, D1 clock, D2 hold, D3 chip select, and
`$A1300B` D0 data out. The first two share their SPI code. Genesis Plus GX
drives the output at every `/TIME` read. No PCB was traced.

## How it could be settled

Identify the fitted part and trace the `/TIME`, byte strobe, data bus and
SPI pin transitions during one read and one write on a named revision.

## Current implementation choice

The hashes of the five known releases select `Mapper::PierSolar`, with that
wiring ([U-0168](U-0168-md-pier-solar-spi-protection.md)). Header selection
returns `NeedsProfile` for every other image with a T-5740 product code,
including images that declare parallel RAM.
