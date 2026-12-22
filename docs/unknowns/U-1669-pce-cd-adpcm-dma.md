---
system: pce
component: "CD-to-ADPCM DMA"
question: "When can D0 be armed, when does it clear, and how does DMA arbitrate against an occupied ADPCM write slot?"
impact: high
impact_note: "streaming and queued write recovery."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1669: CD-to-ADPCM DMA start, arbitration and auto-clear

## Question

When can D0 be armed, when does it clear, and how does DMA arbitrate against an occupied ADPCM write slot?

## Why it matters

Some titles stream across data blocks using D1 and some use D0 for a shorter transfer.

## What the references say

Mesen2 checks remaining queue bytes, uses 20 service ticks before taking the byte and clears D0 as its queue empties. Mednafen clears D0 after ACK expires and C/D becomes high. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Log $180B, $180C, ACK and REQ while enabling D0/D1 before the first byte, on the last byte, at a sector gap and while a CPU write is pending.

## Current implementation choice

Follow Mesen2 for queue qualification, the DMA delay and D0-only clearing.

If another bus action withdraws the qualified REQ before DMA takes the
byte, discard its delay and start a fresh delay on the next qualified byte.
A CPU acknowledgement of the last latch also drops the block arm.
