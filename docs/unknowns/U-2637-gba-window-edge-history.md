---
system: gba
component: "How do window edge flags persist when an edge is missed, lies outside visible pixels, or is rewritten on its sample cycle"
question: "How do window edge flags persist when an edge is missed, lies outside visible pixels, or is rewritten on its sample cycle?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2637 — How do window edge flags persist when an edge is missed, lies outside visible pixels, or is rewritten on its sample cycle

- System: `gba`
- Component: PPU

## Question

How do window edge flags persist when an edge is missed, lies outside visible pixels, or is rewritten on its sample cycle?

## Why it matters

Wrap windows and midline clipping.

## What the references say

NanoBoyAdvance hw/ppu/window.cc:8-63 compares exact edge coordinates and retains flags between matches. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Move edges before and past their matching cycles and observe masks at x=0 and x=239 around line and frame rollover.

## Current implementation choice

Use per-edge flags with set followed by clear on matching endpoints.
