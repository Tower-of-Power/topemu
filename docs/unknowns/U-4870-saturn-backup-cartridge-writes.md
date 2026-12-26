---
system: saturn
component: "Backup RAM cartridge"
question: "Which byte lanes and transfer widths write a Saturn backup cartridge, including at the ID address?"
impact: medium
impact_note: "Save integrity under non-byte stores and writes to the last mirror"
filed_from: "[Cartridge census](../research/saturn/cartridges.md#slot-map) (issue #3007)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4870 — Backup cartridge write strobes

- **Question** — Does an aligned word store update the low byte, and can an even byte store update the same cell as its odd neighbour? Does the ID read overlay inhibit a write to the last mirrored cell?
- **Why it matters** — The wrong write rule can change a save even when the ordinary odd-byte reads look right.
- **What the references say** — Mednafen 1.32.1 accepts only odd byte stores, including the last CS1 address. Ymir also takes even byte stores and the low byte of word stores. Both handle the ID separately on reads (single-source per model, [M3–M4 and Y1, Y4](../research/saturn/cartridges.md#references)).
- **How it could be settled** — On a spare, empty 512 KiB cartridge with ID `21h`, use cache-through accesses. Seed two adjacent cells with distinct odd byte stores. Try even byte, word and long stores with distinct lane values, reseeding before each trial. Read both odd bytes after each store. Write a byte to `24FF_FFFFh` and check `240F_FFFFh` for the data and `24FF_FFFFh` for the ID. Restore the original cells and record the board revision and ASR0.
- **Current implementation choice** — CART-02 should follow Mednafen's odd byte rule pending measurement. The internal backup RAM is a separate device.
