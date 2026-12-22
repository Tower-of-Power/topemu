---
system: jaguar
component: "OP scaling"
question: "Which FIRSTPIX and remainder phases apply at clipping, zero scale and scaled RGB24?"
impact: medium
impact_note: "compare striped source pixels, line-buffer results and header writeback."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2837 — Jaguar OP scaling edges

- System — `jaguar`
- Impact — medium
- Source and contract — [OP spec](../../crates/top-tom/src/op.rs), quirks 1, 3, 4 and 6

## Question

What does Tom do with FIRSTPIX, phase and vertical writeback when a scaled
object crosses a clip edge, uses zero scale or draws 24-bit pixels? Which
phrase effects survive if HDB ends the pass between writeback requests?

## What the references say

The Atari manual describes 3.5 scale and remainder fields. Virtual Jaguar
supplies the phase and writeback rules in quirk 4, substitutes unity for zero
VSCALE and leaves 24-bit pixels horizontally unscaled. MAME differs on zero
VSCALE and lacks the scaled 24-bit path. These edge rules lack agreement
between references or verification on hardware.

## Current implementation choice

Keep the documented reference phase through clipped destinations and phrase
boundaries. At HSCALE zero omit image reads and do the vertical writeback.
Use fixed FIRSTPIX masking and pair clipping for scaled RGB24, and bypass
RMW for RGB24. Write a changed header before the scale phrase. Each of these
beats is subject to the deadline in [U-2835](U-2835-jag-op-bus-and-pass-deadline.md).

## How it could be settled

Sweep FIRSTPIX, XPOS, reflection, fractional and zero scales and all depths
using numbered source pixels. Compare selected words in both line buffers
and capture the image reads and phrase writes on both sides of HDB.
