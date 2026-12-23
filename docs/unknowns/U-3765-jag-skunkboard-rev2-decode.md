---
system: jag
component: "Skunkboard CPLD"
question: "How do Skunkboard revisions 2 and 3 decode CPLD commands, which flash bytes appear at $C00000 in 6 MiB mode, what are the bank and mode after a console reset, and what does a byte write do on any revision?"
impact: medium
impact_note: "6 MiB programs and unusual command writes"
filed_from: "[Skunkboard](../../crates/top-cart/src/skunkboard.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3765 — Skunkboard revision 2 and 3 command decode

- **Question** — How do Skunkboard revisions 2 and 3 decode CPLD commands, which flash bytes appear at $C00000 in 6 MiB mode, what are the bank and mode after a console reset, and what does a byte write do on any revision?
- **Why it matters** — Programs of up to 6 MiB read the upper window. A wrong bank order there breaks them.
- **What the references say** — The published logic covers revision 1 only, which has one bank and no 6 MiB mode (`official`). It has no byte strobes, so the effect of a byte write is not stated for any revision. The board firmware and the library show the commands `$4003`, `$4BA0` and `$4BA1`, and say that the 6 MiB mode disables reads from the USB controller (`official` for the use). The firmware selects bank 0 with the 6 MiB mode, and calls a non-empty start of bank 1 that is not its own firmware probably part of a 6 MiB ROM, so the lower half of bank 1 is the likely content of the upper window.
- **How it could be settled** — Read a marked flash through both windows in each mode and bank on a real board, then write command values with other bits set, and single bytes on every revision.
- **Current implementation choice** — In `skunkboard`: full 16-bit match for the known commands, bank 0 plus the lower half of bank 1 in 6 MiB mode, and mode and bank kept across a console reset. Byte writes have no effect.
