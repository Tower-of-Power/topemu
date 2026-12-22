---
system: jaguar
component: "Jerry: interrupt controller / CD"
question: "Is the interrupt the CD BIOS redirects to the GPU the serial port's (enable 5) or the external input's (enable 0)?"
impact: medium
impact_note: "the CD read path depends on it"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2853 — Which Jerry source the CD BIOS GPU handler takes

- System — `jaguar`
- Impact — medium — the CD read path depends on it
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Is the interrupt the CD BIOS redirects to the GPU the serial port's (enable 5) or the external input's (enable 0)?

## Why it matters

The wrong source never wakes the handler and CD reads hang.

## What the references say

The CD-ROM manual (15 June 1995, p.7) calls it Jerry's I2S interrupt. Virtual Jaguar delivers the CD request as the external source.

## How it could be settled

S-JAG-CD (#562): read the `JINTCTRL` value the CD BIOS writes in a reference trace of a CD read.

## Current implementation choice

Jerry forwards any enabled source to GPU interrupt 1; the CD unit raises the external source.
