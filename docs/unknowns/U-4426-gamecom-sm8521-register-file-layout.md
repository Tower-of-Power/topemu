---
system: gamecom
component: "SM8521 register file"
question: "At which register-file addresses are PS0, PS1, SYS, SPH and SPL on the SM8521, and how large is its internal RAM?"
impact: low
impact_note: "the core intercepts these addresses"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4426 — Register-file layout of the SM8521

- **Question** — At which register-file addresses are PS0, PS1, SYS, SPH and SPL on the SM8521, and how large is its internal RAM?
- **Why it matters** — The core answers its control registers at fixed addresses; a wrong address corrupts the flags.
- **What the references say** — Sharp's SM8521 data sheet (pp. 20 to 22) gives the whole register file with the initial values, and marks URTT and SGDA as write only and URTR, URTS and WDT as read only. It does not say what a write-only register, a reserved address or an undefined bit reads. MAME (commit `43299ee947b3`) returns the last value written for most of them.
- **How it could be settled** — A test program on a console.
- **Current implementation choice** — `Layout::SM8500_SERIES` holds the core's addresses. `top_sm8521::file::REGISTERS` has the initial values and the bits that read back. Undefined bits reset to zero, and a write-only register reads the last write.
