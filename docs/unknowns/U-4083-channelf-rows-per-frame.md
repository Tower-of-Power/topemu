---
system: channelf
component: "Channel F video"
question: "Does the first NTSC board count 65 or 66 rows per frame?"
impact: medium
impact_note: "frame rate and CPU clocks per frame differ by 1.5%"
filed_from: "[Channel F board specification](../../crates/top-channelf/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4083 — Rows per frame on the first NTSC board

**Question** — Does the vertical counter of the first NTSC board reset after 65 rows (260 scanlines) or 66 rows (264 scanlines)?

**Why it matters** — It sets the frame length (29,120 or 29,568 CPU clocks), the frame rate (about 61.5 or 60.5 Hz), the stretched phase of the tones and the position of the low tone's pulses.

**What the references say** — The patent's description says 65 rows (official, prose). The redrawn schematic decodes the reset when counter bits "64V" and "2V" are both high, which is row 66 (official drawing, our reading). The hardware wiki's sound page assumes broadcast line and field rates, which match neither (wiki).

**How it could be settled** — A frame-rate measurement of the video output, or counting scanlines between vertical sync pulses on a capture.

**Current implementation choice** — 66 rows, following the schematic.
