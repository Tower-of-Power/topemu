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

- **Question** — What do write-only fields, version and unused byte lanes return? Which monitor reads clear the loop flag? Does slot offset `28` bit 6 suppress all three attenuations? How are simultaneous, nested and level-zero requests handled?
- **What the references say** — [R-04 register audit](../research/dc/aica.md#register-audit) and [interrupt service](../research/dc/aica.md#interrupt-service) distinguish Sega §8.4.5 (`official`) from driver evidence. KallistiOS uses byte writes and services FIQ. Flycast latches the lowest numbered active source even at level zero until acknowledgement, and bypasses total level, amplitude envelope and amplitude modulation together (`single-source`).
- **Current implementation choice** — The chip returns zero for write-only fields and version. ARM byte stores update one register byte. The highest nonzero enabled level stays latched until acknowledgement. The mixer still applies all three attenuations.
- **How it could be settled** — A probe driver on a console that writes and reads each register in both widths, and one that raises a source of a higher level inside a handler.
