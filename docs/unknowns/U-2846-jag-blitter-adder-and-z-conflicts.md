<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2846 — Carry gates, arithmetic conflicts and pixel depth inhibit

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

Which carry combinations and mixed colour/Z operations produce silicon results that differ from the reference?

## How it could be settled

Sweep carry boundaries and signed extremes with TOPBEN and TOPNEN independent, then vary Z controls and BKGWREN while recording lane data and write strobes.

## Current implementation choice

Use the arithmetic ordering and ordinary depth predicate in notes 8, 9, 12 and 14.
