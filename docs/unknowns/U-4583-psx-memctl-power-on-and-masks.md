---
system: psx
component: "memory control"
question: "What do the memory control registers hold at power-on besides the delays, and which undocumented bits does each one keep?"
impact: low
impact_note: "state before the firmware's first writes"
filed_from: "[Memory control specification](../../crates/top-psx/src/memctl.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4583 — Power-on values and writable bits of memory control

- **Question** — What do the memory control registers hold at power-on besides the delays, and which undocumented bits does each one keep?
- **Why it matters** — The first instructions of the firmware run before it writes these registers, so the power-on values decide their timing. Nothing else is known to depend on it.
- **What the references say** — `psx-spx` ("Memory Control") says that every region starts with the longest read and write delays, that bits 23..21 of a delay and size register are always zero, that the upper byte of a base register is fixed and that the upper half of the common delay register reads as zero. It gives no other power-on value (`doc (psx-spx)`).
- **How it could be settled** — Read every register before writing it, from a parallel-port ROM that runs before the firmware's initialisation.
- **Current implementation choice** — `MemoryControl::new` sets the longest delays and gives the firmware region a window of 512 KiB, because its first instructions run before any register is written (`inferred`). Every other field is zero. Bits documented as unknown are stored as written.
