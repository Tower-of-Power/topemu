---
system: tdo
component: "CEL pixel arithmetic"
question: "Which bit slices, signed intermediates and corner substitutions apply in exceptional PIXC modes?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1031 — PIXC arithmetic and V/H substitution edge cases

- **Question** — Which bit slices, signed intermediates and corner substitutions apply in exceptional PIXC modes?
- **Why it matters** — Unusual blends and masks can change the stored pen and later video cornerweights.
- **What the references say** — Opera Hardware Specification §§3.6.2, 3.7.7 and 3.15.8 gives selector stages and V/H routing. Portfolio's PIXC table describes an opposite MS=2 component split from Opera opera_madam.c:1818–1985. Opera omits CFBDSUB at 1706–1791. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Sweep component/AMV extremes, USEAV divider code 3, 2S=01 under USEAV, XOR with negate/extend, black replacement and XY parity. Observe raw VRAM halfwords on both read/write base selections.
- **Current implementation choice** — Implemented in CEL3 (#640) using official ordinary PIXC paths, the Opera MS=2/3 component split, reserved POVER=01 falling back to per-pixel decoded P without forcing a framebuffer read, uncoded 8 bpp PLUTPOS H from decoded blue LSB, and BIT0_SEL=3 superseding IPNLSB, all pending hardware capture.
