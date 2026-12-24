---
system: vb
component: "Display brightness"
question: "How do the LED and the eye respond to the lit time?"
impact: medium
impact_note: "every picture"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4126 — Brightness registers to emitted light

**Question** — The lit time of each pixel is settled: the documentation gives the units, the repeat count and the cut at the end of the column time, and the reference gives one pulse train shared by the three levels. How the lit time maps to perceived brightness is not.

**Why it matters** — The shades of every picture.

**What the references say** — Sacred Tech Scroll, read in full on 2026-12-24 (doc-verified): brightness stops rising at about 128 units. Mednafen 1.32.1 (`src/vb/vip.cpp:170-222`): the same limit of the train at 255 units for every column, whatever the column table says, and a selectable colour curve.

**How it could be settled** — A light sensor on a console with a test pattern.

**Current implementation choice** — `top_vip::light` gives the lit time in units of 5 ns, linear and without a perceptual limit. The curve belongs to the presentation.
