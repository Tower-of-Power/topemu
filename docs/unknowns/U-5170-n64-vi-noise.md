---
system: n64
component: Video interface
question: "Which generator gives the noise of the gamma dither in the video interface, and when does it advance?"
impact: low
impact_note: "the lowest bits of a dithered picture differ; nothing else depends on it"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5170 — Noise of the video interface

## What is known

The *Video Interface* page of the N64brew wiki says that the gamma dither adds noise to the lowest bits. The software renderer angrylion-rdp-plus uses the generator of a C library: six bits for each channel with gamma, and one without. The noise source of the display processor is another unit; what is known of it is in [U-5140](U-5140-n64-rdp-noise.md).

## Current code path

`crates/top-n64/src/scan.rs` has a linear congruential generator of our own that advances once for each dot. Its value is saved, so a replay gives the same picture. The comparison with the reference renderer leaves the gamma dither out, because the generators differ.

## How to settle

A capture of the digital video output of a console with a picture of one colour and the gamma dither on.
