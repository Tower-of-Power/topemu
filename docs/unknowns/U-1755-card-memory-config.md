# U-1755 — PC-FXGA memory and gate-array differences

## Question

How much main and KING memory does the retail card have, and which gate-array values differ from the console?

## Why it matters

Board parameters and state layout depend on it.

## What the references say

NEC gate-array notes allow 16 MB and say the product differs; the KING notes say the card uses 4M DRAM mode (`official`). PCFXemu uses the console sizes (`single-source`).

Sources and confidence are listed in [PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md).

## How it could be settled

Board photographs with chip part numbers; a register read on a card.

## Current implementation choice

Not implemented.
