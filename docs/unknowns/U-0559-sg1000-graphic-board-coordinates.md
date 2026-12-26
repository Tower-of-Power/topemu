---
system: sg1000 / sc3000
component: "SG-1000 Graphic Board"
question: "What are the range, origin and usable area of the coordinates?"
impact: medium
impact_note: "a wrong range moves the drawing away from the pen, most of all vertically"
filed_from: "[Graphic Board specification](../../crates/top-cart/src/sms/tablet.rs) (issue #257)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0559 — Coordinate range of the Graphic Board

## Question

1. Which value does each axis give at the four edges of the window?
2. Is the relation linear, and how much do boards differ?

## Why it matters

The drawing must appear under the pen. The program probably subtracts a fixed offset.

## What the references say

- [SMS Power! article on the board](https://www.smspower.org/Articles/TerebiOekaki), "Technical facts": an 8-bit position, and 0 with the pen away. No range. `single-source`.
- MAME limits the horizontal value to 4-251 and adds 32 to a vertical position of 0-191 (`ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:618-626`).
- MEKA subtracts 5 from the horizontal position and limits it to 0-251 on a 256-pixel picture. It subtracts 4 from the vertical position and then adds 32 (`ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:35-48`). Its comment says that the numbers were found by experiment.
- Both add 32 to the vertical value. The horizontal limits differ. `consensus` for a vertical offset of about 32, `unknown` for the edges.

## How it could be settled

On the board, record both values at a grid of measured positions, on more than one unit. Without the board, find the offsets that the program subtracts before it draws.

## Current implementation choice

The declared surface has 256 columns and 192 rows. `Pen::at_pixel` in
`crates/top-cart/src/sms/tablet.rs:172-181` limits X to 4–251 and adds 32 to Y.
This preserves the common vertical bias and uses the single-source MAME
limits pending a measurement. Zero remains reserved for a missing pen.
