---
system: arcade
component: "System 32 Multi 32 display and cabinet routing"
question: "Are the two outputs phase locked and how do independent blanking, audio and seat controls line up?"
impact: medium
impact_note: "A phase error can pair pictures from different frames or send feedback to the other seat."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5750 — System 32 Multi 32 display and cabinet routing

## Question

Are the two outputs phase locked and how do independent blanking, audio and seat controls
line up?

## Why it matters

A phase error can pair pictures from different frames or send feedback to the other seat.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 207–230, 2547–2624, 2640–2675, 5522–5554] configures
matching raster rates and two mono paths. [V 2364–2401] uses separate display gates. The
monitor skew and physical motor response are unmeasured.

## How it could be settled

Strobe different markers and audio impulses on each side. Compare both sync outputs, IRQ,
ADC selection and motor control pins as one display is disabled.

## Current implementation choice

No driver yet. Use a shared frame timestamp, separate enables and independent output
hashes. Route by side and leave motor calibration to evidence.
