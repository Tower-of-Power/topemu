---
system: gamecom
component: "SM8521 register file"
question: "What do write-only registers, reserved addresses and undefined register bits read on the SM8521?"
impact: low
impact_note: "the core intercepts these addresses"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4426 — Write-only, reserved and undefined register reads on the SM8521

- **Question** — What do write-only registers, reserved addresses and undefined register bits read on the SM8521? (The control-register addresses and internal RAM size are settled below.)
- **Why it matters** — A program that reads a write-only register, reserved address or undefined bit may depend on the value returned.
- **What the references say** — Sharp's SM8521 data sheet settles the control-register addresses (`SYS` `0019h`, `SPH` `001Ch`, `SPL` `001Dh`, `PS0` `001Eh`, `PS1` `001Fh`, pp. 20 to 21; corroborated by SM8504/SM8506 p. 26) and the internal RAM size (`1,024 x 8` bits at `0000h..03FFh`, pp. 2, 20). It gives the whole register file with initial values and marks `URTT` and `SGDA` as write only and `URTR`, `URTS` and `WDT` as read only (note p. 32 header erroneously calls `WDTC` read only, contradicting p. 22 Fig. 9-3 R/W). It does not say what a write-only register, a reserved address or an undefined bit reads. MAME (commit `43299ee947b3`) returns the last value written for most of them.
- **How it could be settled** — A test program on a console.
- **Current implementation choice** — `Layout::SM8500_SERIES` holds the core's addresses. `top_sm8521::file::REGISTERS` has the initial values and the bits that read back. Undefined bits reset to zero, and a write-only register reads the last write.
