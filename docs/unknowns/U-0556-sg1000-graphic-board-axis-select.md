---
system: sg1000 / sc3000
component: "SG-1000 Graphic Board"
question: "Which level of the axis select bit chooses the horizontal axis?"
impact: medium
impact_note: "the wrong level exchanges X and Y, and the board cannot be used for drawing"
filed_from: "[Graphic Board specification](../../crates/top-cart/src/sms/tablet.rs) (issue #257)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0556 — Axis select level of the Graphic Board

## Question

Does a write with bit 0 = 0 to `$6000` select the horizontal or the vertical axis?

## Why it matters

With the wrong level the two coordinates are exchanged.

## What the references say

- [SMS Power! article on the board](https://www.smspower.org/Articles/TerebiOekaki), "Technical facts": bit 0 of `$6000` selects the axis. The article does not say which level selects which axis. `single-source` for the bit.
- MAME: the code returns the horizontal position after a write of 1 and the vertical position after a write of 0 (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:613-627`). The comment above it says the opposite (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:593`).
- MEKA: the result of the code is the same, 1 for horizontal and 0 for vertical (`ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:67-98`, with the definitions in `tvoekaki.h:17-22`). Its comment also says the opposite.
- The code of both agrees, and both also add an offset to the vertical value only. The comments and the shared history of the two weaken this: `single-source`, against the choice here.

## How it could be settled

Run the drawing cartridge with its board, or read how its program uses the two values: the one that it turns into a row of the pattern table is the vertical position.

## Current implementation choice

0 is horizontal and 1 is vertical (`crates/top-cart/src/sms/tablet.rs:119-125`). This is the opposite of what both emulators do, so it is probably wrong. Decide it before the cartridge board is connected to the model.
