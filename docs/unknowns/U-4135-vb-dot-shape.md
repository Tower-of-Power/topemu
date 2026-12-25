---
system: vb
component: "Display geometry"
question: "What is the shape of a dot as the eye sees it?"
impact: low
impact_note: "the proportions of every picture"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4135 — Shape of a dot

**Question** — The rows are 224 LEDs and the 384 columns come from the movement of the mirror. How wide is a dot in the finished picture, compared with its height?

**Why it matters** — It sets the proportions of the picture on a normal screen.

**What the references say** — The research note gives the size of the picture in dots and no size of the image. No measurement was found in it.

**How it could be settled** — Photograph a test picture with a large square through the lens of a console, square to the axis, and measure it.

**Current implementation choice** — Dots are square, so one eye is 12:7. The number is in `top-session` (`vb/present.rs`) and is presentation only.
