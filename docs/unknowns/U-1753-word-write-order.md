# U-1753 — HuC6273 32-bit write order

## Question

Does a 32-bit write to the FIFO or a texture window deliver the upper halfword first?

## Why it matters

A wrong order breaks every command table written as words.

## What the references say

PCFXemu: upper first (`single-source`). The manual pages read do not say.

Sources and confidence are listed in [PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md).

## How it could be settled

Manual figures on data units; a test program that writes one packet as a word.

## Current implementation choice

Not implemented. Phase G starts with upper first.
