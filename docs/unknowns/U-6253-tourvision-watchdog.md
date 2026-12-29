---
system: arcade
component: "TourVisión watchdog"
question: "Is address 0xD000 a hardware watchdog timer and what resets it?"
impact: low
impact_note: "fault recovery on wedged management BIOS"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6253 — Watchdog at 0xD000

## Question

Does a write to `0xD000` kick a hardware watchdog circuit, what is its timeout period, and does it reset only the `D8085AHC` or both CPUs?

## Why it matters

Healthy BIOS execution writes `0xD000` regularly; faulty homebrew or hang states would reset on real hardware if a watchdog is fitted.

## What the references say

MAME `src/mame/pce/tourvis.cpp:46, 209, 547` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) maps `0xD000` as a no-op write tagged `watchdog?` (`single-source (MAME)`).

## How it could be settled

Trace the `0xD000` chip-select strobe from the `74LS138N` decoders on a V4 PCB to see whether it feeds `NE555N`, `GD74LS393`, or another reset source.

## Current implementation choice

No driver yet. Ignore writes to `0xD000` until hardware behaviour is traced.
