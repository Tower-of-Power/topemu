# U-1757 — HuC6273 lighting and rasteriser rules

## Question

What are the lighting and specular curves, intensity rounding, pixel coverage, interpolation and Z compare rules?

## Why it matters

They decide the visible picture and pixel read-back.

## What the references say

NEC manual describes the model, not every rounding rule (`official`). PCFXemu fits the response curve to captures (`single-source`).

Sources and confidence are listed in [PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md).

## How it could be settled

Test programs with pixel read-back on a card.

## Current implementation choice

Not implemented.
