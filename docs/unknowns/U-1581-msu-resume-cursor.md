---
system: snes
component: "MSU-1 resume cursor"
question: "How far does a real FXPAK resume position differ from the last audible sample, and when does short reset clear the resume entry?"
impact: medium
impact_note: "Buffered file offsets and audible frame positions can diverge, particularly when stopping near a block boundary."
---
# U-1581 — MSU-1 resume cursor

## Question

How far does a real FXPAK resume position differ from the last audible sample,
and when does short reset clear the resume entry?

## Why it matters

Buffered file offsets and audible frame positions can diverge, particularly
when stopping near a block boundary.

## What the references say

FXPAK v1.12.0 saves a file position (official device source). Mesen2 also
saves a reader offset. ares and bsnes associate the entry with a playback
cursor (consensus on one-shot matching selection).

## How it could be settled

Play a frame-tagged PCM track, stop/resume near a buffer boundary and record
output. Repeat after short and long reset with named firmware.

## Current implementation choice

Capture the next emulated frame index and consume the entry on the next
matching selection.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
