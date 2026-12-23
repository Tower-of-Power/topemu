---
system: psx
component: "CPU coprocessor 0"
question: "Which SR bits does the core store, what do registers 16 to 31 read, and does PRID differ between CPU package revisions?"
impact: low
impact_note: "debugger display and firmware probes"
filed_from: "[CPU specification](../../crates/top-r3000/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4500 — Coprocessor 0 details that vary or are undocumented

- **Question** — Which of the defined `SR` bits are really stored, what coprocessor-0 registers 16 to 31 return, whether a write to an absent register traps, and whether `PRID` is `0x0000_0002` on every package revision.
- **Why it matters** — Firmware and test programs read these registers; a wrong value shows in the debugger and in CPU test suites, not in ordinary titles.
- **What the references say** — The community specification gives `PRID` for one late package only and calls registers 16 to 31 garbage (`doc`). The family manuals describe the R3000A registers, not this core's reduced set.
- **How it could be settled** — A test program that writes all ones and all zeros to each register and prints the read-back, run on an early and a late console.
- **Current implementation choice** — `SR` keeps every bit the register map defines, registers 16 to 31 read zero, writes to absent or read-only registers are ignored, `PRID` is `0x0000_0002`.
