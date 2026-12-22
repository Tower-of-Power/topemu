---
system: a7800
component: "MARIA palette calibration"
question: "What are the useful colour phase and luminance measurements across PAL revisions and across calibrated NTSC units?"
impact: low
impact_note: "Presentation colours vary even with an identical digital raster."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1818 — MARIA palette calibration

**Question** — What are the useful colour phase and luminance measurements across PAL revisions and across calibrated NTSC units?

**Why it matters** — Presentation colours vary even with an identical digital raster.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 provides warm, cool and hot lookup tables in both regions \[3]. The published NTSC diagnostic capture and continued calibration work show a temperature-dependent phase shift \[10].

**How it could be settled** — Capture the full colour ramp with known board part, trim setting, signal chain, temperature and PAL phase. Compare repeated cold and warm captures.

**Current implementation choice** — Keep raw hue/luminance in the raster and use the stock warm NTSC and PAL calibration in presentation when matching A7800.
