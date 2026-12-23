---
system: a7800
component: "BupChip, Souper cartridge audio"
question: "What does the BupChip reset command clear besides the playing song, and what do the undefined codes of its command group do?"
impact: low
impact_note: "Matters only to software that resets while paused or faded."
filed_from: "[BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) (issue #1746)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3729 — Scope of the BupChip reset command

- System: `a7800`
- Component: BupChip, Souper cartridge audio
- Impact: **low**

## Question

What does the BupChip reset command clear besides the playing song, and what do the undefined codes of its command group do?

## Why it matters

If Reset keeps a pause or a low volume, the next song is silent or quiet. If it clears them, the song is heard.

## What the references say

- The author lists Reset, Pause and Resume with bit 5 unused, and does not define their effects further (official).
- ProSystem stops the music, cancels the pause and restores full volume (single-source, `core/BupChip.c` lines 164-170).
- The firmware of the MiSTer core only stops the music (single-source).
- Both ignore every other code of the group. Both also ignore the three commands when bit 5 is set, against the author's description.

## How it could be settled

On a cartridge, send Pause, Reset and Play and listen. Repeat with a low volume in place of Pause. Then send each undefined code during a song.

## Current implementation choice

[The implementation](../../crates/top-a7800/src/bupchip/mod.rs): Reset stops, cancels the pause and restores full volume. Undefined codes do nothing. Bit 5 is ignored.
