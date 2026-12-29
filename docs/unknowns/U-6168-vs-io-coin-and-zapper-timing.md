---
system: arcade
component: "Vs. System coin I/O and serial Zapper"
question: "What electrical conditioning applies to $4016 coin/service inputs and $4020 coin-counter writes, and what optical decay window governs the Vs. serial Zapper?"
impact: medium
impact_note: "credit registration, coin-meter edges, and light-gun hit detection"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6168 — Vs. System coin pulses, $4020 strobe, and serial Zapper timing

## Question

1. Are Vs. System coin-chute inputs (`$4016` bits 5–6) and the service switch
   (`$4016` bit 2) raw debounced switch levels or monostable pulse-shaped
   signals, and what address mask decodes `$4020` coin-counter writes?
2. On the 8-bit serial Vs. Zapper (*Vs. Duck Hunt*, *Vs. Hogan's Alley*, *Vs.
   Gumshoe*, *Vs. Freedom Force*), what is the exact bit polarity of bit 6
   (light sense) and bit 7 (trigger) at the `OUT0` strobe, and does its
   photodiode demodulator window match the retail NES Zapper on 15 kHz RGB CRTs?

## Why it matters

Vs. games reject coin pulses that are too short (missed between VBlank polls)
or too long (treated as a jammed coin chute alarm). Incorrect serial Zapper bit
polarity or optical persistence breaks shooting games at boot or during hit
detection.

## What the references say

NESdev (`N4`, `N5`), MAME (`M1`), and Mesen2 (`E2`) agree (`consensus`) on the
`$4016` coin/service bit positions and the Vs. Zapper's 8-bit serial shift
format (with bit 4 fixed `1` as the presence signature). However, `M1` and `E2`
rely on empirical pulse lengths for coin drops and approximate optical window
durations for the Vs. Zapper rather than oscilloscope captures on an arcade RGB
CRT (`single-source`).

## How it could be settled

Trace the coin input and `$4020` decode gates in the `MDS-01..05` schematics
(`S1`), and capture a physical Vs. Zapper's serial shift output on a logic
analyser while aimed at a bright white box on a 15 kHz RGB arcade monitor.

## Current implementation choice

No driver yet. Plan exposes raw timestamped cabinet coin switches (leaving
host pulse duration configurable in the input layer) and reuses TopEmu's
raster-timed optical sensor model adapted to the 8-bit serial shift register.
