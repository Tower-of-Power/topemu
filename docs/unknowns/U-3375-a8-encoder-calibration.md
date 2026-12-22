---
system: a8
component: "Trak-Ball and mouse encoders"
question: "What are the per-revision mechanical steps, stationary startup levels and speed response?"
impact: low
filed_from: "[Controller peripherals](../../crates/top-a8/src/controller_peripherals.rs) (issue #1837)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3375 — Trak-Ball and mouse encoders response

**Question** — What are the per-revision mechanical steps, stationary startup levels and speed response?

**Why it matters** — Software that samples the controller's raw inputs can
observe differences from the compatibility profile.

**What the references say** — Atari’s CX22 service manual and the Martin Korth circuit notes document the encoder and the two CX22 configurations. Altirra 4.40 and Atari800 use different synthetic deadlines. The Altirra hardware manual gives a 100 counts-per-inch mouse as a sampling example, without attributing that scale to either stock mouse.
See the numbered references in the controller specification.

**How it could be settled** — Measure pin transitions per known distance and speed for each mouse and CX22/CX80 revision, including joystick-mode pulse width versus speed.

**Current implementation choice** — Use Altirra’s native timed steps and startup values. Represent joystick mode with the existing digital joystick interface.
