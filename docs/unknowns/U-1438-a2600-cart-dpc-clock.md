---
system: a2600
component: cartridge
question: "What are the measured oscillator frequency and tolerance, and which bus events clock or reset the hardware PRNG?"
impact: medium
impact_note: "Tone pitch and generated random sequences can diverge from the reference."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1438 — DPC oscillator and PRNG clocks

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

What are the measured oscillator frequency and tolerance, and which bus events clock or reset the hardware PRNG?

## Why it matters

Tone pitch and generated random sequences can diverge from the reference.

## What the references say

Stella d3b63f6 defaults to 20 kHz and clocks the PRNG on its mediated cartridge accesses (src/common/AudioSettings.hxx:52–65 and src/emucore/CartDPC.cxx:77–104,139–154,251–326). MAME c94e98d uses 18.4 kHz and a zero PRNG reset seed (src/devices/bus/vcs/dpc.cpp:32–99,180–225). Crane gives 42 kHz for a preferred patent embodiment, not a production measurement. Confidence is high for the code differences and low for a silicon frequency.

## How it could be settled

Measure oscillator periods on several Pitfall II boards and sample PRNG values with controlled interleaved instruction fetches on and off the cartridge.

## Current implementation choice

Use the Stella 20 kHz profile with rational guest-time conversion and the reference PRNG access schedule.
