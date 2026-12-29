---
system: arcade
component: "System E VRAM banking"
question: "How do mid-frame VRAM bank swaps take effect, and do CPU accesses to the unmapped 16 KiB bank bypass VDP slot contention?"
impact: medium
impact_note: "double-buffering, raster effects, and upload timing"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6212 — Mid-frame VRAM bank swap visibility and contention

## Question

When software toggles the display or CPU VRAM bank bit for either 315-5124 during active display, does the switch apply immediately on the next VRAM fetch slot or latch at VBlank/HSync? Also, does CPU access to the bank *not* currently driving the VDP display still pay 315-5124 active-display access slot timing (U-0400)?

## Why it matters

Because each 315-5124 has only one external VRAM bus (`AD0–AD7` / `RA0–RA13`), bank switching selects which physical SRAM chip responds to that chip's bus unless dual-ported/muxed externally.

## What the references say

- **N** (Nicole Express): describes swapping 16 KiB VRAM halves between the VDP and CPU (`single-source`), but does not document exact mid-scanline switch timing or access-slot bypass.
- **T** (`crates/top-vdp/src/sms/raster.rs:285–335`): models a single 16 KiB VRAM with 19 CPU slots per active line on retail 315-5124 (U-0400).

## How it could be settled

Check whether System E muxes the CPU directly onto the inactive SRAM or routes everything through the 315-5124 `$BE` port. Test mid-active-line bank flips on real hardware.

## Current implementation choice

No driver yet. Plan a zero-copy 2-bank 16 KiB handle in `top-vdp` so both immediate and latched swap rules can be selected once confirmed.
