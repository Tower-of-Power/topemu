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
- **What the references say** — The Sharp data book memory map for the sibling parts and MAME (commit `43299ee947b3`) agree on SYS at `0019h`, SPH at `001Ch`, SPL at `001Dh` and PS0 at `001Eh`; MAME gives PS1 at `001Fh`, the row that is not legible in the data book copy. MAME lists the peripheral registers up to `007Fh` and puts RAM at `0080h..03FFh` with nothing from `0400h` to `0FFFh`. For most peripherals it returns the last value written, so the read value of a write-only or reserved register is not known.
- **How it could be settled** — The SM8521 datasheet.
- **Current implementation choice** — `Layout::SM8500_SERIES` holds the shared addresses. The register map is in the `top-sm8521` header.
