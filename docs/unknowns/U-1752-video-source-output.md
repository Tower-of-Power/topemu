# U-1752 — HuC6273 output to the HuC6261

## Question

How does the chip present 12-bit mode, and the palette offset and transparency in both modes, at the HuC6261 input that it takes over?

## Why it matters

Both retail discs draw through this path.

## What the references say

NEC device manual: the chip replaces the lower HuC6270; 9-bit mode emits a palette index with a zero low nibble transparent (`official`). 12-bit output is not described in the text read. PCFXemu overlays host pixels after composition (`single-source`).

Sources and confidence are listed in [PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md).

## How it could be settled

Read the manual figures for HuC6261 and HuC6273; capture both modes from a card.

## Current implementation choice

Not implemented. Phase G follows the manual.
