---
system: jag
component: "cartridge EEPROM"
question: "Which cartridges fit a 93C56 or larger, and which fit no EEPROM?"
impact: medium
impact_note: save data
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2874 — Cartridges with a larger EEPROM or none

- System — `jag`
- Impact — medium
- Source keys and contract — [cartridge specification](../../crates/top-cart/src/microwire.rs), S-JAG-IO #571, M-JAG epic #523

## Question

Which cartridges fit a 93C56 or larger, and which fit no EEPROM?

## Why it matters

A wrong address width desynchronises every command and loses saves.

## What the references say

Virtual Jaguar and MAME fit a 93C46 to every cartridge. Pins and line citations are in the specification.

## How it could be settled

Board photographs or a program trace showing the address width, recorded by image SHA-1.

## Current implementation choice

93C46 unless a cited row says otherwise; the exception table is empty.
