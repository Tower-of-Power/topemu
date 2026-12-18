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

None yet. Note 20 proposes: the deck position moves to the end of the consumed load and `seg[0]` holds its index, the deck's Play or Stop state is left as it was, selection scans forward from the deck position and never wraps, and the loader is left to run when no block matches.
