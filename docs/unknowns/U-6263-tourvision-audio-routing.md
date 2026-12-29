---
system: arcade
component: "TourVisión audio routing and amplifier"
question: "How is stereo PC Engine audio wired to JAMMA, and what differs on V4 integrated?"
impact: low
impact_note: "stereo vs mono output routing and analog gain"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6263 — Stereo JAMMA audio routing and op-amp

## Question

Is right-channel stereo audio consistently wired to JAMMA pins `11 & K` across both V1 and V4 PCBs, how are the two volume pots arranged relative to the mute gate (`8155` `PB4`), and what op-amp/power-amp stage is omitted on V4 integrated?

## Why it matters

Standard JAMMA defines pin `10 / L` as mono speaker only. Confirming stereo routing, mute attenuation (full shutoff vs partial), and analog filtering ensures accurate cabinet audio.

## What the references say

System11 (`?p=1785`) observed two volume pots, reported right-channel routing to JAMMA pins `11 & K` on V1/V4, and noted V4 integrated dropped the op-amp yielding noisier output at equal volume (`hw-measured`). MAME `src/mame/pce/tourvis.cpp:515–518, 579` routes stereo with a `TODO: correct?` comment and toggles output gain strictly between `1.0` and `0.0` via `PB4` (`single-source (MAME)`).

## How it could be settled

Trace the audio path from `HuC6280` L/R pins through `PB4` mute switching, op-amp, dual pots, power amp, and JAMMA pins `10/L/11/K` on V1, V4, and V4 integrated boards.

## Current implementation choice

No driver yet. Plan outputs stereo 48 kHz PCM from `PceMixer` with a binary mute gate controlled by `8155` `PB4`.
