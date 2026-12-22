---
system: md / pbc
component: "Pause switch bounce"
question: "Does one physical press or release assert NMI more than once? Multiple edges can retrigger a game handler."
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0505 — Pause switch bounce

## Question and impact

Does one physical press or release assert NMI more than once? Multiple edges can retrigger a game handler.

## What the references say

[Plutiedev](https://www.plutiedev.com/cartridge-slot) lists VA23 as active low. The [connector investigation](https://gendev.spritesmind.net/forum/viewtopic.php?t=1712) describes switch wiring (single-source). Neither gives a bounce waveform.

## How it could be settled

Capture VA23 and Z80 /NMI across repeated presses, holds and releases on an identified original PBC. Count handler entries.

## Current implementation choice

Generate one NMI edge per logical press and re-arm on release.
