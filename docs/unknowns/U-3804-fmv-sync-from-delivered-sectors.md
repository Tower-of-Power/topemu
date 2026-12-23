---
system: mcd, ngcd, pce, pcfx, 3do
component: "FMV replacement drawn over playback"
question: "Is the position of the last sector delivered to the guest enough to synchronise a replacement video with a game's own video playback?"
impact: high
impact_note: "the first requirement of presentation-only FMV replacement; without it the feature has no generic clock"
filed_from: "[ADR-0043](../adr/0043-graphics-packs-and-content-overlays.md) §5"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3804 — Synchronising a replacement video from delivered sectors

## Question

ADR-0005 §8.2 requires an FMV overlay to be "synchronised to the emulated
sector and decoder position, respecting seeks, skips, occlusion and
rollback". The decoder is the game's own program, different in every title,
so the only position every game has in common is the disc's: which sector the
drive last delivered.

Is that position a usable clock for the picture? Specifically:

1. How far ahead of the displayed frame does a game read? A player buffers,
   so the sector delivered now belongs to a picture shown later, by an amount
   that may vary during one clip.
2. What happens to the mapping when a game drops frames to keep up, repeats
   sectors after a read error, or pauses?
3. Can the start and the end of playback be recognised from the sector
   stream alone, or does the pack have to declare more (a screen rectangle, a
   plane, a signature of the picture)?

## Why it matters

ADR-0043 §5 defers presentation-only FMV replacement and names this as the
first of four requirements. If the delivered sector is not enough, the
feature needs per-title recognition, which is the route the 32X and SVP
feasibility note found too expensive to promise in general
(`docs/research/32x-svp-hd-feasibility.md`).

## What the references say

- ADR-0005 §8.2 states the contract and gate H names the cases to test:
  "seek, skip, pause, rollback, occlusion". Neither says how the position is
  obtained.
- No presentation observer receives drive traffic today. The observers of
  the Mega CD scaling receive VDP FIFO events, layer events and graphics
  operations (`crates/top-session/src/hd.rs:41`).
- How individual games buffer their video is behaviour of each title and was
  not studied. Confidence: `unknown`.

## How it could be settled

1. An authored test disc with a small streaming video player, written for
   this purpose, whose buffering depth, frame dropping and pause behaviour
   are parameters. It gives known answers to compare a sector-based clock
   against. The repository's authored Mega CD disc
   (`testroms/mcd/DISC.md`) is the starting point.
2. A read-only observer that reports each delivered data sector with its
   time, added to the presentation observer of ADR-0043 §7.2.
3. With both, measure the error between "frame predicted from the last
   delivered sector" and "frame the player showed" across the parameter
   space, and decide whether a fixed per-clip offset declared by the pack
   closes it.

## Current implementation choice

None. Format 1 of ADR-0043 reserves `kind = "video"` and refuses it. A video
the game itself decodes can be replaced today as content, by a file or sector
overlay (ADR-0043 §5, kind 1).
