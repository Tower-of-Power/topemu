---
system: 32x
component: "MD transparency at the mux"
question: "Which register-7 backdrop indices, borders and gain/operator pixels assert YS?"
impact: high
impact_note: "behind-MD overlays"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0333 — MD transparency presented to the 32X video mux

- System — MD + 32X
- Component — MD YS output and MARS VDP input
- Impact — high for behind-MD overlays and raster effects

## Question

When the MD selects the register-7 backdrop, does YS depend solely on its
low four colour-index bits? What does YS do in the border, at display-enable
edges and for shadow/highlight operators? Which parts reproduce across boards?

## Why it matters

A black tile, black backdrop and blanked region can produce identical RGB
while exposing different 32X pixels. A colour capture of black over black
alone cannot identify the selected source.

## What the references say

- Sega MAR-32-R4 Fig. 3.9 makes MD colour code zero transparent. The MD
  software manual defines the register-7 palette and colour fields. Sega
  32X Service Manual 012 lists YS in and OYS out at IC6 (p. 27). These
  establish logical priority and distinct pins (`official`).
- The [developer's console check](https://github.com/jsgroth/jgenesis/issues/688#issuecomment-4920813228)
  reports that only the low four register-7 bits matter and that MD display
  enable does not change the result. The report lacks board IDs and YS traces
  (`single-source`). The earlier archived project notes backdrop probe used an
  emulator. No named-board trace was found in the cited material (`unknown`).

## How it could be settled

Drive a low-priority, solid red 32X field. Alternate MD nonzero-index tiles
and a transparent hole to the backdrop. Give the backdrop and tiles identical
black RGB, then repeat with identical nonblack RGB. Sweep all 64 register-7
values. Include a lower opaque MD plane under some holes. Repeat across
display enable/disable, borders and gain/operator cases. Sample MD YS,
32X OYS and output RGB against HSYNC, with a forced-front 32X control and a
32X bitmap-blank control. Record MD and 32X revisions, region, row/dot and
the input/output transitions. Qualify each condition independently.

## Current implementation choice

The serial 32X mux sets MD source bit 19 when the resolved palette attribution
is valid and its low four colour-index bits are zero. The synthetic mixed-band
fixture drives black at register-7 indices $10 and $11 and checks all four
PRI/through combinations against this provisional rule (`single-source`).
Named-board measurements at the borders, display transitions and gain
operators are still needed. See the [mux spec](../../crates/top-core/src/x32/video.rs).
