---
system: a2600
component: cartridge
question: "Where do the tape cursor and deck stand after a fast load stands in for a real one?"
impact: low
impact_note: "A wrong choice makes the next request pick the wrong load and splits rewind or movie replay from the original run."
filed_from: "Supercharger finished-load contract ([`top-a2600` cartridge specification](../../crates/top-a2600/src/cart/mod.rs), note 20, issue #1145) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3105 — Tape deck state after a fast load

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

Where does the tape cursor stand, and what is the Play, Stop or Rewind state, when a fast load has stood in for a real one? In particular, does the cursor go to the end of the consumed load's footer or to the start of the next load's leader, and does a following real multi-load see a deck it can use?

## Why it matters

The cursor and deck state are part of the cassette chunk. A wrong choice makes the next request (fast or real) select the wrong load or read from the middle of a block, and the state would differ between a rewind or movie replay and the original run.

## What the references say

Gopher2600's fast load keeps a block index and advances it to the matching multi-load number, scanning in file order with wrap and falling back to block 0 when none matches (`fastload.go:166–178`, \[7]; medium). It has no tape position. Stella's fast path copies the matching load and keeps no deck state (`CartAR.cxx:419–481`, \[5]). A real loader leaves the tape playing wherever the user's deck was; Starpath's notes recommend a byte of zeros and silence after the last data packet (\[17]). No reference defines the deck after a skip.

## How it could be settled

This is a design choice, not a hardware fact. Pick the choice that keeps the deck consistent with the synthesised timeline, record it here, and cover it with a rewind and a movie-replay test.

## Current implementation choice

Implemented in issue #1098, as the note proposed. The head moves to the end of the consumed load, which is the start of the next load's silence (the end of the tape after the last). `seg[0]` holds the consumed load's index. A deck that was playing keeps playing from there, anchored at the tick of the fast load, and a stopped deck stays stopped. Selection scans forward from the head and does not wrap. A load is ahead of the head while the head has not passed the load's lead-in, one second after the load's start, so a deck set playing a moment before the guest asks still finds the load it is in front of. `seg[1]`, the cue counter, is not changed. Covered by the cartridge tests of the deck and by the split, restore and File tests of the console across the fast load.
