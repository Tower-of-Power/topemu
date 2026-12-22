---
system: a5200, a7800
component: "SALLY unstable stores under holds"
question: "Does a `/HALT` or RDY hold remove the high-byte mask of SHA, SHX, SHY or TAS?"
impact: low
impact_note: the mask is kept
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1903 — SALLY unstable stores across holds

- System — `a5200`, `a7800`
- Impact — low
- Source keys and contract — `crates/top-6502` header, 6502C SALLY variant
  point 7 and §8, references 33 and 34; #447

## Question

Does a `/HALT` or RDY hold on the dummy read of SHA, SHX, SHY or TAS remove
the high-byte mask from the stored value, as it does on other NMOS parts?

## Why it matters

The stored byte and, on a page crossing, the write address change. Only
software that uses undocumented stores under DMA can see it.

## What the references say

The shared contract removes the mask after an RDY hold on the 6502, 6507 and
Ricoh, where the CPU stays clocked. `/HALT` stops SALLY's clock. Altirra
keeps the mask through DMA and WSYNC.

## How it could be settled

Run a SHX loop with WSYNC and playfield DMA landing on the dummy read on a
5200 or 7800 and compare the stored bytes.

## Current implementation choice

No hold removes the mask on SALLY, and the address bus is not substituted
while the CPU is off the bus.
