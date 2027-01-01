---
system: arcade
component: "Sega 315-5881 stream format"
question: "Where does a 315-5881 find the next block header after a plain block, and how does it choose the code tree in a line whose width is not a multiple of eight?"
impact: low
impact_note: "Streams with mixed block kinds or uncommon line widths"
filed_from: "[315-5881 specification](../../crates/top-sega-315-5881/src/lib.rs) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5849 — Sega 315-5881 block edges

## Question

1. A compressed block can end in the middle of a source word. A plain block
   follows it, and then a third block. Does the header of the third block start
   at a word of the source, like every other header?
2. The last seven bytes of a compressed line each have a code tree of their own.
   Does the chip select it by the distance to the end of the line, or by the low
   three bits of the column? The two agree when the width is a multiple of eight.

## Why it matters

A wrong answer corrupts every byte after that place, until the next stream.

## What the references say

`single-source`, at the revision of the
[pinned references](../research/naomi/README.md#references). The Flycast code is
the same work.

- MAME, `src/mame/sega/315-5881_crypt.cpp:789–831` (`enc_start`): a header takes
  its two top bits from the last word of a compressed block when that word has
  two or more bits left. A plain block does not clear this count, so the header
  after it takes two bits of a word from before the plain block. A comment there
  says that the rule came from what two games need.
- The same file, `:954–1020` (`line_fill`): the tree for the last seven bytes is
  the low three bits of the column, plus one. With another width, a code can
  give a run that passes the end of the line, and the loop there does not stop.

## How it could be settled

- Read a stream with a compressed block that ends with two or more bits left in
  its word, then a plain block and a third one, from a cartridge on a board.
- Do the same with a compressed block whose width is not a multiple of eight.
- A search of the streams that the games start can show if either case occurs.
  A game that shows correct data after such a place settles it too.

## Current implementation choice

Every header starts at a word of the source. The distance to the end of the line
selects the tree, so no run passes it. Both are the simplest rule that gives the
same result as the reference in all other cases.
