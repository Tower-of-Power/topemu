---
system: arcade
component: "Mega Play dual-VDP video overlay and sync"
question: "How do the 315-5313 and 315-5246 synchronize horizontal/vertical scan and key RGB overlay pixels on Mega Play?"
impact: high
impact_note: "overlay alignment, H32/H40 scaling, and transparency keying"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6102 — Mega Play dual-VDP genlock and 315-5246 YS overlay mixing circuit

## Question

How does the Sega Mega Play board synchronize the `315-5313` (Mega Drive VDP) and `315-5246` (SMS2 overlay VDP) horizontal and vertical sync signals, what exact horizontal offset and stretching align the 256-pixel SMS overlay over both H40 (320 px) and H32 (256 px) MD frames, and does keying depend purely on the `315-5246` `YS` pin or on RGB color values?

## Why it matters

Mega Play renders all arcade HUD elements ("INSERT COIN", credit counter, game selector, attract instructions) on the `315-5246` overlaid onto the single JAMMA monitor. Wrong keying hides text or leaves opaque boxes over gameplay; wrong phase misaligns borders and text columns.

## What the references say

MAME `megaplay.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 618–650, 698–712, `single-source`) flags every Mega Play set `MACHINE_IMPERFECT_GRAPHICS`, enables `m_vdp->set_lcm_scaling(true)` on a 1280-pixel-wide surface (4× per MD H40 pixel, 5× per SMS pixel), keys overlay pixels using `m_vdp1->get_y1_bitmap()`, and notes in a `TODO` comment that the 256-pixel overlay stretches across the 320-pixel Genesis raster in hardware video recordings.

## How it could be settled

Capture HSYNC, VSYNC, `YS`, and RGB outputs from both `315-5313` and `315-5246` on a Mega Play PCB in both H32 and H40 modes, and trace the analog/digital RGB mux circuit on the schematic (Sega Manual `420-6059-01-92`).

## Current implementation choice

No driver yet. Add a `ys: bool` foreground/transparent flag to `top-vdp::sms` and composite both VDPs onto a 1280×224 canonical raster (4× MD H40 / 5× MD H32, 5× SMS overlay when `ys == true`) pending hardware capture.
