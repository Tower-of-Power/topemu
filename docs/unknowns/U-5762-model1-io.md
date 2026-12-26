---
system: arcade
component: "Model 1 Cabinet I/O and retention"
question: "How are mailbox bytes timed, analog channels calibrated and I/O settings retained?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5762 — Cabinet I/O and retention

## Question

How are mailbox bytes timed, analog channels calibrated and I/O settings retained?

## Why it matters

Pedal idle, yoke travel and EEPROM defaults affect calibration and service tests.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 610–620, 1080–1259, 1386–1387] bypasses the slave and supplies reference input ranges.
[I 35–44, 133–154] describes a 93C45 but selects 93C46 word access. [J 68–80, 139–189]
adds backup RAM. [Q 90–100] supplies fixed status.

## How it could be settled

Trace both ends of a mailbox transfer on each I/O generation, sweep calibrated voltages,
switch panels during conversion and power-cycle after a service write. Compare cold racing
and Formula EEPROM identities.

## Current implementation choice

No driver yet. Keep per-set seeds, mailbox, ADC and serial pins independent. Do not infer
a Formula seed from its parent.
