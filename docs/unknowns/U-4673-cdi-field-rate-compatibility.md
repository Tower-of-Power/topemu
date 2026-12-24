---
system: cdi
component: "MCD212 standard window"
question: "At 28 MHz with `ST` = 1, which 360 of the 384 coded pixels are shown, and which compatibility mode does a player start with?"
impact: low
impact_note: "horizontal position on 525-line monitor players only, and titles that never set the mode"
filed_from: "[MCD212 line renderer](../../crates/top-mcd212/src/render.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4673 — Compatibility mode between 50 Hz and 60 Hz players

## Question

At 28 MHz with `ST` = 1, which 360 of the 384 coded pixels are shown, and which compatibility mode
does a player start with?

## Why it matters

Discs carry no region, so a title made for one standard runs on players of the other. The
application asks for a compatibility mode, and the picture must land in the right place.

## What the references say

The Green Book, V.4.8 (official), gives the mode to the application, through the system call
`DC_SetCmp`, and lists the display size with its offset from mode 0:

| Mode | 525-line monitor | 525-line television | 625-line system |
|---|---|---|---|
| 0 | 360 x 240 | 384 x 240 | 384 x 280 |
| 1 | 384 x 240, 12 pixels left | 360 x 240, 12 pixels right | 360 x 240, 12 right, 20 down |

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §5.5.1 (official),
gives `ST` = 1 the same sizes. For the 28 MHz monitor player it says only that 360 pixels are shown
while the fetches "continue to 384", which reads as the first 360. The offset of the Green Book
means the middle 360, and is a recommendation there. MAME at commit `6d6de13e5f38`,
`src/mame/philips/mcd212.cpp:290`, shows the first 360.

## Current behaviour

`top-mcd212` implements the sizes and offsets of the two television columns. At 28 MHz it shows the
first 360 pixels. Nothing sets `ST` except a write by the processor.

## How to resolve

A 384-pixel test picture on a player for 525-line monitors. For the start value, the first write to
`CSR1W` when a system ROM boots.
