---
system: dc
component: "Board address decode"
question: "What is the exact extent of the area images, and what does a read of an unmapped address return?"
impact: low
impact_note: "defensive behaviour of programs that probe hardware"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5283 — Board address decode: area images and unmapped reads

- **Question** — Whether area 0 repeats completely at the second 32 MiB of the area, whether areas 1 and 4 repeat as secondary sources say, whether the sound memory repeats up to the end of its 8 MiB window, and what value an unmapped read returns (and whether it raises an interrupt of the system chip).
- **Why it matters** — Programs that probe for expansion hardware read unmapped addresses; a wrong image can hide or invent a device.
- **What the references say** — Secondary sources list the images; the system architecture document describes the blocks, not the unmapped behaviour.
- **How it could be settled** — A probe program on a console; the reference emulator's behaviour as contract meanwhile.
- **Current implementation choice** — `top_dc::map::decode` folds the three images and reports everything else as `Target::Unmapped`; the caller decides the value.
