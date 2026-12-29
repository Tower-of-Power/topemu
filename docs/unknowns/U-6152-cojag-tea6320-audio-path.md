---
system: arcade
component: "CoJag TEA6320T and AK4310VM audio path"
question: "How do misc_control bits D6..D4 drive the TEA6320T volume/fader I2C bus and how do JAMAUD and JSP1–JSP4 jumpers mix stereo/mono/subwoofer output?"
impact: low
impact_note: "operator volume buttons, mute, and stereo/subwoofer mix"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6152 — TEA6320T I2C volume control, AK4310VM latency, and speaker jumper routing

## Question

How do `misc_control` bits `D6` (audio mute & reset, active-high), `D5` (I²C SDA, inverted on write/readback), and `D4` (I²C SCL) program the Philips `TEA6320T` fader/volume/tone preamplifier (I²C address, ACK readback on `D5`, attenuation curve), what is the exact digital filter delay of the `AK4310VM` DAC relative to Jerry I²S frames, and how do the `JAMAUD` and `JSP1–JSP4` jumpers sum left/right/subwoofer channels into `TDA1554Q`?

## Why it matters

CoJag cabinets adjust volume via cabinet `VOLUMEUP`/`VOLUMEDOWN` buttons (`GPIO3` bits 5:4) and GUTS Audio Test rather than a software-only mixer. Without decoding `TEA6320T` I²C transactions and mute (`D6`), operator volume changes and mute strobes have no audible effect.

## What the references say

M1 58–59, 85–90, 162–165, 175–183, 244–265, 580–626, 1677–1682 (`single-source (MAME)`) identifies `AK4310VM`, `TEA6320T`, `ST91D314`, `TDA1554Q`, and jumpers `JAMAUD`/`JSP1–JSP4`, documents `misc_control` bits `D6..D4` (with `D5` inverted), and leaves `TEA6320T`, `D6` mute, and the subwoofer speaker unimplemented (routing Jerry `L_DAC`/`R_DAC` straight to two 16-bit DACs).

## How it could be settled

Read the Philips `TEA6320T` and AKM `AK4310VM` datasheets alongside the TM-405 Chapter 5 audio schematic, and log `misc_control` writes when pressing `VOLUMEUP`/`VOLUMEDOWN` or muting in GUTS.

## Current implementation choice

No driver yet. Plan emits pre-DAC stereo PCM from `top-jerry` via `StereoBox`, then models a clean `TEA6320T` I²C slave + `D6` mute stage in M4 once bit-bang waveforms are verified against GUTS.
