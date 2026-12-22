---
system: gb
component: "Official boot handover"
question: "What are the exact divider, PPU and APU phases and retained register values at the first cartridge fetch for every boot image, especially CGB0 and AGB0?"
impact: high
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2040 — Official boot handover

- System — `gb`
- Impact — high
- Source keys and contract — R-SYS #761, M-GB #742

## Question

What are the exact divider, PPU and APU phases and retained register values at the first cartridge fetch for every boot image, especially CGB0 and AGB0?

## Why it matters

The open boot ROMs need an acceptance target for first-frame accesses, the first DIV rollover and audio channel state. Color palette input and SGB packet timing mean fixtures need explicit headers and input histories.

## What the references say

[R-SYS board](../../crates/top-core/src/gb/board.rs) notes 4–5 cite Pan Docs and the pinned Mooneye boot probes. Pan Docs reports entry-point I/O snapshots but leaves several timing-dependent values and OBP latches unspecified (single-source, with author-verified register probes). Mooneye records sample sequences and model expectations at M-cycle granularity. Whichboot v1.1 publishes native-mode snapshots and disagrees with Pan Docs on native AGB F ($80 in its fixture versus $00). It does not distinguish AGB0 from AGB. SameBoy initializes reset state and runs a boot image. mGBA can preload bootless snapshots, including fixed DIV phase and CPU values (single-source (mGBA)).

## How it could be settled

For each boot revision, pin a monochrome and, where supported, native-color homebrew header, plus named title/licensee and palette-input variants. Record early I/O reads at staggered T-cycle offsets using independent runs. Capture LCD and audio phase relative to the first cartridge fetch and separately compare memory regions by hash. Keep any ROM and capture bytes outside git.

## Current implementation choice

Use the CPU and I/O targets and DIV sample anchors in the board header. Execute the boot path with the selected header and inputs to carry timing and memory effects through FF50. Treat unresolved cells as fixture-dependent until measured.
