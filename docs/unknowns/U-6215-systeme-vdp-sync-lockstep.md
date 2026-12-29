---
system: arcade
component: "System E dual-VDP sync"
question: "How are the two 315-5124 VDPs locked in H/V sync, and is there any dot skew between Front and Back rasters?"
impact: medium
impact_note: "pixel alignment and mid-line raster splits"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6215 — Dual 315-5124 H/V sync lockstep and R0.D0

## Question

How does System E lock the two 315-5124 chips to the same H/V raster position (shared master clock + synchronous reset vs master/slave external sync via `R0.D0`), what happens if software changes `R0.D0` on either chip, and is there any horizontal or vertical dot skew between Front and Back outputs?

## Why it matters

Even a one-dot skew shifts the Front layer relative to Back and moves line-counter/H-scroll split points.

## What the references say

- **N** (Nicole Express): describes the two 315-5124 chips as sharing master clock and reset to run in lockstep, leveraging TMS9918-lineage sync design (`single-source`).
- **S** / **T** (`crates/top-vdp/src/sms/mod.rs:26`): `R0.D0` is external sync (normally 0 on retail SMS; `MacDonald` reported monochrome/lost sync when set on SMS1). `top-vdp` currently does not model an external sync input pin.

## How it could be settled

Trace the `/RESET`, `CLK`, `/HSYNC`, `/VSYNC`, and `/CSYNC` connections between the two 315-5124 sockets on a System E PCB and test toggling `R0.D0` independently on each chip.

## Current implementation choice

No driver yet. Plan to step both `Vdp` instances on the same dot ordinal with zero skew until hardware measurement says otherwise.
