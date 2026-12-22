---
system: md / pbc
component: "PBC extended height"
question: "What does an MD/PBC draw for the SMS2 extended-height selections?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0500 — What does an MD/PBC draw for the SMS2 extended-height selections?

**Question.** On an identified PAL or NTSC MD with /M3 asserted, what active height and V-counter sequence result from each SMS2 224/240-line selection?

**Why it matters.** Micro Machines and Cosmic Spacehead request extended height. A counter trace alone cannot show whether the extra rows actually reach the video output. [MacDonald §13](https://www.smspower.org/uploads/Development/msvdp-20021112.txt) (`single-source`).

**Evidence.** MacDonald excludes both SMS2 extended resolutions on Genesis. The desk platform note includes PBC among systems with extended height. Both are `single-source`. No named MD/PBC video and counter capture for the disputed selections was found in the references inspected in the `VDP comparison` (`crates/top-vdp/src/ports/pbc.rs`).

**How to settle it.** Boot the same synthetic SMS program through an original PBC on PAL and NTSC boards. Use the 192-line selection as a control, then try each extended selection with Mode 5 disabled. Distinguish tile rows around lines 191, 223 and 239, record the active raster, and log V transitions and frame IRQ per field. Repeat on a 315-5246. Record MD revision, region, converter and register settings with each capture.

**Current choice.** The `PBC spec` (`crates/top-core/src/md/pbc.rs`) follows 192-line Mode 4 provisionally. The extended selection outputs remain `unknown`. This ledger adds no implementation or hack.
