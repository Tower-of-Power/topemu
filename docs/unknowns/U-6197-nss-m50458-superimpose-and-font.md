---
system: arcade
component: "NSS M50458 superimpose and character ROM"
question: "How does IR3P32A superimpose M50458 OSD RGB/YM/BLNK over SNES video, and is the dumped M50458-001SP font 1bpp or 2bpp 12x18?"
impact: medium
impact_note: "Without verified superimposition and font dump, the NSS menu and in-game instruction overlay cannot match hardware."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6197 — NSS M50458 superimpose and character ROM

## Question

How does the Sharp `IR3P32A` circuit mix `M50458-001SP` outputs (`R`, `G`,
`B`, `YM`, `BLNK`, `CSYN`) with the SNES `S-PPU2` video signal (including
halftone, solid backdrop, border colour and `VC1` right-edge stretch), and is
the internal `M50458-001SP` character ROM `12×18` 1bpp with generated border
or 2bpp?

## Why it matters

Real NSS cabinets superimpose OSD menus, credit counters and scrolling
instruction text directly on top of live SNES attract/gameplay video. MAME's
`m50458.cpp` currently carries two `BAD_DUMP` font images (`0x1200` bytes) and
synthesizes a 4-way shadow border heuristically.

## What the references say

- `single-source` (MAME `nss.cpp:15,73–74,782–794`, `m50458.cpp:14–16,44–49,
  189–226`): notes `IR3P32A` converts colour-difference + luminance to RGB and
  `VC1` adjusts right-side OSD stretch; marks both `0x1200`-byte font ROMs
  `BAD_DUMP` with comment `"12x18, not 16x18"` and `"ROM length CAN'T be
  0x1200"`; spreads 1bpp into a shadow buffer for borders.
- `single-source` (`fullsnes.htm:23805–23807,23845,23886–23890,23915–23925`):
  attributes the font layout to DogP (`12×18`), describes `122h.12` halftone
  superimpose, `125h.3` 1- or 2-dot border width, `126h.0–2` raster colour and
  `127h.0` full-raster blanking.

## How it could be settled

Perform an optical/electrical capture of `IR3P32A` outputs with both SNES and
OSD active (testing `120h` values `003Fh` vs `00BDh`, `122h.12` halftone and
`127h.0`), and extract/redump the `M50458-001SP` mask ROM directly from a
decapped or test-mode IC.

## Current implementation choice

No NSS driver yet. Keep the OSD and SNES framebuffers logically separate
inside the machine and composite them explicitly in presentation once `YM`/
`BLNK` semantics are verified; treat any `0x1200` font image as `BAD_DUMP`.
