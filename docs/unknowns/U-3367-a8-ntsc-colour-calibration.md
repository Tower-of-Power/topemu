---
system: a8
component: "NTSC GTIA colour"
question: "Which luminance, hue and saturation does an NTSC XEGS produce at its video output?"
impact: medium
impact_note: "NTSC colours on screen; no effect on the native raster or machine state"
filed_from: "[NTSC presenter](../../crates/top-session/src/a8/present.rs) (issue #1830)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3367 — NTSC XEGS colour calibration

**Question** — How does the NTSC XEGS video output map the GTIA's 256 colour
codes to a calibrated display?

**Why it matters** — The session displays these colours while recording and
comparing the original GTIA codes.

**What the references say** — The [GTIA specification](../../crates/top-gtia/src/lib.rs)
notes 29–31 describe the colour codes and give a reference NTSC decoder and
display correction. The available values do not establish a calibration for
the XEGS console. Confidence is high for the code layout and provisional for
the display colours.

**How it could be settled** — Measure a test screen of all the GTIA codes from
an NTSC XEGS with a calibrated capture path.

**Current implementation choice** — Use the Atari 5200 Reference decoder
without a hardware-specific display correction.
