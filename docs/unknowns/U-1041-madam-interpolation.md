---
system: tdo
component: "CLIO interpolation"
question: "Which coefficients, intermediate widths and rounding rules produce each emitted RGB dot?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1041 — Cornerweight interpolation coefficients and rounding

- **Question** — Which coefficients, intermediate widths and rounding rules produce each emitted RGB dot?
- **Why it matters** — The same palette and framebuffer can yield different post-interpolation RGB888 bytes.
- **What the references say** — Opera Hardware Specification §3.15.8 establishes distance weighting and edge gates but refers to silicon descriptions for the formula. US 5,502,462 Fig. 1B documents the pipeline. Opera opera_vdlp.c:646–795 gives host pixels without the positional filter. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Capture encoder input for impulses and odd-valued ramps across two known CLUT banks. Sweep all H/V positions, both parities, edges, path selectors and blue-bit choices.
- **Current implementation choice** — Retain the official filter structure. Coefficients and integer tie/round rules await measurement. The crate currently contains the specification only.
