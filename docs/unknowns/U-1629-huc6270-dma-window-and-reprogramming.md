---
system: pce
component: "VDC DMA overlap and interruption"
question: "Does an overlong VRAM DMA resume next blank, and exactly how do SATB arbitration, mid-transfer writes and boundary-dot pauses work?"
impact: high
impact_note: "large copies and SATB coherency."
---
# U-1629 — VDC DMA overlap and interruption

## Question

Does an overlong VRAM DMA resume next blank, and exactly how do SATB arbitration,
mid-transfer writes and boundary-dot pauses work?

## Why it matters

Long copies cross display boundaries. Misplaced updates can change sprite
attributes, the CPU wait interval, or the end-of-transfer IRQ.

## What the references say

The Hudson manual says a VRAM transfer that overruns blanking is canceled without
the completed status and cautions against updating registers during transfers
(official). Mesen2 preserves partial VRAM transfer state and resumes it at the
next VBlank, gives SATB priority, and has an eight-dot HSW memory holdoff
(single-source). Geargrafx also times copy progress in four-dot words but combines
the VRAM read/write into one word event (single-source). [HuC6270 spec,
References][HuC6270 spec]

## How it could be settled

Set LENR so source read and destination write straddle HSW or VDW precisely.
Inspect sentinel words and both DMA IRQs across two blanking periods. Repeat with
an incoming SATB request and individual DCR, address and length lane writes during
the transfer.

## Current implementation choice

Follow the PCE reference's two-dot read/write halves, four-dot SATB word,
CPU exclusion while DMA is running, SATB priority, and pause/resume policy
from quirks 5 and 7 in the [HuC6270 spec].

[HuC6270 spec]: ../../crates/top-huc6270/src/lib.rs
