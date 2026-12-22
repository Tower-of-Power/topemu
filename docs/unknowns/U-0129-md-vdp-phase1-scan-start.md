---
system: md
component: "MD VDP sprites"
question: "Does the phase-1 sprite scan start at Kabuto's 34-sprite split or ares's 38?"
impact: medium
impact_note: "mid-scan sprite-table rewrites"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0129 — Where the phase-1 sprite scan starts

- System: `md`
- Component: MD VDP sprites
- Impact: **medium** — a sprite-table rewrite during the scan window lands on different sprites under each start
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does the phase-1 sprite walk start 6 slots after the first sprite-pattern fetch (Kabuto: 34 sprites scanned before the external slot between the `s×23` and `s×11` bursts), or on the fifth sprite-pattern slot (ares: 38 sprites scanned by that slot)?

## Why it matters

Software that rewrites the sprite table during the scan — a mid-line sprite-table update is a standard raster trick — affects the first 34 sprites under Kabuto's start and the first 38 under ares's. The split decides which sprites the rewrite can still change on that line. Pixel-cap SOVR is [U-0117](U-0117-md-vdp-pixel-cap-sovr.md); H32 masking is [U-0110](U-0110-md-vdp-h32-sprite-mask.md).

## What the references say

- **crates/top-vdp/src/lib.rs, sprite phase 1** — The window is 40 slots on H40, testing 80 sprites at two sprites per slot. Kabuto's start is 6 slots after the first sprite-pattern fetch of the `s×23` burst: a sprite-table write in the external slot between `s×23` and `s×11` does not affect the first 34 sprites and does affect the 46 after them. ares checks two sprites per call and calls it 40 times on an H40 line, but starts on the fifth sprite-pattern slot (4 slots after the first fetch) and has scanned 38 sprites by the hole. The spec marks this a **divergence** and implements Kabuto's 6-slot start and the 34/46 split. Confidence: Kabuto `hw-measured` (one author); ares is an implementation, not a measurement. The hardware choice between the two starts is not independently confirmed.
- **docs/research/reviews/spec-vdp-review-muse.md, V-07** — The review corrected the rate and duration (two sprites per slot over 40 slots, not two per pixel for 40 pixels) against Kabuto and ares. It did not arbitrate the start slot; the 34-versus-38 split was recorded in the spec's revision, not in the review.

## How it could be settled

Nemesis's Sprite Masking and Overflow Test ROM on hardware, if it rewrites the sprite table in that external slot; otherwise a self-measuring ROM that rewrites one sprite's Y/size in that slot and stores which sprites on the line changed, in save RAM. Run in H40 first; the H32 walk (32 slots, 64 sprites) follows the same start rule if H40 settles it.

## Current implementation choice

`top-vdp` (prior discussion): Kabuto's 6-slot start and the 34/46 split around the external slot.

Spec interim (`crates/top-vdp/src/lib.rs`, sprite phase 1): Kabuto's 6-slot start and the 34/46 split. The sprite ROM's rewrite-during-that-slot result is the test.
