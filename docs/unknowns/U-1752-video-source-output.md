---
system: pcfx
component: "HuC6273 output to the HuC6261"
question: "How does the HuC6261 interpret bits 11:9 in full 12-bit mode, and how do video routing, palette offset and transparency interact for each encoding?"
impact: medium
impact_note: "wrong colours or layering in the card composition."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1752 — HuC6273 output to the HuC6261

## Question

How does the HuC6261 interpret bits 11:9 in full 12-bit mode, and how do video routing, palette offset and transparency interact for each encoding?

## Why it matters

Both retail discs draw through the HuC6261 input selected by Aurora.

## What the references say

The device manuals specify the lower HuC6270 input, the prescribed HuC6261 R04 value of `0x8000`, low-nibble zero transparency in 9-bit I-C mode, and direct transmission of the 12-bit display field with C12M set and SVD11 even. The indexed setup uses bits 8:0. The HuC6261 chapter gives no decode rule for arbitrary nonzero upper bits. PCFXemu overlays host pixels after composition.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Capture VDATA and resulting palette/priority behavior with different upper bits for fixed low nine bits in each mode.

## Current implementation choice

None yet. The specification defines the documented behavior.
