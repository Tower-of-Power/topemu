---
system: gb
component: "Colour boot"
question: "What are the palette poll edges, exact cut and native AGB flags?"
impact: medium
impact_note: affects mode entry and phase matching
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2048 — Colour boot cut, palette input timing and AGB flags

- System — `gb`
- Impact — medium
- Source keys and contract — [R-BOOT #766](https://github.com/Tower-of-Power/topemu/issues/766), [colourisation fact tables](../../firmware/gb-boot/README.md#dmg-colourisation-on-cgb-hardware)

## Question

Which VBlank edges and input sample times produce the exact colour
handover and palette holdoff on CGB0, CGB and the supported AGB revision?
What AF appears at the first cartridge fetch on that AGB?

## Why it matters

Late input can extend the splash, and the selected mode and initial flag
values are visible to the first cartridge instruction. The documented DIV
and LY fingerprints for one native test do not describe all DMG-mode paths.

## What the references say

Pan Docs (`728441ad`, `Power_Up_Sequence.md:82–94,238–261`) describes a
30-frame override delay and native AGB AF=`$1100`. The annotated colour
firmware (`e10154ee`, `src/cgb.asm:154–171,321–425,960–1009`) shows
a counter decrement per two-VBlank iteration and the late B increment.
Whichboot (`137c95da`, `README.md:206–256`) reports native colour DIV
fingerprints and AGB AF=`$1180`. Its AGB observation does not identify a
specific boot-ROM revision. SameBoy's open firmware
(`ea667ad7`, `BootROMs/cgb_boot.asm:899–935,1217–1224`) targets
`$1100` in native AGB mode and uses its own palette delay.

## How it could be settled

On each board record cold-boot traces from a verified firmware revision,
with native and DMG-compatible cartridge headers. Sweep the press and
release across the last animation interval, including repeated valid
choices and no input. Record the poll edges, the KEY0/OPRI/BANK writes,
the first-fetch register pairs and the divider and LCD phases.

## Current implementation choice

Use the observed official register-write order and the annotated
instruction effects, including native AGB AF=`$1100`. Apply the twelve
documented combinations in the DMG branch with the annotated holdoff.
Treat absolute cut timing as a per-case measurement.
