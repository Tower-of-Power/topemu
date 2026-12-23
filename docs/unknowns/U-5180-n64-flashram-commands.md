---
system: n64
component: Cartridge FlashRAM
question: "What are the command timings of the cartridge FlashRAM, and which manufacturer identifiers do games accept?"
impact: medium
impact_note: "saves of the titles that use FlashRAM; some check the identifier"
filed_from: "[Nintendo 64 hardware research](../research/n64/hardware.md) (section 8)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5180 — FlashRAM command timing and identifiers

## What is known

FlashRAM is driven by commands written to its address range (identify, erase, write, read). The research session did not read its documentation.

## Current code path

No FlashRAM code exists yet (plan ticket IO-16).

## How to settle

Ticket R-SPEC-JOY covers cartridge save hardware.
