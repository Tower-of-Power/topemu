---
system: arcade
component: "CPS-3 SS overlay"
question: "Which lanes and scroll, timing and flip fields drive the SS layer?"
impact: medium
impact_note: "The JoJo combo meter and text can move independently of the playfield."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5693 — CPS-3 SS overlay

## Question

Which lanes and scroll, timing and flip fields drive the SS layer?

## Why it matters

The JoJo combo meter and text can move independently of the playfield.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 345–346, 555–581, 1054–1084, 1313–1330, 1762–1787, 2156–2157] (single-source) describes even addresses but selects odd byte lanes in the big-endian map. It lists the values that the games program but draws with only one bit of the vertical scroll:

| Field | Standard | Wide |
|---|---|---|
| First dot of the picture (PPU 62) | 111 | 118 |
| Horizontal scroll (07/08) | -101 | -107 |
| First line of the picture (PPU 72) | 21 | 21 |
| Vertical scroll (10/11) | -24 | -24 |

With the screen flip the same list adds 128 to the horizontal and 288 to the vertical scroll.

## What the games show

Observed in savestates of `sfiii3n` and `jojoba` in the standard mode. The scroll is -101 in all of them. Text that belongs at the left edge is at map column 0. With vertical scroll -24 the text in use starts at map row 0, and with -280 at map row 256. A scroll that counts from the first visible dot cannot give this.

## How it could be settled

Trace SS SRAM strobes while displaying a numbered glyph grid. Vary row scroll by one, cross the page boundary and change screen flip and aspect. Check which ASIC drives SRAM.

## Current implementation choice

Column = dot since the sync + horizontal scroll - 10 + row shift. Row = line since the sync + vertical scroll + 3. Both wrap at 512.

- The constants -10 and +3 come from one timing only, the standard one. They are not measured.
- Wide mode is open. The same rule puts column 1 at the first dot, so either the picture starts one column late there or the constant depends on the dot clock.
- The SS timing fields 00..06 and 09..0F, the clock field 13 and the flip field 14 are stored and have no effect.
- The row shift comes from the entry of the row above, as in [D]. All its 16 bits take part, where [D] uses the low byte.
