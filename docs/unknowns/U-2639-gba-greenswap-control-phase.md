---
system: gba
component: "At what boundaries are GREENSWAP, window permissions and effects registers sampled relative to the output pair"
question: "At what boundaries are GREENSWAP, window permissions and effects registers sampled relative to the output pair?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2639 — At what boundaries are GREENSWAP, window permissions and effects registers sampled relative to the output pair

- System: `gba`
- Component: PPU

## Question

At what boundaries are GREENSWAP, window permissions and effects registers sampled relative to the output pair?

## Why it matters

Timed pixel-pair effects and same-line changes to blend behavior.

## What the references say

NanoBoyAdvance hw/ppu/merge.cc:89-115,187-252 samples effects at the second palette phase and swap on the odd pixel. Mesen2 Core/GBA/GbaPpu.cpp:325-358 batches the pair operation. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Change each port on both sides of the two palette samples while recording distinguishable paired colors.

## Current implementation choice

Use the note 8 selection, effects and pair-commit phases. As in note 2, the merge engine settles each labelled interval at its closing boundary, so the first pair labelled c=52 is visible to the board at c=53.
