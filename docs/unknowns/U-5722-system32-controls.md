---
system: arcade
component: "System 32 Cabinet I/O"
question: "When do control outputs, ADC samples and trackball latches change relative to bus accesses?"
impact: medium
impact_note: "Split reads can tear. Steering, recoil, gun calibration and reset polarity affect play."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5722 — System 32 Cabinet I/O

## Question

When do control outputs, ADC samples and trackball latches change relative to bus accesses?

## Why it matters

Split reads can tear. Steering, recoil, gun calibration and reset polarity affect play.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [I 121–164] leaves the clock mode incomplete. [D 1491–1516,
2073–2104, 2305–2367, 5486–5493], [A 81–132] and [T 95–106, 377–386] model serial shifts
and counter reads without measuring cabinet limits or switch filtering.

## How it could be settled

Sweep a calibrated input ramp across channel writes. Pulse each quadrature axis through
carry between reads. Capture select, reset, serial data and output pins for direction
changes, switch edges and clock mode.

## Current implementation choice

No driver yet. Sample at channel selection, latch per counter access and expose raw output
edges. Keep actuator strength and calibration outside the chip.
