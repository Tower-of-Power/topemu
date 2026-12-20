<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1001 — Transient memory sizing decode

- **Question** — How do MADAM memory-configuration writes temporarily place and mirror fitted banks during ROM memory discovery?
- **Why it matters** — Boot ROM memory tests and RAM-size reads can look correct after startup while having taken a different initialization path.
- **What the references say** — Portfolio headers describe selectable bank sizes (official). Opera uses a fixed fitted layout; MAME lets an oversized declaration mirror a fitted bank and moves VRAM after the declared DRAM. The FZ-1 BIOS notes report a size-register write (single-source per observation). Pinned citations are in the [board spec](../../crates/top-core/src/tdo/board.rs).
- **How it could be settled** — Under diagnostic control, write plausible size configurations and use distinct patterns at the first word of each declared MiB to detect aliasing. Record ROM cold-boot configuration changes.
- **Current implementation choice** — The board module is a documentation stub. Use the documented stock layout and Opera's stock configuration readback for the retail reference.
