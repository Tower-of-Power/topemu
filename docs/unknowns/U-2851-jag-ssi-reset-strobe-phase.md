---
system: jaguar
component: "Jerry: synchronous serial"
question: "What do `SCLK` and `SMODE` hold after reset, and which half of a frame has the word strobe high and carries which channel?"
impact: low
impact_note: programs write both registers before use
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2851 — Serial port reset values and word-strobe phase

- System — `jaguar`
- Impact — low — programs write both registers before use
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

What do `SCLK` and `SMODE` hold after reset, and which half of a frame has the word strobe high and carries which channel?

## Why it matters

`SSTAT` polling and the first sample pair depend on it.

## What the references say

The manuals give the 16-high/16-low strobe and the edges that move data, not reset values or the pin level by channel. Virtual Jaguar resets `SCLK` to 8 and never drives `SSTAT`.

## How it could be settled

A console ROM that reads `SSTAT` around the serial interrupt with `RISING` and `FALLING`.

## Current implementation choice

`SCLK` resets to 8, `SMODE` to 0, and the strobe is high in the first half
of a frame. The receive latch publishes on the rising bit clock that
samples the trailing bit across each word-select transition.
