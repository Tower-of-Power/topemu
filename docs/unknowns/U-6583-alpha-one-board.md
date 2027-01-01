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

## How it could be settled

Photograph the board and trace the changed connections, or compare with a recording of a cabinet.

## Current implementation choice

Follow [1], except for the flipped picture, where the layers stay together as on the M52.
