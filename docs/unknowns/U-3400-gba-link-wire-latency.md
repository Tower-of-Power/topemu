---
system: gba
component: "GBA link cable wire latency"
question: "Is a model in which a level driven on SC, SD or SO reaches the other console one master cycle later distinguishable from the hardware, or from today's same-edge model, by any software?"
impact: medium
impact_note: "decides whether the Game Boy Advance link can become a bench cable (ADR-0040 C8)"
filed_from: "[ADR-0040](../adr/0040-multi-machine-bench.md) §2.7 C8"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3400 — GBA link cable wire latency

## Question

The fused link composition resolves the shared wires of the Game Boy Advance
link with no latency: one immutable pin vector is computed from every seat's
drive and presented to every seat inside the same oscillator edge, in
several phases of that edge. Would a model in which a driven level reaches
the other consoles one master cycle later (375 ticks of the Game Boy Advance
domain, about 59.6 ns; `crates/top-time/src/gba.rs:98-99`) give a different
result for any software, and which of the two is closer to the hardware?

## Why it matters

The multi-machine bench (ADR-0040) schedules independent machines joined by
a cable under a law that needs a latency of at least one receiver tick. The
Game Gear, Game Boy and Lynx models already have one. The Game Boy Advance
model does not, so its link stays a fused composition (rule C8) until this
is answered. Multiplayer, Normal mode at its fast rate, general-purpose pin
polling, multi-boot and third-party accessories all sit on these wires.

## What the references say

- Our code: the pin vector and its same-edge resolution are in
  `crates/top-core/src/gba/link.rs` (`levels`, `resolve`, `step`); the serial
  unit's rules are in the header of `crates/top-core/src/gba/sio.rs`.
  Confidence: this is the current implementation choice, not hardware
  evidence.
- Physics: a cable of about one metre propagates in a few nanoseconds, an
  order of magnitude below one master cycle, and the receiving console
  synchronises an external input to its own clock. Neither figure has been
  measured for this hardware. Confidence: unverified.
- No source read so far states the input synchronisation delay of the SIO
  pins. U-2677 and U-2678 record the neighbouring questions (first Normal
  edge, general-purpose synchronisation delay, multiplayer handoff and live
  pin readback).

## How it could be settled

1. Analysis without hardware: enumerate every place where one seat samples a
   wire in the same edge another seat changes it, and decide for each whether
   a delay of one master cycle can change an observable value. If none can, the two
   models are equivalent for software and the choice is free.
2. A two-console test program that drives a pin from a timed store on one
   console and samples it in a tight loop on the other, comparing the first
   edge on which the change is seen against both models.
3. A logic-analyser capture of SC, SD, SI and SO on two linked consoles
   (queued for the hardware lab).

## Current implementation choice

Same-edge resolution in the fused composition `GbaLink`. The bench does not
change it: the Game Boy Advance link stays fused, as one seat with several
screens, until this unknown is settled.
