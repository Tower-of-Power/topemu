---
system: intv
component: "PAL and SECAM models"
question: "What are the line count, cycles per line, access-window lengths and palette of the PAL and SECAM consoles, and how do the PAL-M licensed models differ?"
impact: medium
impact_note: "the PAL machine profile"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4305 — PAL and SECAM models: pal secam timing and palette

- **Question** — What are the line count, cycles per line, access-window lengths and palette of the PAL and SECAM consoles, and how do the PAL-M licensed models differ?
- **Why it matters** — The PAL machine profile.
- **What the references say** — The write-ups agree on a 4 MHz crystal and a 1 MHz machine cycle. 312 lines of 64 cycles is the consistent reading; the Intellivision Wiki states that the PAL interrupt timing is unknown. The STIC data sheet gives a different frame size for the PAL part.
- **How it could be settled** — Measure the interrupt period and the access windows on a PAL console; photograph or capture the palette.
- **Current implementation choice** — NTSC is the only profile enabled at first. The PAL profile uses 312 × 64 cycles, takes its windows and request lengths from the reference emulator, which marks them as guesses, and is marked provisional. PAL-M models run the NTSC profile.
