---
system: a8
component: "XG-1 light gun"
question: "In what units is the XG-1 compatibility threshold 104 compared with the accumulated optical response?"
impact: low
filed_from: "[Controller peripherals](../../crates/top-a8/src/controller_peripherals.rs) (issue #1837)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3379 — XG-1 detector threshold units

**Question** — In what units is the XG-1 compatibility threshold 104 compared
with the accumulated optical response?

**Why it matters** — Dividing the weighted sum by 289 gives at most 16,
so comparing that quotient directly with 104 cannot qualify even an entirely
white window. The single-white-pixel vector constrains the valid threshold
but does not pin down the behavior with dimmer pixels.

**What the references say** — The controller peripherals specification §6
calls for scaling by 289 and gives a threshold of 104. Its black and
single-white-pixel vectors describe the expected ends of the response.

**How it could be settled** — Clarify the scale of the reference threshold
and capture the first qualifying row for several calibrated brightness levels.

**Current implementation choice** — Compare the accumulated sum with 104 in
squared brightness units, equivalently compare the scaled sum with 104/289.
Keep this comparison local to the optical detector.
