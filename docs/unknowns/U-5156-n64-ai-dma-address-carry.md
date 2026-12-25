---
system: n64
component: Audio interface
question: "Under which exact condition does the audio DMA address carry defect occur, and what address is used afterwards?"
impact: medium
impact_note: "audio corruption that some software works around; without the defect the workaround itself could misbehave"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5156 — Audio DMA address carry defect

## What is known

Settled by the *Audio Interface* page of the N64brew wiki (revision 5924). The low part of the address counter has 13 bits and its carry is applied one transfer late. When the last sample of a buffer ends exactly on a multiple of `0x2000`, the carry reaches the address of the next buffer, which plays from `0x2000` bytes further on.

## Current code path

`Ai::fetch` in `crates/top-n64/src/ai.rs` implements the rule; the test `audio_late_carry` pins it.

## How to settle

Settled from documentation. Whether the carry survives when playback stops between the two buffers is not documented; the code keeps it.
