# U-1754 — PC-FXGA boot with no host attached

## Question

What does the card BIOS expect from the parallel block and the SCSI host, and what state should a direct program load produce?

## Why it matters

Needed for CD boot and for uploaded programs.

## What the references say

PCFXemu models a small parallel handshake, waits a fitted number of frames and then writes the program into memory (`single-source`). NEC driver notes give the host port layout only.

Sources and confidence are listed in [PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md).

## How it could be settled

Disassemble the card BIOS; capture a host upload on real hardware.

## Current implementation choice

Not implemented. Recommended: direct loader at a fixed emulated point.
