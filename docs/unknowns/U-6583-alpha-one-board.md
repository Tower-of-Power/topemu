---
system: arcade
component: "Alpha One board changes"
question: "How does the board of Alpha One differ from the M52 in its decoding, star fields and flipped picture?"
impact: medium
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6583 — Alpha One board changes

## Question

How does the board of Alpha One differ from the M52 in its decoding, star fields and flipped picture?

## Why it matters

Decides where the stars and the sprites are, and which part of the text scrolls.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `m52.cpp:314-368,582,634-646,972-979,1140-1150` (single-source) doubles the sprite list
and the height of the background images, and lets three quarters of the text scroll. It asks
whether the board has these changes, and calls the arrangement of the star ROMs unclear. In a
flipped picture it moves the text, the stars and the sprites by different distances. It does not
know whether the work RAM has 4 KiB or repeats 2 KiB.

The program of the set `alpha1v` reads 7107h in its third instruction, after the 28 KiB that the
set fills, and jumps to 62E0h when bit 0 is high. The bytes there are not a routine, so a working
board must answer with bit 0 low. What answers, an empty socket or another device, is not known.

The same source draws the longer sprite list in groups whose lower end it computes from 8 bits of
the offset (`m52.cpp:515-518,591-592`). The result is that the last 80 sprites overlap as one group,
with the first in front. This may be a side effect of code written for 64 sprites. In the one list
of `alpha1v` that was read, during play, the last three parts of 128 bytes hold the same kinds of
objects in the same places. A board could thus also show each part on its own part of the screen.

## How it could be settled

Photograph the board and trace the changed connections, or compare with a recording of a cabinet.

## Current implementation choice

Follow [1], except for the flipped picture, where the layers stay together as on the M52. Reads of
7000h to 7FFFh return 0.
