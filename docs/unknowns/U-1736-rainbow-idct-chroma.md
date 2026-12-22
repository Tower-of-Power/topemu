---
system: pcfx
component: "HuC6271 (RAINBOW)"
question: "What precision and rounding does the chip's inverse DCT use, and are U and V repeated or interpolated when they are doubled to 16 by 16?"
impact: low
impact_note: "±1 sample differences and chroma edges"
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1736 — Rainbow IDCT precision and chroma upsampling

- **Question** — What precision and rounding does the chip's inverse DCT use, and are U and V repeated or interpolated when they are doubled to 16 by 16?
- **Why it matters** — Exact pixel values, and therefore chroma-key hits on decoded pictures, depend on both.
- **What the references say** — The reference uses its own fixed-point transform and repeats chroma samples; interpolation is an option, off by default (ref). The specification's integer transform differs from the reference's by at most 1 in a sample over random blocks (measured on the arithmetic, not on hardware). No public HuC6271 manual is known. Pinned citations are in the [HuC6271 specification](../../crates/top-huc6271/src/lib.rs).
- **How it could be settled** — Capture hard-edged chroma and full-range DCT patterns from a console with a calibrated capture.
- **Current implementation choice** — The 12-bit basis of the specification with one final rounding; nearest-sample chroma. Differential tests allow ±1 per component.
