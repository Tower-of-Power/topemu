---
system: marty
component: "DMA"
question: "How does the console treat the high byte of a DMA address, and which of the computers' 32-bit device addresses does it translate?"
impact: medium
impact_note: "CD or floppy transfers that land in the wrong place"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4710 — DMA addresses on the 24-bit map

**Question** — How does the console treat the high byte of a DMA address, and which of the computers' 32-bit device addresses does it translate?

**Why it matters** — CD or floppy transfers that land in the wrong place.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) translates a list of the computers' high addresses to their 24-bit places. the *FM TOWNS Technical Databook* (3rd ed.) covers only the 32-bit machines.

**How it could be settled** — A test that sends a sector to each candidate address and searches for it.

**Current implementation choice** — The reference emulator's list.
