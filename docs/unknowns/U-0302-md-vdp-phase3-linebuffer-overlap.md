---
system: md
component: "MD VDP sprites (line buffer)"
question: "How does phase 3 for line L coexist with line L−1's last 17 pixels still leaving the sprite line buffer?"
impact: low
impact_note: "right-edge sprites, slot-exact models"
filed_from: "VDP implementation questions (VDP-Q, prior discussion and reference 164) on 2026-11-30"
---
# U-0302 — Phase 3 writes the sprite line buffer while the previous line is still being shown

- System: `md`
- Component: MD VDP sprites (line buffer)
- Impact: **low** — sprites near the right edge on consecutive lines; diagnostic for slot-exact sprite models
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Phase 3 for line `L` starts at slot 175 (H40) or 143 (H32) of line `L − 1`'s row, which is display X ≈ 303 (H40) or 239 (H32). At that moment the last 17 pixels of line `L − 1` are still being shifted out of the sprite line buffer and cleared (phase 4). How do the two coexist? Possibilities: two line buffers that alternate; an output pipeline deep enough that line `L − 1`'s last pixels are already latched; compositing that is delayed until after X = 319; or a real collision that corrupts sprite pixels at the right edge.

## Why it matters

A slot-exact sprite model has to pick one. If it is a collision, sprites whose X lies in the last 17 pixels would show artefacts that only appear when phase 3 of the next line writes those cells early.

## What the references say

- **Nuked-MD sim (2026-11-30)** — the burst fetches for line `L` start at slot 175 / 143 of row `L − 1` (VRAM-bus trace). The die model's line-buffer structure was not examined, and no right-edge artefact was looked for. `hw-measured` by die analysis for the fetch timing only.
- **Kabuto, sprite phases** — phase 3 in "horizontal blank", buffer cleared as it is displayed (clear on the 7th pixel of each 8). He does not discuss the overlap.
- The cores composite a whole line at once, so they do not model the question.

## How it could be settled

First, read the Nuked-MD sprite line-buffer write enables against the display counter (die analysis), and simulate two lines with sprites at X = 300–319. Then a console capture of the same scene.

## Current implementation choice

none yet. `crates/top-vdp/src/lib.rs` phase 3 keeps "the buffer was cleared to 0 during phase 4 of the previous line" and gives the start time. An implementation that composites line `L` after line `L − 1`'s last pixel has left the buffer reproduces every published observation.
