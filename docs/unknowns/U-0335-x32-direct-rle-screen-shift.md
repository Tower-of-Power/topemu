---
system: 32x
component: "Bitmap screen shift"
question: "Which decoded pixels reach the two edges in direct and RLE modes with SFT set, including at a pointer ending in FF?"
impact: medium
impact_note: "one-dot alignment of bitmap rows"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0335 — Screen shift in direct-colour and run-length modes

## Question

With SFT held high for an entire frame, which source pixel reaches each
edge of a direct or RLE line? Does the decoder consume one expanded pixel
even in a multi-pixel first run? Does a line pointer ending in `$FF`
suppress the shift in each mode?

## Why it matters

A one-dot error misaligns bitmap bands. Skipping an entire RLE entry can
misplace a transition by the full length of the first run.

## What the references say

- Sega MAR-32-R4, Screen Shift Control Register (PDF leaf 38), describes a
  one-dot left shift. Fig. 3.12 illustrates it in packed mode. Fig. 3.13
  gives the RLE length bias and 320-dot clipping (`official`).
- Sega Technical Bulletin #14 gives the low-byte-$FF shift exception
  (`official`). The developer reports a shift in all three modes, apparent
  consumption of one pixel within RLE, and an ineffective shift at $FF
  (`single-source`). The report has no per-mode edge samples for a named
  board. [Console report](https://github.com/jsgroth/jgenesis/issues/693#issuecomment-5120395915)

## How it could be settled

1. On a Mega Drive and 32X, run a synthetic H40 320×224 progressive pattern
   with the 32X in front and through clear. Capture the full active width
   with overscan cropping and smoothing disabled. Keep a fixed MD reference
   stripe in a separate band. Record board revisions, region, probe ROM hash,
   capture device and sampling settings.
2. Repeat each test row across a band. Put identical data at word offsets
   `$0200` and `$04FF` in different bands on the same display page. In
   direct mode mark source dots 0, 1, 319 and 320 with four distinct colours.
   In RLE mode encode four reds then blue, with a colour change at 319 and
   another at 320. Repeat with a one-red first run. Split long spans into
   legal runs of at most 256 dots.
3. For each pattern capture stable frames with SFT=0 and SFT=1, changing
   registers during VBlank. First use the same markers in packed mode to
   verify that a single dot and both edges are resolvable. Align the pair
   on the MD stripe. Record output dots 0 and 319 and the first red-to-blue
   transition for each pointer, mode and SFT value.
4. At $0200 the provisional rule predicts direct markers 1 and 320 at the
   shifted edges. The four-red RLE prefix becomes three reds, and the
   one-red prefix disappears. Both shifted rows end with marker 320.
   At $04FF both SFT settings should match dot for dot. Report each case
   separately so a differing last dot or pointer exception remains visible.

## Current implementation choice

Step 4g uses the provisional decoder rule and tags its tests `single-source`.
Register latch timing and reads crossing the end of the display page have
separate measurements (U-0270 and U-0055). [Video mux spec](../../crates/top-core/src/x32/video.rs)
