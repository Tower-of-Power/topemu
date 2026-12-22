---
system: sms
component: "YM2413 reset"
question: "Does an 80-clock `IC` pulse clear phase, envelope, LFO and the LFSR, or only the registers?"
impact: medium
impact_note: the first frame after reset
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0487 — YM2413 IC pulse versus the cold digital image

- System: `sms`
- Component: YM2413 reset
- Impact: **medium** — the first frame after a real `IC` pulse
- Source keys: see *What the references say*.

## Question

Does the minimum `IC` low pulse (80 master clocks) produce the cold digital image in the spec, or does it clear only the programmer-visible registers? What do MO and RO do while `IC` is low, and how long does the analog output take to recover?

## Why it matters

The cold image itself is specified as the die schedule's reset: every operator in release at level 127, phases clear, noise clear, pin latches 0 until a driver runs. That image is a struct initialization, not a measurement of the pin. A pulse that leaves a phase accumulator running will click. Analog recovery belongs with the system spec once the digital result is known.

## What the references say

- **YM2413 Application Manual §§VI–VII** — `official`. `IC` low clears the registers. Minimum width NICW is 80 master clocks. No statement about phase, envelope, LFO, LFSR, or the analog pins during the pulse.
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:293-326`** — `single-source` for the full digital image. The spec lists that image. The model supplies no pin-pulse measurement. DS1001 forces rhythm on and is not the SMS part.

## How it could be settled

Pulse `IC` for 80 φM while a note is sounding and capture MO/RO from the falling edge through the next few frames. A second capture with a pulse shorter than 80 clocks shows whether the minimum width is real.

## Current implementation choice

The model treats reset as the cold digital image. It provisionally keeps the exponent at zero until the first operator reaches that stage. This chooses +1 over +2 at the affected cold output step. Shorter pulses, the pins during the pulse, and analog recovery stay open.
