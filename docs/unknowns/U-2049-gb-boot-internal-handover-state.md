---
system: gb
component: "Boot handover"
question: "What are the internal PPU/APU phases and exact firmware-written memory spans?"
impact: medium
impact_note: affects differential acceptance
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2049 — Boot-time PPU/APU phase and written-memory footprint

- System — `gb`
- Impact — medium
- Source keys and contract — [R-BOOT #766](https://github.com/Tower-of-Power/topemu/issues/766), [R-SYS #761](https://github.com/Tower-of-Power/topemu/issues/761)

## Question

At the first cartridge fetch, what are the exact LCD dot/fetcher position,
APU sequencer and channel phase, palette latches and firmware-written
memory footprint, including revision-specific scratch storage?

## Why it matters

Masked register readback can match while a game sees a phase difference on
its first timer, raster or audio operation. A blanket memory fill would
hide firmware-specific initialization and overwrite board-owned power-on state.

## What the references say

Pan Docs (`728441ad`, `Power_Up_Sequence.md:209–215,267–345`) gives
register masks and hardware observations. It distinguishes initialized
and untouched state but leaves variable phases open. The annotated
colour firmware (`e10154ee`, `src/cgb.asm:73–127,289–314,428–453,797–817`)
identifies the wave initialization, cleared regions and CGB0 scratch
writes. The archived SameBoy tester records frames and audio, without
a calibrated internal-state capture at the cut.

## How it could be settled

Pair a board-clock and bus trace with register probes and native stereo
capture starting at reset. At the handover compare firmware-written
memory digests under a common initial seed, including both VRAM banks,
OAM, palette RAM, HRAM and WRAM bank 2. Repeat CGB0 and CGB with the same
header to isolate the wave and WRAM differences.

## Current implementation choice

Use R-SYS seeded state for unwritten cells, keep the documented boot writes,
and compare internal phase against official firmware running in SameBoy
until silicon measurements exist. Mask the cross-hardware memory comparison
to evidenced writes.
