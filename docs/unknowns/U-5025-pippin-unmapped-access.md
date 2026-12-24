---
system: pippin
component: "Pippin board bus"
question: "What does the board do for an access no device answers, and for a write to ROM?"
impact: medium
impact_note: "the ROM probes for devices by touching their addresses"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5025 — Unmapped accesses

- **Question** — What does the board do for an access no device answers, and for a write to ROM?
- **Why it matters** — The ROM probes for devices by touching their addresses.
- **What the references say** — DingusPPC `82aa59be` returns all ones for a data read that nothing answers, drops the write, and stops at an instruction fetch (`cpu/ppc/ppcmmu.cpp:800-910`, `1230-1240`). A configuration read of an absent device returns all ones too. Boards of the generation can also end the transfer with an error (machine check).
- **How it could be settled** — Research ticket R-MAP; reference emulator comparison at boot milestone 1.
- **Current implementation choice** — As the reference: ones for a data read, dropped writes, an error for a fetch. Writes to ROM are ignored. All are counted in `Memory::unanswered`.
