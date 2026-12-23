---
system: saturn
component: "Address decode"
question: "What do reads of unmapped and write-only addresses return on the Saturn buses, and how far does each device mirror?"
impact: medium
impact_note: "software that reads write-only registers; stray pointers"
filed_from: "[address decode](../../crates/top-saturn/src/map.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4801 — Unmapped reads, write-only reads and mirror extents

- **Question** — What value does an SH-2 read get from an address with no device, from a write-only register of the SCU, VDP1, VDP2 or SMPC, from the even bytes of the SMPC and backup RAM windows, and from an empty cartridge slot? Is the area above work RAM low a mirror of it? How far do the VDP, SCSP and SCU windows repeat?
- **Why it matters** — Software that reads back a write-only register, or runs off the end of a buffer, behaves by what the bus returns.
- **What the references say** — The Saturn Overview Manual gives the memory map by window; the chip manuals mark registers as read or write only. None states the value of an undriven read or the mirror sizes inside a window (unknown).
- **How it could be settled** — The reference emulator's choices (research ticket R-04); a console program that reads each window at its edges and each write-only register after known bus traffic.
- **Current implementation choice** — The decode reports such addresses as unmapped and the chip crates return no value for write-only registers; the board will decide the value in one place (plan ticket BRD-03).
