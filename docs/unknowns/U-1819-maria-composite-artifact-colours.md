---
system: a7800
component: "MARIA composite artifact colours"
question: "What colour do unequal dots of one NTSC colour clock add?"
impact: low
impact_note: optional presentation filter
filed_from: "desktop app implementation (issue #699)"
---
# U-1819 — MARIA composite artifact colours

**Question** — What colour does an NTSC 7800 add when the two dots of one colour clock differ in luminance: how strong is it, at which phase against the palette hues, and do the other luminance steps add the same amount each?

**Why it matters** — In the 320 modes a dot is half a colour clock, so fine detail reaches an old television as colour. The presentation option has to choose a strength, a phase and an alignment.

**What the references say** — The [MARIA specification](../../crates/top-maria/src/lib.rs) gives the dot and colour-clock timing. It does not measure the composite signal of alternating dots. [U-1818](U-1818-maria-palette-calibration.md) covers the flat palette only.

**How it could be settled** — Capture the composite output of 320A patterns at every luminance pair, on a flat hue and on the background, from a calibrated NTSC console, and measure the decoded chroma against the colour burst.

**Current implementation choice** — An optional presentation filter, off by default and applied on NTSC only. Within each colour clock, taken to start on an even dot, the luminance difference of the two dots adds chroma to both: red by the whole amount, blue by its negative and green by a third of the negative, as the Atari 5200's filter does. Luminance is taken as linear in the four bits, and a full swing adds the 5200 model's largest red change. "Reversed" exchanges the two tints. Equal dots are never changed, and core output, savestates, movies and claims do not see the filter.
