---
system: jag
component: "Jaguar CD boot"
question: "With a retail CD ROM and an accepted disc, what are `SMODE`, `JOYSTICK` and the display window when the boot track is entered, and does a disc rely on them?"
impact: medium
impact_note: "the documented and the observed `SMODE` differ"
filed_from: "[Jaguar CD boot specification](../specs/jag/cd-boot.md) (issue #791)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3878 — Audio and display state at boot-track entry

## Question

With a retail CD ROM and an accepted disc, what are `SMODE`, `JOYSTICK` and the display window when the boot track is entered, and does a disc rely on them?

## Why it matters

A title that starts audio without writing `SMODE` or the audio bit of `JOYSTICK` is silent or runs at the wrong
rate if an open CD ROM leaves another value.

## What the references say

The [CD boot specification](../specs/jag/cd-boot.md) observed `SMODE` `$14` and a last `JOYSTICK` write of 0 on the developer CD ROM in an
emulator. The last boot stage does not write either register and is the same code in the retail ROM, but the
retail ROM's authentication runs before it and was not executed. Atari's CD manual calls `$15` the boot ROM's
default for `SMODE` (official).

## How it could be settled

Boot an accepted disc on a console, or in an emulator with the stock retail ROM and no boot shortcut, and read
the registers at the first instruction of the boot track.

## Current implementation choice

None. The stock CD ROM decides.
