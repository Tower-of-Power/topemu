---
system: snes
component: "S-PPU1/S-PPU2"
question: "What input and math eligibility seed the first sub sample, which half-dot samples a write, and does unconditional window blacking suppress halving?"
impact: medium
impact_note: "hires and clipped color fringes."
---
# U-1527 — Hires color math and window halving

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

What input and math eligibility seed the first sub sample, which half-dot samples a write, and does unconditional window blacking suppress halving?

## Why it matters

The results are visible as a leading fringe or a one-sample color shift in hires color and window effects.

## What the references say

Mesen2 uses a zero previous-main sample at x=0 and preserves half in clip mode 3 when otherwise eligible (`Core/SNES/SnesPpu.cpp:1285–1393`). ares seeds its DAC from the backdrop with math disabled, keeps separate math stages, and suppresses half when the primary input is blacked (`ares/sfc/ppu/dac.cpp:18–28,43–79,120–155`).

## How it could be settled

Set distinct main, sub, backdrop and fixed colors with unequal five-bit components. Compare the first two pairs and change window, brightness and halving controls between the pair’s two strobes.

## Current implementation choice

Stage 1 has no logic. Keep Mesen2’s ordinary pair order, previous-main inputs and clip mode 3 rule for baseline fixtures.
