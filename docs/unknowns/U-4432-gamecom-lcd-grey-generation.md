---
system: gamecom
component: "SM8521 LCD"
question: "Does the panel hold each of the four grey levels steady, or does the controller make the middle levels by switching pixels between frames?"
impact: low
impact_note: "appearance only: grey tone, flicker and contrast range"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4432 — How the grey levels are made

- **Question** — Does the panel hold each of the four grey levels steady, or does the controller make the middle levels by switching pixels between frames?
- **Why it matters** — It decides whether a program that changes pixels quickly sees extra shades, and how the contrast wheel changes the picture.
- **What the references say** — Sharp's SM8521 data sheet (p. 2) describes the LCD controller as "black & white 4 gradations (interframe elimination)" and on p. 37 names pixel value `0` Black and `3` White, with the five-level scale `White, Gray3, Gray2, Gray1, Black`. MAME (commit `43299ee947b3`) maps the pixel values to fixed colours with the opposite polarity (`0` lightest, `3` darkest), using a five-entry palette for the four levels.
- **How it could be settled** — Photodiode or high-speed video of a console that shows each level, at several positions of the contrast wheel.
- **Current implementation choice** — The core outputs the shade index of each pixel and models no modulation. Tint and contrast belong to the presentation layer.
