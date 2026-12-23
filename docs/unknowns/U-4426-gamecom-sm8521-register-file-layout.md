---
system: gamecom
component: "SM8521 register file"
question: "At which register-file addresses are PS0, PS1, SYS, SPH and SPL on the SM8521, and how large is its internal RAM?"
impact: medium
impact_note: "the core intercepts these addresses"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4426 — Register-file layout of the SM8521

- **Question** — At which register-file addresses are PS0, PS1, SYS, SPH and SPL on the SM8521, and how large is its internal RAM?
- **Why it matters** — The core answers its control registers at fixed addresses; a wrong address corrupts the flags.
- **What the references say** — The Sharp data book memory map for the sibling parts puts SYS at `0019h`, SPH at `001Ch`, SPL at `001Dh` and PS0 at `001Eh`; the PS1 row was not legible. The same chapter gives `0010h..0017h` both to the port addressing mode and to the interrupt enable and flag registers. The SM8521 map was not read.
- **How it could be settled** — The SM8521 datasheet.
- **Current implementation choice** — `Layout::SM8500_SERIES` holds the sibling addresses with PS1 at `001Fh`. The layout is a parameter of the core, so the board can supply another.
