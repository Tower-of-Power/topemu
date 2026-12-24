---
system: intv
component: "Power-on state"
question: "What do scratch RAM, system RAM, GRAM and the STIC registers contain at power-on?"
impact: low
impact_note: "titles or homebrew that read before writing"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4309 — Power-on state: power on memory state

- **Question** — What do scratch RAM, system RAM, GRAM and the STIC registers contain at power-on?
- **Why it matters** — Titles or homebrew that read before writing.
- **What the references say** — No documentation-class source read so far states the power-on contents. The Intellicart
  manual says its bank registers are undefined until written.
- **How it could be settled** — Dump the memories from a probe cartridge right after power-on on several consoles.
- **Current implementation choice** — Deterministic zero fill for the RAMs and GRAM, STIC registers zero, display disabled, as the Executive initialises everything it uses. Page-switched
  cartridge segments start on page 0, and the Intellicart bank registers with
  each range mapped to itself. No source read says whether the console reset button reaches the reset input of the sound chip. It is left out: the sound chip goes on.
