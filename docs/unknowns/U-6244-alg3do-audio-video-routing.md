---
system: arcade
component: "ALG 3DO cabinet A/V routing and PBUS outputs"
question: "How does the Coyote/cabinet harness buffer CRT RGB sync and mono/stereo audio, and do PBUS outgoing bits drive arcade speakers or lamps?"
impact: low
impact_note: "edge details for analog presentation, gun flash timing, and cabinet lamps"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6244 — ALG 3DO cabinet RGB video sync, audio amplification, and PBUS output bits

## Question

How do ALG 3DO cabinets tap RGB/sync from the Panasonic 3DO unit for the arcade CRT monitor (interlaced vs progressive, sync polarity/buffering), how is stereo DSPP audio amplified and mixed (mono cabinet speaker vs stereo), and do any outgoing bits on `0x4D` light guns (bits `7:6` LEDs) or `0xC0` arcade pods drive recoil solenoids, lamps, or coin meters?

## Why it matters

Digital pixels and pre-DAC PCM remain unaffected, but recoil/lamp feedback, mono fold-down, and CRT flash persistence can affect authentic arcade presentation and light-gun timing.

## What the references say

- **Retail 3DO spec** (`crates/top-machine-tdo/src/pbus.rs:195-202,570-577,619-620`) — documents `0x4D` outgoing bits `7:6` as gun LEDs and `0x80` outgoing bits `1:0` as `HC4066` headphone audio routing switches.
- **No Coyote schematic or cabinet wiring diagram** was reviewed for video amplification, speaker mono/stereo mixing, or solenoid drivers.

## How it could be settled

Trace video/audio connectors and outgoing PBUS driver lines on a Coyote PCB and observe oscilloscope levels during game attract and firing sequences.

## Current implementation choice

No arcade driver yet. Plan emits canonical digital VDLP frames (4:3 CRT presentation) and 48 kHz stereo PCM from `TdoAudioState`.
