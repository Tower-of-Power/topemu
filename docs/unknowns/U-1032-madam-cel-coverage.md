---
system: tdo
component: "CEL raster"
question: "How does hardware round edges and order writes when projected source samples share pixels?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1032 — CEL corner precision, clipping and write ties

- **Question** — How does hardware round edges and order writes when projected source samples share pixels?
- **Why it matters** — Shared edges, bow-ties and destination-dependent blends reveal a single missing or duplicate write.
- **What the references say** — Opera Hardware Specification §§3.7.12–3.9 gives fixed-point inputs and half-open line-fill rules. Opera opera_madam.c:1299–1323 and 2892–3687 truncates slopes before drawing and splits geometry into raster paths. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Draw adjacent quads with four-bit subpixel slope differences and a cumulative destination blend. Sweep negative and zero-area regions, ACW/ACCW and TWD, paired versus uncoupled engines, and 10/11-bit CWIN limits.
- **Current implementation choice** — `top-madam::cel` keeps full signed Q16.20 fixed-point precision through edge accumulation and scanline conversion using canonically top-to-bottom oriented half-open edges (`top.1 <= (y << 20) < bot.1`, ceiling X endpoints) so shared edges between adjacent CELs and perspective quads neither crack nor double-draw. `REGCTL1` uses 11-bit inclusive clip bounds (`0..=2047`), `ACSC`/`ALSC` require `CCOBCTL0.ASCALL` and bypass `LRFORM`, `TWD` applies to the first renderable region of the CEL, bow-tie spans are gated per lobe by `ACW`/`ACCW`, and Opera row-major source traversal is preserved for unmeasured overlaps while `LCE`/`ACE` coupling mode is tracked.
