---
system: jag
component: "cartridge EEPROM"
question: "Which part do retail boards carry, and how long do WRITE, ERASE, ERAL and WRAL stay busy?"
impact: low
impact_note: programs poll until ready
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2875 — Real EEPROM program and erase times

- System — `jag`
- Impact — low
- Source keys and contract — [cartridge specification](../../crates/top-cart/src/microwire.rs), S-JAG-IO #571, M-JAG epic #523

## Question

Which part do retail boards carry, and how long do WRITE, ERASE, ERAL and WRAL stay busy?

## Why it matters

Save loops poll the busy line, so the time is guest visible.

## What the references say

MAME uses 1.75, 1 and 8 ms. Virtual Jaguar reports busy for one sample. The 93C46 data sheet gives maxima of 2, 6 and 15 ms. Pins and line citations are in the specification.

## How it could be settled

Measure on a real cartridge with a probe that counts timer ticks while DO is low.

## Current implementation choice

MAME figures in emulated time.
