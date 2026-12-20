<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1000 — Reset ROM overlay decode

- **Question** — Which low-address reads mirror ROM at reset, which write drops the overlay, and does that store reach RAM?
- **Why it matters** — Determines the reset vector and when the firmware can first write RAM.
- **What the references say** — The Opera Hardware Specification pp. 20–21 describes a ROM shadow over the low decode and a low-address write to remove it (official). Pinned Opera shadows 48 MiB and forwards the first DRAM write. MAME shadows 2 MiB and consumes the triggering write (single-source per model). Pinned citations are in the [board spec](../../crates/top-core/src/tdo/board.rs).
- **How it could be settled** — Capture address, write strobes, ROM select and RAM strobes through cold and warm reset. Compare stores at the first and last fitted bank and just outside DRAM.
- **Current implementation choice** — The board module is a documentation stub. Use the pinned Opera overlay behavior as the comparison contract pending bus evidence.
