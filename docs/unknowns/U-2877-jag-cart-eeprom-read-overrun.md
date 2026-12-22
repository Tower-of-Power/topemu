---
system: jag
component: "cartridge EEPROM"
question: "Do retail parts stop, repeat or continue with the next word when clocked past D0?"
impact: low
impact_note: the common driver sends one command per word
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2877 — DO after the sixteenth data bit

- System — `jag`
- Impact — low
- Source keys and contract — [cartridge specification](../../crates/top-cart/src/microwire.rs), S-JAG-IO #571, M-JAG epic #523

## Question

Do retail parts stop, repeat or continue with the next word when clocked past D0?

## Why it matters

A program reading several words with one command would get different data.

## What the references say

Virtual Jaguar returns to idle. MAME shifts ones for the 93C46. Microchip documents sequential read; other makers differ. Pins and line citations are in the specification.

## How it could be settled

Clock 48 bits from one READ on real cartridges.

## Current implementation choice

DO reads 1 after D0 (Virtual Jaguar).
