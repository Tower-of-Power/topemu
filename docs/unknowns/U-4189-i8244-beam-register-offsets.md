---
system: odyssey2
component: "Intel 8244 / 8245"
question: "Which horizontal counter value is the first visible pixel, which line counter value is the first visible line, and on which clock does clearing control bit 1 latch both counters?"
impact: medium
impact_note: "light-pen style reads and raster-timed code"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4189 — Beam registers: offset to the picture and latch moment

- **Question** — Which horizontal counter value is the first visible pixel, which line counter value is the first visible line, and on which clock does clearing control bit 1 latch both counters?
- **Why it matters** — The counters are how a program learns where the beam is. An offset error moves every mid-frame effect by the same amount.
- **What the references say** — Hardware measurements published by Boris in 2024 give the counter ranges (X from `$00` to `$E3`, Y stepping when X passes `$CE` to `$CF`, Y held at `$F7` in vertical blank) and the read-order dependency in follow mode (`single-source`, measured). They do not tie the counters to pixel positions.
- **How it could be settled** — A test program that changes the background colour at a known counter value and a capture of the line where the change appears.
- **Current implementation choice** — `top-i8244` implements the measured counter ranges; the first blanked X value is a provisional constant and the latch is taken on the write that clears the bit.
