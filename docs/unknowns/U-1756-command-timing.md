# U-1756 — HuC6273 command timing and interrupts

## Question

How long do commands, sprites, clears and swaps take, and which causes assert the interrupt line?

## Why it matters

Titles pace themselves on completion flags.

## What the references say

NEC manual gives peak rates (`official`). PCFXemu fits lit-vertex cost to videos and never raises the interrupt (`single-source`).

Sources and confidence are listed in [PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md).

## How it could be settled

Timer-based test program on a card; frame counting from hardware video.

## Current implementation choice

Not implemented.
