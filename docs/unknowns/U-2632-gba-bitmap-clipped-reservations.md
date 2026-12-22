---
system: gba
component: "What bus fetches and address truncation occur for clipped bitmap coordinates, and does BG2CNT wrap affect them"
question: "What bus fetches and address truncation occur for clipped bitmap coordinates, and does BG2CNT wrap affect them?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2632 — What bus fetches and address truncation occur for clipped bitmap coordinates, and does BG2CNT wrap affect them

- System: `gba`
- Component: PPU

## Question

What bus fetches and address truncation occur for clipped bitmap coordinates, and does BG2CNT wrap affect them?

## Why it matters

Offscreen bitmap scrolling and VRAM contention near bank boundaries.

## What the references say

NanoBoyAdvance hw/ppu/background.inl:177-268 attempts reads at 17-bit offsets, clips the result and leaves the address width unconfirmed. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep signed offsets across expected wrap and bank boundaries and test both BG2CNT bit 13 settings.

## Current implementation choice

Use the 17-bit reference address and clip output independently of wrap.
