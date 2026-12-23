---
system: psx
component: "memory control"
question: "What do the memory control registers hold at power-on, and which bits does each one keep?"
impact: low
impact_note: "state before the firmware's first writes"
filed_from: "[Memory control specification](../../crates/top-psx/src/memctl.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4583 — Power-on values and writable bits of memory control

- **Question** — What do the memory control registers hold at power-on, and which bits does each one keep? The documented values are the ones the firmware writes. The state before that, and the exact writable bits of each register, are not given.
- **Why it matters** — The first instructions of the firmware run before it writes these registers, so the power-on values decide their timing. Nothing else is known to depend on it.
- **What the references say** — `psx-spx` ("Memory Control") gives "usually" values per register and says bits 23..21 of a delay and size register are always zero. `doc (psx-spx)`.
- **How it could be settled** — Read every register before writing it, from a parallel-port ROM that runs before the firmware's initialisation.
- **Current implementation choice** — `MemoryControl::new` starts with zeros. Writes store every bit except bits 23..21 of delay and size registers, and bit 28 is write-one-to-clear.
