---
system: 32x
component: "Analogue video switch"
question: "What levels reach the two RGB inputs and the mixed output for a named board pair?"
impact: medium
impact_note: colour matching between layers
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0334 — Relative MD and 32X colour levels at the video switch

- System — MD + 32X
- Component — 32X RGB output and IC12 video switch
- Impact — visible brightness and colour differences between adjacent layers

## Question

For a named board pair and output load, which analogue levels do the 32
32X codes per channel produce, and how do these compare with MD RGB through
the same switch? How much difference is present at the inputs and how much
appears in the output path?

## Why it matters

A 32X field can alternate a 15-bit bitmap and MD colours from one pixel to
the next. The native codes and the winner can be verified without a voltage
table. Matching the appearance of such a field needs both source responses.

## What the references say

Sega 32X Service Manual 012 §6 and IC12 p. 31 show an analogue input switch
(`official`). MAR-25-R5/R6 p. 3 item 5 says target 1.0 brightness differs
slightly from the MD and target 2.0 brightness is identical, without numbers.
MAR-41-R8 item 21 says target 3.0, WS and production units use a different
encoder and filter from 2.0x (`official`). Whether "identical" holds per code
and on production boards is what this entry measures. No per-code transfer table or paired measurement was
found there (`unknown`). [U-0106](U-0106-md-vdp-shadow-highlight-gain.md)
tracks the MD DAC levels, including gain.

## How it could be settled

Use an MD plus 32X, a fixed RGB termination and a calibrated multichannel
scope. Show stable single-channel bars for all 32 direct codes with 32X
forced in front. Alternate with MD-only bars for all eight codes at each MD
gain, then indexed 32X bars using the same words. Reference each channel to
the same black/blank level. Measure stable plateaux at A/V input, 32X RGB
into IC12 and mixed RGB output where accessible. Record termination, probe,
cabling, region and both board/encoder revisions. Keep switch-edge settling
(U-0051) out of the plateau measurements. Batch with U-0106.

## Current implementation choice

The [mux spec](../../crates/top-core/src/x32/video.rs) preserves native source codes.
No measured analogue profile for the board pair is assigned by this spec.
