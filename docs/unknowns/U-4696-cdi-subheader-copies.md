---
system: cdi
component: "disc interface"
question: "Which copy of the double-written subheader does the player use when the two copies differ?"
impact: low
impact_note: "only damaged or deliberately non-conforming sectors"
filed_from: "[CD-i sector format](../../crates/top-cdi/src/sector.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4696 — Subheader copies that differ

## Question

Which copy of the double-written subheader does the player use when the two copies differ?

## Why it matters

The subheader decides the form, the class and the channel of a sector. On a damaged disc, or
one mastered with differing copies on purpose, the choice changes which sectors reach the
audio decoder and the application.

## What the references say

*CD-i Full Functional Specification* (Green Book), chapter II, §4.5.1 says the four subheader
bytes are written twice for data integrity (official). The text read does not say how a player
uses the second copy. No datasheet of the disc interface chip is public.

MAME at `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
`src/mame/philips/cdicdic.cpp:627-678`, `:819-837` and `:1016-1036`, uses the
second copy for the file and channel tests, end of file, audio coding and
buffer selection. Both copies reach chip memory (single source).

## Current behaviour

`Subheader::copies` returns both copies for inspection. The CDIC follows the
reference for a sector delivered by the drive. The first copy stays in the
data buffer even when the second goes to the ADPCM buffer.

## How to resolve

Play a crafted disc whose copies differ on a real player. Vary one field at
a time and record both buffers, DBUF and the sector interrupt.
