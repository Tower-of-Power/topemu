---
system: ngp
component: "Timer divider and CPU gear"
question: "What are the timer tap periods and gear-switch phase on each console?"
impact: high
impact_note: "raster DMA and audio cadence"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1312 · Timer divider and CPU gear

**Question.** What are the timer tap periods and gear-switch phase on each console?

**Why it matters.** High — raster DMA and audio cadence.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 73–84 gives fc/8 for the first tap. [2] and [3] use 128 console
ticks. [5] uses 256 with a T2 exception and [6] starts at 240. Firmware [4]
FF1040–1052 clamps requests to 4 but cannot establish reset or codes 5–7.

**How it could be settled.** Count T0 and T2 matches per video frame for each tap.
Change gear just before a match and compare the next two intervals. Read $80 before
and after each change and trace reset separately.

**Current implementation choice.** Single-source (ares) [2], use
128/512/2048/32768 master ticks and retain prescaler phase. Gear defaults to 4 with a
three-bit exponent.
