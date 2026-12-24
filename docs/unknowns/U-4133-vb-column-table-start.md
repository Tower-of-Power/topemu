---
system: vb
component: "VIP display"
question: "Which column table entries does the mirror servo select, and how does the start move?"
impact: low
impact_note: "brightness across the picture when software changes the repeat counts"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4133 — Column table start address

**Question** — `CTA` gives the entry of the leftmost four columns of each eye. The servo moves it while the console runs, by an unknown rule.

**Why it matters** — Software that writes its own repeat counts to change the brightness of single columns.

**What the references say** — Sacred Tech Scroll, sections "Column Table" and "CTA", read on 2026-12-24 (doc-verified): the chip prefers the middle 96 entries and the rest is room for the servo. Mednafen 1.32.1 (`src/vb/vip.cpp:1396-1410`): it starts at entry 255 and `CTA` reads `0xFFFF` (single-source).

**How it could be settled** — A test program that logs `CTA` on a console.

**Current implementation choice** — A steady mirror: both eyes start at entry 175, the first of the middle 96 counted from the left of the picture.
