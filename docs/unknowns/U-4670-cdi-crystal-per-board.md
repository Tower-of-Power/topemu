---
system: cdi
component: "CD-i clocks"
question: "What is the exact video crystal frequency on each CD-i board and region, and is the processor clock crystal / 2 on every board?"
impact: medium
impact_note: "frame rate, audio and video drift, timer period"
filed_from: "[CD-i timing](../../crates/top-cdi/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4670 — Crystal value per board and region

## Question

What is the exact video crystal frequency on each CD-i board and region, and is the processor
clock crystal / 2 on every board?

## Why it matters

Every clock of the machine derives from it. An error of 100 ppm moves the field rate and the
timer by the same amount, which shows in long recordings and in comparisons with a reference.

## What the references say

The MCD212 datasheet prints 30 MHz and 30.2097 MHz, with 1920 clocks per line (official,
rounded). A measurement on a CDI 470 gives 30.0000 MHz and 30.2098 MHz at the processor
oscillator pin and half of it for the processor clock (write-up, one board). An encyclopaedia
entry gives about 15.5 MHz for the processor (low confidence).

## Current behaviour

`timing::Standard::crystal_hz` uses 30 000 000 Hz and 4 320 000 000 / 143 Hz (the colour
television line rate times 1920); the processor clock is the crystal divided by 2.

## How to resolve

Read the crystal marking in the service manuals per board; measure a 60 Hz Mono-I player.
