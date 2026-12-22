---
system: gb
component: "Pocket Sonar echo conversion"
question: "When are samples ready, and what determines their data bits and update rate?"
impact: high
impact_note: "Host echoes cannot yet be calibrated to the bus"
filed_from: "[Barcode Boy](../../crates/top-core/src/gb/barcode.rs) and [Pocket Sonar](../../crates/top-core/src/gb/cart/sonar.rs) specs (issue #821)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2022 — Pocket Sonar echo timing and data conversion

- System — `gb`
- Impact — high
- Source keys and contract — [Pocket Sonar spec §3–§5](../../crates/top-core/src/gb/cart/sonar.rs), #821

## Question

When does a ping emit acoustic energy and make the first echo available? Do time or bus reads advance the converter, and how do gain, sensitivity, range, status or upper data bits relate to the samples?

## Why it matters

A time-paced converter and a read-paced stream respond differently to extra or delayed reads. Physical calibration would be needed to map depth and echo amplitudes to port bytes.

## What the references say

The published counts span several LCD refreshes at longer ranges. The counts measure the guest's read loop. Controlled values show that the game uses the low three bits for shading and literal `$00` for bottom detection. They leave native ADC width, update rate and high-bit drive unresolved. GBE+ draws from a supplied image-derived byte stream. Baxter reports the manual's 20 m rating and a 30 m menu option, with accuracy at 30 m left open. [Baxter, hardware and software observations](https://shonumi.github.io/articles/art13.html), [technical notes `4db249fe`, lines 48–206](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Pocket_Sonar.txt#L48-L206), [GBE+ `4db249fe`, `mbc1.cpp:238–378`](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/dmg/mbc1.cpp#L238-L378).

## How it could be settled

Capture the control strobes and transducer output together under controlled echo conditions. Compare early, repeated and skipped reads with the same echo input, and vary range and zoom while holding the target fixed. Observe the complete data bus and IF while probing for sample-ready signalling.

## Current implementation choice

Stage 1 defines sample bytes supplied by recorded host profiles. Advance the profile on a real read and hold its last byte after exhaustion. The profile does not assign physical timing or separate control/status registers.
