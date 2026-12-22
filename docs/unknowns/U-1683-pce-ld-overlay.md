---
system: pce
component: "NEC PAC overlay"
question: "Which weight and colour do blanking and burst dots take, what is the alignment, and how does the near-black key behave?"
impact: medium
impact_note: affects fades and overlays
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1683 — Overlay classes, burst colour and alignment

- System — `pce`
- Impact — medium
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirks 18–20

## Question

Which weight and colour do blanking and burst-mode dots take on the NEC PAC, what
is the true horizontal alignment of console and disc pictures, and how does the
I19.0 near-black key behave?

## Why it matters

Fades and overlays depend on the weight of each dot and on alignment.

## What the references say

ares treats burst as blanking with VCE entry 0; Geargrafx draws burst dots
black. The 26-sample alignment is empirical and player calibration can move it.
No reference applies the key.

## How it could be settled

Capture a NEC unit showing test patterns with each weight distinct, in and out of
burst mode.

## Current implementation choice

Follow ares. Do not apply the key.
