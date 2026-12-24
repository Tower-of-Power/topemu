---
system: dc
component: "AICA registers"
question: "What do write-only fields of the AICA read as, how do byte accesses of the ARM work, and does a higher interrupt replace the one that the ARM is handling?"
impact: low
impact_note: "sound drivers that read back registers or nest interrupts"
filed_from: "[AICA common registers](../../crates/top-aica/src/common.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5253 — AICA: details of register access

- **Question** — (a) What do the write-only fields read as, and which version number does `2800` give? (b) What does a byte access of the ARM do to a register? (c) Does the level in `2D00` change while the ARM handles an interrupt, and does a source of level 0 interrupt at all?
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §8.4.5 (official): marks each field as readable or writable, gives the main processor word accesses only, calls `2D00` "the number of the interrupt input", and says that writing 1 to bit 0 of `2D04` shows the end of the processing. §4.2.2 speaks of seven interrupts with priority levels. It does not name the ARM input that is used.
- **Current implementation choice** — `top_aica::common` reads write-only fields and the version as zero, latches the level until the ARM ends the interrupt, and takes level 0 as "no interrupt". `top_aica::arm_bus` changes one byte of a register on a byte store.
- **How it could be settled** — A probe driver on a console that writes and reads each register in both widths, and one that raises a source of a higher level inside a handler.
