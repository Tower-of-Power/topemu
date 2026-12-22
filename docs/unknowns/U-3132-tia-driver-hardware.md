---
system: a2600
component: "TopSound cartridge hardware"
question: "Do exports play on real consoles and flash carts for F8, F6, F4 and PAL?"
impact: medium
impact_note: gates a hardware claim
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3132 — TopSound cartridge on real consoles and flash carts

- System — `a2600`
- Impact — medium — gates a hardware claim for the export
- Source keys and contract — [ADR-0018 D10](../adr/0018-music-editor.md), `firmware/a2600-sound/README.md`

## Question

Do exported cartridges play on real consoles and common flash carts for F8,
F6 and F4 layouts, and for the PAL field length?

## Why it matters

The player relies on the TIA's WSYNC and VSYNC behaviour, a blank picture
without VBLANK management, the hot-spot reads of the standard bank
switching schemes and zero-page RAM at `$80`. A console or a flash cart that
handles any of these differently would change the timing or the bank.

## What the references say

The standalone core runs the single-bank export with zero jitter (the L2
test). The banked path has a hand model of the player and a reader of the
stream, with no machine behind it. Single-source, low.

## How it could be settled

Add a banked fixture to the L2 harness. It needs a song of more than 800
fields to leave the first bank, so it is slow in a debug build and was not
included. The stream reader shares the packer's hot-spot offsets, so it
cannot catch a wrong offset on its own.

Run exports for each scheme on named hardware and on the standalone core
with a banked song. Compare the strobes with the schedule.

## Current implementation choice

The packer picks F8, F6 or F4 by size. Hardware claims need the named
boards.
