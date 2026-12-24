---
system: pippin
component: "Pippin flash"
question: "How is the 128 KB flash wired, and how does the system software use it?"
impact: medium
impact_note: "saved data"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5080 — Flash storage

- **Question** — How is the 128 KB flash wired, and how does the system software use it?
- **Why it matters** — Saved games live there, and the save file of the emulator must hold the bytes in the order of the chip.
- **What the references say** — MAME `43299ee9` has an Am29F010 at `0x40000000`, one byte in the top lane of each 32-bit word, with the eight data lines in reverse order (`src/mame/apple/pippin.cpp:21-24`). DingusPPC `82aa59be` has no flash. No document was found.
- **How it could be settled** — Board photographs; the code of the ROM that programs the chip.
- **Current implementation choice** — Not decoded: `map::decode` returns `Region::Unknown`. The flash ticket of the board will follow MAME.
