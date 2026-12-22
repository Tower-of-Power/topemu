---
system: a8
component: "XG-1 light gun"
question: "How do the XG-1 sensor aperture, luminance threshold, latency and pulse width vary with aim and CRT?"
impact: low
filed_from: "[Controller peripherals](../../crates/top-a8/src/controller_peripherals.rs) (issue #1837)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3378 — XG-1 light gun response

**Question** — How do the XG-1 sensor aperture, luminance threshold, latency and pulse width vary with aim and CRT?

**Why it matters** — Software that samples the controller's raw inputs can
observe differences from the compatibility profile.

**What the references say** — The Antic XEGS article observes brightness and coordinate dependence. Altirra 4.40 has a synthetic brightness window and takes its 17-cycle pulse duration from CX75 evidence. The Altirra hardware manual’s measured optical response concerns the CX75 rather than the XG-1.
See the numbered references in the controller specification.

**How it could be settled** — Use a single bright pixel and moving bars of known hue and intensity on a CRT. Capture video sync and pin 6 together; vary aim, CRT settings and trigger state.

**Current implementation choice** — Use the reference detector and calibrated beam coordinate with a 17-cycle pulse and the board’s ANTIC input edge.
