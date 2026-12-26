---
system: tdo
component: "CLIO raster timing"
question: "Where are the active aperture, counter and half-line boundaries on production boards?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1043 — Raster apertures and parity boundaries

- **Question** — Where are the active aperture, counter and half-line boundaries on production boards?
- **Why it matters** — Scanline deadlines, display initialization and the native hash depend on aperture and half-line cut phase.
- **What the references say** — FZ-1 Technical Guide §3-1-3 gives 780 NTSC dots per line. The regional service manual §1-5 gives 14.75 MHz PAL. Opera opera_timing.h:4–8 and MAME 3do.cpp:577–607 approximate whole fields differently. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Capture pixel clock, display enable, H/V sync and CLIO counters on NTSC and PAL boards across both parities and supported progressive modes. Compare forced fetch and first/last visible dot.
- **Which field is the upper one** — In US 5,481,275 (The 3DO Company, Fig. 2, the field F1 and field F2 passes) one pass over source lines k-1 and k gives display row k in F1 and row k-0.5 in F2, so F2 is the upper field of the pair. The patent does not say which value of `F0` counts F2. On four still screens of one disc each row of the modeled field with `F0` = 1 lies between two neighbouring rows of the plain field. With it as the upper row, the sum of the steps between neighbouring rows equals that of the plain field (4.60 M, 5.15 M, 6.20 M, 5.55 M), and with it as the lower row the sum is 1.7 to 1.8 times as high. The host picture therefore shows `F0` = 1 as the upper field. A trace of `F0` against the half-line phase of the vertical sync would settle it.
- **Current implementation choice** — Use the nominal region clocks and interlaced standard line totals. Calibrate apertures and counters against board traces. The crate currently contains the specification only.
