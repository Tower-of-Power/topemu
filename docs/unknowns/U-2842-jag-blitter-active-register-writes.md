---
system: jaguar
component: "Active register writes and undocumented reads"
question: "Which MMIO lanes latch during active DMA and what values does the next transaction observe?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2842 — Active register writes and undocumented reads

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

Which MMIO lanes latch during active DMA and what values does the next transaction observe?

## How it could be settled

Trace byte, word and long writes to each register group in an active blit. Record the next address, inner count, status and post-blit readback.

## Current implementation choice

Use the idle-start rule and pinned VJ register staging in notes 1–3.

Intensity and depth working registers persist between spans of the active
command. Programmed data and alias reads use the MMIO register file, which
keeps guest writes when the active command completes. Capture those reads
before and after a computed blit to check accumulator writeback.
