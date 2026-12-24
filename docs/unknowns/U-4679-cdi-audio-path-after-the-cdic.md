---
system: cdi
component: "Audio path"
question: "What lies between the CDIC and the audio output: the order of attenuator, de-emphasis and converter, the size of an attenuation step, and what is heard when an audio map stops?"
impact: low
impact_note: "level and tone of every sound; no program can see it"
filed_from: "[CD-i machine assembly](../../crates/top-machine-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4679 — Audio path after the CDIC

## Question

What lies between the CDIC and the audio output: the order of attenuator, de-emphasis and
converter, the size of an attenuation step, and what is heard when an audio map stops?

## Why it matters

It decides the level and the tone of everything the player plays, and whether sound ends with a
click. No program can read any of it back.

## What the references say

MAME, `src/mame/philips/cdicdic.cpp:351-496` and `src/mame/philips/cdislavehle.cpp:38-46` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) applies de-emphasis to ADPCM
at its own rate, and then four gains from a table that falls by about 1 dB a step up to step 44.
From step 45 on nothing is heard. It applies neither to CD audio. At power on all four gains are at
their highest, which adds both sides in both outputs (`:1472`). A sector is handed over whole when
it starts, so its rest is heard after a program stops the map.

The Green Book (chapter IV, `official`) gives the emphasis flag of an ADPCM sector. The CD audio
standard gives 50 µs and 15 µs as its time constants. No schematic was read for the parts that do
this work, and no measurement of a player was found.

## Current behaviour

`top-machine-cdi` (`sound.rs`) filters the emphasis at the rate of the source, converts to 44.1 kHz,
applies the gains in steps of exactly 1 dB, and converts to the rate of the host. CD audio takes the
same way, with the emphasis bit of its Q channel. After a reset each side goes to its own output
unchanged until the program sets the gains. A sector that plays when a map stops is heard to
its end.

## How to resolve

Read the schematic of a Mono-I player for the converter and the attenuator, and record the line
output for a tone at several attenuation settings, with and without emphasis, and for a map that a
program stops in the middle of a sector.
