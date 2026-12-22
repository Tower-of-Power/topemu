---
system: ngp
component: "Shared sound RAM"
question: "Which transfer wins a TLCS/Z80 collision and how many cycles does the other CPU lose?"
impact: medium
impact_note: "sound driver timing and DMA"
---
# U-1327 — Shared sound RAM

## Question

Which transfer wins a TLCS/Z80 collision and how many cycles does the other CPU lose?

## Why it matters

Buffered audio and IPC can observe same-address collisions or a mailbox change at a shared-RAM boundary.

## What the references say

ares `apu/memory.cpp:1–17` makes the sound CPU wait while the TLCS bus address is in shared RAM. MAME `ngp.cpp:560–593` models shared bytes without an explicit collision delay. SNK System Programming specifies the mapping but no arbitration waveform. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Use two programs looping over a common address with a known phase relationship. Sweep phase for read/write and write/write, and repeat with DMA.

## Current implementation choice

Serialize by bus-visible time and use main-side priority for a same-tick conflict as the ares baseline.
