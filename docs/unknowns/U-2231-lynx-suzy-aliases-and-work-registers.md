---
system: lynx
component: "Suzy register decode"
question: "Which register aliases and holes are electrically driven, and which work registers expose the current phase after a sprite is interrupted?"
impact: medium
impact_note: "Aliases, unmapped reads and interrupted work registers"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2231 — Aliases, unmapped reads and interrupted work registers

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which register aliases and holes are electrically driven, and which work registers expose the current phase after a sprite is interrupted?

## Why it matters

Exact decode affects diagnostics and math triggers. Work-register reads can reveal the resumed data cursor.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:212–236,333–365,445–536,1645–1653,1843–1853,3337–3374) reads $FC40–$FC6F through the low window, gives named math writes additional effects and returns $FF for holes. The original appendix reserves several aliases. The same-author memio suite checks selected aliases (b583dc43d532d3c41563a6fa35420614fbcead89, memio/tests.s:228–410).

## How it could be settled

Sweep $FC00–$FCFF after different preceding bus values, separating writes and reads. Interrupt a sprite at each fetch, row and merger phase and sample TMPADR, SCBNEXT, PROCADR, VIDADR and COLLADR.

## Current implementation choice

Use the full Gearlynx mirror and fixed $FF for holes. Track the reference's pointers and keep VIDADR/COLLADR as writable work words without inventing per-pixel updates.
