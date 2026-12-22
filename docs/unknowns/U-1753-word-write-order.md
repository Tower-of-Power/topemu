---
system: pcfx
component: "HuC6273 32-bit write order"
question: "Does the board exhibit the V810’s documented low-halfword-first bus sequence on the FIFO, and how do the texture apertures handle an instruction wider than one halfword?"
impact: medium
impact_note: "all 3D output in the card composition."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1753 — HuC6273 32-bit write order

## Question

Does the board exhibit the V810’s documented low-halfword-first bus sequence on the FIFO, and how do the texture apertures handle an instruction wider than one halfword?

## Why it matters

A reversed write can change the packet header or corrupt a macro table.

## What the references say

The HuC6273 manual explicitly uses dynamic bus sizing for writes to the paired FIFO aliases. NEC V810 §3.1 puts the low halfword first. Packed texture accesses are documented as aligned 16-bit cycles with little-endian bytes. PCFXemu sends the high halfword first for FIFO and texture stores. The board and CPU manuals provide the basis for using the low halfword first.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Probe two distinct halfwords in one FIFO word store and compare against two explicit halfword stores. Inspect texture lane behavior separately.

## Current implementation choice

None yet. The specification defines the documented behavior.
