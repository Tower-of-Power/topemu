---
system: pce
component: "VCE clock and frame control edges"
question: "When do DCC, the 262/263 selector, and strip-colorburst take effect at the pin, and how do the frame and line phases change?"
impact: medium
impact_note: "split timing, frame length changes and composite accuracy."
---
# U-1632 — VCE clock and frame control edges

## Question

When do DCC, the 262/263 selector, and strip-colorburst take effect at the pin,
and how do the frame and line phases change?

## Why it matters

The write can shift the next dot or the VSYNC edge. Composite output can change
phase even when the indexed image is identical.

## What the references say

Mesen2 changes its divider, grayscale and frame line count on write
(single-source). Geargrafx latches the line-count selection on frame wrap, and
Mednafen uses it when scheduling the next long sync interval (single-source each).
The pce-devel notes and Tomaitheous describe composite phase changes and captured
patterns (single-source notes and hardware observations). The 1365-clock total and
fixed 237-clock HSYNC pulse have independent corroboration. [HuC6260 spec,
References][HuC6260 spec]

## How it could be settled

Toggle each control field before and after the last few full lines and sweep DCC
writes across each divider's phase. Capture oscillator, CK, /HSYNC and /VSYNC.
Record analog RGB and composite together while changing D7 and D2 on a stable
pattern.

## Current implementation choice

Use the immediate digital register effects, external line period, and presentation
policy from quirks 3–5 in the [HuC6260 spec]. Keep analog chroma phase outside the
digital pixel path.

[HuC6260 spec]: ../../crates/top-huc6270/src/vce.rs
