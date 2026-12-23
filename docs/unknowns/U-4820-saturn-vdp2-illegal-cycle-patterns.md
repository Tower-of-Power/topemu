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
- **Current implementation choice** — The crate decodes the eight slots of each bank and marks undefined codes. No plane is drawn yet (plan tickets V2-04, V2-05).
