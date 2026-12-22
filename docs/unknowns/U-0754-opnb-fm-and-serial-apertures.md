---
system: ngcd
component: "OPNB FM strobes and DAC"
question: "Where do pitch latches and operator writes take effect across the four OPNB channel paths? Which clock edges latch the stereo serial words after mixing, and what are the exact clip codes and zero crossings?"
impact: low
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0754 — OPNB FM strobes and serial DAC apertures

- **Question** — Where do pitch latches and operator writes take effect across the four OPNB channel paths? Which clock edges latch the stereo serial words after mixing, and what are the exact clip codes and zero crossings?
- **Why it matters** — Pitch-modulated or fast-written effects can differ despite identical operator tables, and pin-level DAC output is needed for measured board models.
- **What the references say** — Yamaha gives the register pairs, four channels and external YM3016 interface (official). Upstream ymfm keeps the pitch-high latch after the low write and shares it across banks (`ref: ymfm@7c14828:src/ymfm_opn.cpp:145-165`); Geolith's modified ymfm consumes it once per bank and class. Both render at a whole FM sample. The die-derived model has distinct rotating register and serial shifter phases. Tower's OPN2 code uses a different, characterized nine-bit output path. Single-source per OPNB timing model. [Yamaha manual](https://www.ajworld.net/neogeodev/ym2610am_en.html), `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:237-263,1024-1053`, `ref: YM2608-LLE@7a2aca7:fmopna_impl.c:739-817,5399-5467,5509-5512`.
- **How it could be settled** — Capture Phi S, OP0, SH1/SH2 and Z80 writes. Sweep single- and multi-carrier patterns, clips, both pan gates, swaps of high/low pitch writes and large signed amplitudes crossing zero. Include a reset and isolate SSG and ADPCM-A from the FM trace.
- **Current implementation choice** — Use Geolith/ymfm sample-level output with the external DAC route and the persistent shared pitch latch of upstream ymfm (Geolith's one-use latch is a recorded divergence). Reserve test registers and leave serial latch phase and analog quantization for corroborated evidence.


OPNB §1.2 leaves $A4/$A7 in both banks and $AC–$AE in bank B outside the
supported pitch-register map. In this baseline, these writes leave the
pitch latches alone. A follow-up capture can establish whether these
addresses update a latch on the chip.
