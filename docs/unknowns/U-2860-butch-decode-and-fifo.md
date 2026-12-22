---
system: jaguar
component: "Butch bus decode and FIFO phase"
question: "Which byte lanes and mirrors decode, which accesses consume a FIFO entry, and what happens at empty/full or on a restarted seek? On Butch 1 and Butch 2, capture bus and serial strobes while reading both FIFO ports at byte, word and longword widths, across seek, empty and full."
impact: high
impact_note: "GPU transfer, register polling and marker alignment"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2860 — Butch bus decode and FIFO phase

- **Question** — Which byte lanes and mirrors decode, which accesses consume a FIFO entry, and what happens at empty/full or on a restarted seek?
- **Why it matters** — Boot markers and native GPU reads depend on word pairing and timely FIFO service.
- **What the references say** — Virtual Jaguar models a sequential stream with a post-seek word offset. MiSTer models a 16-entry FIFO half-full at eight, with read strobes controlling partial consumption. MAME maps fewer I/O aliases. See notes 1, 5 and 8. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — On Butch 1 and Butch 2, capture bus and serial strobes while reading both FIFO ports at byte, word and longword widths, across seek, empty and full.
- **Current implementation choice** — Use the documented register addresses, ordered 32-bit entries and separate nonempty/half-full flags. Keep the unverified VJ phase adjustment identified as reference behavior. The provisional FIFO keeps the oldest 16 pairs, discards incoming pairs while full, and returns zero on an empty read. In 32-bit mode a high-half read pops a pair and latches its low half. In 16-bit mode each halfword consumes one serial word. Ordinary data and FIFO aliases decode only at their listed offsets.
