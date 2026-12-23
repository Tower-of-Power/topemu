---
system: odyssey2
component: "Intel 8244 / 8245"
question: "What RGB values represent the sixteen colours (eight hues at two luminance levels) of the 8244 on an NTSC set and of the 8245 on a PAL or RGB set?"
impact: low
impact_note: "the exact tint of every colour"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4185 — Reference colour values for both chips

- **Question** — What RGB values represent the sixteen colours (eight hues at two luminance levels) of the 8244 on an NTSC set and of the 8245 on a PAL or RGB set?
- **Why it matters** — It changes the look, not the behaviour. Screenshots and golden pictures pin whatever table is chosen, so the table should be chosen once.
- **What the references say** — the archived homebrew developer documentation (Gust) names the hues, the two luminance levels and the two bit orders (red low for sprites and characters, blue low for grid and background). No documentation-class source read gives measured values for either chip.
- **How it could be settled** — Capture of a colour-bar test program from the composite output of an NTSC console and the RGB output of a later European model.
- **Current implementation choice** — No palette in the tree yet. The picture tickets take the reference emulator's table and record it as provisional.
