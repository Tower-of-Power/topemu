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
- **What the references say** — MAME `43299ee9` has an Am29F010 at `0x40000000`, one byte in the top lane of each 32-bit word, with the eight data lines in reverse order (`src/mame/apple/pippin.cpp:21-24`). DingusPPC `82aa59be` has no flash. ClassicMac `980eb68d` has the same chip, address, lane and order of data lines as MAME, and is later; it states no source, so the two may be one. Its erased state is `0xFF`, with erase blocks of 16 KB. Apple's technical notes, as reproduced on a wiki, call the storage 128 KB of non-volatile RAM: 8 KB for the system software and 120 KB for titles, shown as a small HFS volume with one level of folders. Another chapter calls it a flash chip on the main board with room for 120 KB. The notes do not say where in the chip the 8 KB are.
- **How it could be settled** — Board photographs; the code of the ROM that programs the chip.
- **Current implementation choice** — As MAME: `top-machine-pippin` puts the chip on the top lane with its data lines reversed (`flash.rs`). The other lanes read ones. The chip keeps its power through a reset and after power off. The image for a save file has the bytes and the bits in the order of the chip.
