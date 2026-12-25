---
system: saturn
component: "VDP2 counters"
question: "At which bit does VCNT hold the line in the modes without double-density interlace?"
impact: medium
impact_note: "software that polls VCNT to wait for a line"
filed_from: "[VDP2](../../crates/top-vdp2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4822 — Position of the line number in VCNT

- **Question** — Without double-density interlace, does VCNT hold the line from bit 0 up, or from bit 1 up with bit 0 invalid?
- **Why it matters** — Software waits for a line by reading VCNT. The two readings differ by a factor of two.
- **What the references say** — VDP2 User's Manual ST-058-R2-060194, p. 24, table 2.4: line from bit 1 up, bit 0 invalid (official). Mednafen and Ymir both return the line from bit 0 up in these modes (reading of both sources), and both shift it by one in double density, as the manual says.
- **How it could be settled** — A console program that latches the counters at the vertical blanking interrupt in each mode and prints them.
- **Current implementation choice** — The line from bit 0 up, as both reference emulators.
