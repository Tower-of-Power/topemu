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
- **What the references say** — Not stated in what was read. Boards of the generation can end the transfer with an error (machine check) or let the read float.
- **How it could be settled** — Research ticket R-MAP; reference emulator comparison at boot milestone 1.
- **Current implementation choice** — Reads and writes to unknown regions end with a transfer error. Writes to ROM are ignored. Both are counted in `Memory::unanswered`.
