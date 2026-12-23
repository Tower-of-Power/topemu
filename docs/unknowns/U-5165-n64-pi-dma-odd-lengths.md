---
system: n64
component: Peripheral interface
question: "How many bytes does a peripheral-interface DMA really transfer when the length is odd or the main-memory address is misaligned, and what do the registers read afterwards?"
impact: medium
impact_note: "some titles start transfers with odd lengths; a wrong count corrupts the bytes after the buffer"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5165 — Peripheral interface DMA with odd lengths

## What is known

The documentation says the length registers hold the count minus one, that bit 0 of the memory address is fixed at zero, and that misaligned transfers behave oddly. The exact rule was not confirmed from the page text in the research session.

## Current code path

`top-n64` holds the registers and no DMA.

## How to settle

Ticket R-SPEC-IO re-reads the peripheral interface page; a published test ROM for this DMA exists and decides.
