---
system: tdo
component: "FMV cartridge, CL450 display"
question: "When does the cartridge report a new picture relative to pixel output, repeats and error recovery?"
impact: medium
impact_note: "which video DMA reads Portfolio treats as new pictures"
filed_from: "[CL450 host interface](../../crates/top-cl450/src/lib.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3753 — CL450 picture display interrupt

## Question

Which field, line or decoder event generates bit 1? Can a repeated picture
or a reference held after an error generate another event? When does the
program sample the interrupt mask if a command takes effect during output?

## Why it matters

Portfolio distinguishes a new picture on the video output from a completed
decode. A P picture may finish decoding while the preceding I picture is
due for display. A B picture can begin output before its last slice finishes.

## What the references say

The [cartridge spec](../specs/tdo/fmv-cartridge.md) sections 6–7, claim 13
(`official` for the standard program) separates bits 1 and 6 and describes
overlapping B picture decoding and display. The [Portfolio driver references
in the chip spec](../../crates/top-cl450/src/lib.rs) 6–7
(`official (vendor source)`) identify the two bits and show that the video
interrupt handler marks a new picture on bit 1. They do not establish its
phase or how the cartridge treats a held reference. U-3745 tracks the
separate question of decoding cost.

## How it could be settled

On a cartridge, correlate host status and interrupt pin changes with output
sync and the first pixel of each picture in an I, P, B stream. Repeat with
an early target, a late B picture and a damaged reference. Change the
interrupt mask between decode completion and the next output field.

## Current implementation choice

The caller supplies a display event before advancing the decoder again.
Only a newly available frame in display order can contribute bit 1, once,
with the mask active at that event. A flush can supply the last reference.
Repeats, skips and recovery holds do not count as new frames. This interface
exposes complete planes and makes no prediction about pixel bus timing.
