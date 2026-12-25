---
system: saturn
component: "VDP2 VRAM access"
question: "What does VDP2 display for a plane whose VRAM cycle pattern is missing, late, duplicated or placed in a forbidden bank?"
impact: high
impact_note: "planes shown shifted or blank; homebrew and several commercial titles"
filed_from: "[VDP2](../../crates/top-vdp2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4820 — VDP2 display result of illegal VRAM cycle patterns

- **Question** — When the cycle pattern registers give a plane fewer accesses than its mode needs, place the character read too soon after the pattern name read, use an undefined access code, or put accesses in a bank the rotation plane owns, what appears: nothing, the plane shifted by some dots, or stale data? Does a CPU access outside a CPU slot wait or get lost?
- **Why it matters** — Software sets these registers by hand. Titles ship with patterns outside the documented rules and depend on what the chip does with them.
- **What the references say** — The VDP2 User's Manual gives the access codes, the number of accesses each mode needs and the allowed slot ranges (official for the rules, unknown for violations).
- **How it could be settled** — Plan ticket R-06: the reference emulator's handling; then a console program that sweeps patterns and captures the picture.
- **What the reference emulators do** — Both fetch only from the banks whose cycle pattern has the access. Both also shift the picture by one cell for some illegal character slots: to the left in the normal modes and to the right in the late slots. In the high-resolution modes a bitmap on the second VRAM chip moves by 8 bytes when its slots are out of phase with the first. One of them blanks a plane that has fewer character slots than its mode needs; the other does not (high for the bank rule, medium for the shifts).
- **Current implementation choice** — A plane reads names and characters only from the banks with the matching access; data from another bank reads as 0. `check_cycle_pattern` reports missing and forbidden slots, but the picture does not shift or go blank because of them.
