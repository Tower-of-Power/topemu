---
system: arcade
component: "TourVisión 8155 Port B bit 2 and 0xC000 bits 2-3"
question: "What do D8155HC Port B bit 2 and bits 2-3 of address 0xC000 control or sense?"
impact: low
impact_note: "cartridge bus enable and possible cabinet sensors"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6255 — Port B bit 2 and 0xC000 bits 2–3

## Question

What hardware signal is driven by V4 `D8155HC` Port B bit 2 (always set by the BIOS), and what (if anything) drives bits 2–3 of input port `0xC000`?

## Why it matters

If Port B bit 2 gates the cartridge slot buffers, clearing it should float or disable HuCard reads instead of leaving the active slot mapped.

## What the references say

MAME `src/mame/pce/tourvis.cpp:224, 642, 840` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) leaves Port B bit 2 unimplemented with comment `always set (cartridge buffers enable?)` and marks `0xC000` bits 2–3 `IPT_UNKNOWN` (`single-source (MAME)`).

## How it could be settled

Continuity-trace `D8155HC` `PB2` to the `74LS125`/`74F245`/`74LS244` output-enable pins on `JP1`–`JP4`, and trace bits 2–3 of the `74LS244` mapped at `0xC000`.

## Current implementation choice

No driver yet. Plan keeps Port B bit 2 stored in `8155` state with no forced bus disconnection until traced.
