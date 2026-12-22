---
system: a2600
component: "TopSound player boot"
question: "How many scanlines pass between power-on and the player's first field?"
impact: low
impact_note: "shift-register phase at song start"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3131 — Where the TopSound player's first field starts

- System — `a2600`
- Impact — low — shift-register phase at the start of a song
- Source keys and contract — [ADR-0018 D10](../adr/0018-music-editor.md), `firmware/a2600-sound/player.s`

## Question

How many scanlines pass between power-on and the player's first field on
real consoles, and on the other cores?

## Why it matters

The editor's rig advances the audio block through two silent scanlines
before song time zero (`BOOT_LINES`). The TIA shift registers run through the
boot, so a waveform that depends on their phase would start differently if
the boot took a different number of lines.

## What the references say

The player's boot code takes about 101 CPU cycles before its first WSYNC. The
board reset adds seven cycles on the standalone core's model. The sum falls
inside the second scanline on every plausible reset offset, so the first
WSYNC releases at line 2. A hand model of the player confirms the line.
Single-source (TopEmu's core) because nothing measures a console.

## How it could be settled

Run the cartridge on the standalone core in the L2 harness (the first strobe
must follow the compiler's schedule by exactly two lines). Time the first
audible edge on a console or another emulator.

## Current implementation choice

`BOOT_LINES` is 2. The L2 test fails if the standalone core disagrees.
