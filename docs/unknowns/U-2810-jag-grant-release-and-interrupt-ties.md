---
system: jaguar
component: "Arbitration"
question: "Which Tom edge makes a competing request, CPU interrupt assertion, INT2 effect or release visible to arbitration?"
impact: high
impact_note: "deterministic grants when a transfer ends as priority changes."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2810 — Grant, release and interrupt ties

- System — `jaguar`
- Impact — high
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

Which Tom edge makes a competing request, CPU interrupt assertion, INT2 effect or release
visible to arbitration?

## Why it matters

This affects deterministic grants when a transfer ends as priority changes.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 8, 17, 29, 121–122
defines ordering and safe transfer boundaries (official). [Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
uses aggregate stall charges.

## How it could be settled

Sweep request and IRQ changes one system tick to either side of the final memory beat.
Capture XPCLK and the requesting masters' bus strobes.

## Current implementation choice

Complete the ending transfer, apply visible changes and arbitrate by the priority table at
each free boundary.
