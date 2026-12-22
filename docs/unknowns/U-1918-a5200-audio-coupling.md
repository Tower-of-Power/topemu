---
system: a5200
component: "Board audio coupling and capture calibration"
question: "Measure the POKEY-pin to TV-audio transfer function and align the reference PCM."
impact: low
impact_note: "bass response and gain."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1918 — Atari 5200 board audio coupling and capture calibration

- System — `a5200`
- Impact — low — bass response, step transients and absolute PCM gain
- Source keys and contract — [ADR-0036 §5](../adr/0036-atari-5200-family.md),
  [ORACLE0](../../corpus/oracles/A5200.md), [U-1926](U-1926-5200-consol-bit3-audio.md)

## Question

What transfer function and gain does each retail 5200 board apply between
the POKEY pin, CONSOL source and TV audio? What timestamp and tolerance
allow a signed PCM comparison with the ORACLE0 recording?

## What the references say

ADR-0036 defines the source levels, ordering and exact 48 kHz phase.
ORACLE0 supplies a single MAME board-output recording without the
absolute core tick of its first sample or a PCM tolerance. It gives a
separate recipe for probing the POKEY output before the board mix.

## Current implementation choice

Profile 1 uses integer first-order AC coupling at approximately 20 Hz
and exact box integration at 48 kHz. The CONSOL gain is the provisional
2,048 PCM units from ADR-0036. The coupling pole is a TopEmu approximation.

## How it could be settled

Measure the POKEY pin and board output together under a swept tone and
an isolated CONSOL step. Record the board revision and gain, and align
a reference capture by recording a timestamped probe write.
