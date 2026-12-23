---
system: tdo
component: "Firmware handoff"
question: "Which display list, video encoder settings and video gates does stock firmware leave at kernel entry, and do old disc kernels need the gates off?"
impact: medium
impact_note: "affects the picture between firmware and game"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3818 — Display and audio state at handoff

- System — `tdo`
- Impact — medium
- Source and contract — [3DO board specification](../../crates/top-machine-tdo/src/board.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which display list, video encoder settings and video gates does stock firmware leave at kernel entry, and do old disc kernels need the gates off?

## Why it matters

If Portfolio reuses VRAM that still holds the active display list, the screen shows garbage or video DMA reads bad addresses.

## What the references say

§8.3 and §8.4 of the [boot specification](../specs/3do-open-firmware-boot.md) answer part (`official (vendor source)`). The DSPP may be stopped, because the audio folio resets and loads it. The graphics folio builds its own display lists and turns the gates on. All VRAM is free memory for the kernel, so a list left by the ROM can be overwritten. The folio keeps the `HDELAY` value it finds.

Not answered: the ROM's display list and encoder setup, which are not in the archive. The archive also contradicts itself on the gates: comments say that the system expects video off, while the code leaves it on.

## How it could be settled

Read the display list address, video gates and DSPP state at kernel entry on a stock boot, then follow the first writes to each.

## Current implementation choice

Stock firmware decides. The boot specification recommends that the open firmware turns both gates off before kernel entry.
