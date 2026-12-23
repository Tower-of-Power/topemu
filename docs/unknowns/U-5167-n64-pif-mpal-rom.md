---
system: n64
component: PIF firmware
question: "Do MPAL consoles carry a third PIF boot ROM, and what is its SHA-1?"
impact: low
impact_note: "MPAL support only"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5167 — MPAL PIF boot ROM

## What is known

The documentation read mentions an NTSC and a PAL boot ROM and says the region is fixed in it. It does not mention MPAL consoles.

## Current code path

`top-n64` defines the MPAL video clock and no firmware entry.

## How to settle

Ticket R-SPEC-PIF; a hash is recorded only from a dump.
