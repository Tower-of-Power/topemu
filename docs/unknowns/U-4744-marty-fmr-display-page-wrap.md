---
system: marty
component: "Video"
question: "With the FM-R display page set, what does layer 0 show where it would read the second half of page 0?"
impact: low
impact_note: "wrong picture where a row of layer 0 runs past 128 KiB with the page bit of CFF82h set"
filed_from: "[#3771](https://github.com/Tower-of-Power/topemu/issues/3771)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4744 — The FM-R display page past the end of page 0

**Question** — With bit 4 of `CFF82h` set, what does layer 0 show where it would read the second half of page 0?

**Why it matters** — The picture is wrong where a row of layer 0 runs past the first 128 KiB of the page with the bit set, in modes of one or two layers.

**What the references say** — Both show the second half in place of the first, and both leave page 1 alone in a one-layer mode. They differ in the rest. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/video.cpp`) adds 128 KiB and wraps in the page, so the first half shows in place of the second. In the FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_crtc.sv`) the second half shows in both places. Neither cites a measurement. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc2-video/t27_page.c`) draw this case for a photograph and state no expected picture.

**How it could be settled** — A photograph of that test on a console, in the steps with 256 and 32,768 colours and page 1.

**Current implementation choice** — As in Geartowns: the halves change places. See `Row::in_half` in `crates/top-marty/src/video/layer.rs`.
