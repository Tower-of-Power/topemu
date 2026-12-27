---
system: cdi
component: "Digital Video Cartridge"
question: "Is the cartridge's 1 MB of system RAM always present and as fast as the RAM of the player, and does the system use it for programs?"
impact: low
impact_note: "titles that use the extra memory without playing video"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4684 — The extra system RAM of the cartridge

## Question

Is the cartridge's 1 MB of system RAM always present and as fast as the RAM of the player, and does
the system use it for programs?

## Why it matters

At least one title needs the extra memory and plays no video. The speed matters for a program that
runs from it.

## What the references say

MAME at commit `6d6de13e5f38`, `src/mame/philips/cdi.cpp:112`, maps the RAM at `0xD00000` in the
player itself, whether or not a cartridge is fitted, and gives it no wait states (reference
behaviour). No official text was found.

## Current behaviour

`top-machine-cdi` maps the 1 MiB system RAM at `0xD00000–0xDFFFFF` only when a Digital Video
Cartridge ROM is fitted at launch, and gives accesses a plain bus cycle (`BUS_CYCLE` plus the MMU
clock when enabled) without MCD212 DRAM wait states.

## How to resolve

The memory list that the system prints or returns after boot, with and without a cartridge; a timed
loop that runs from this memory on a real player.
