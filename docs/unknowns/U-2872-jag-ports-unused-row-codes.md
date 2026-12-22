---
system: jag
component: controller ports
question: "What do the J and B lines read for codes with no or several low bits without a Team Tap (idle, socket 0 echo, or wired combination of rows), and what does the low byte of `$F14000` return?"
impact: low
impact_note: only programs that select unused codes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2872 — Lines read for non-standard row codes

- System — `jag`
- Impact — low
- Source keys and contract — [port specification](../../crates/top-core/src/jag/ports.rs), S-JAG-IO #571, M-JAG epic #523

## Question

What do the J and B lines read for codes with no or several low bits without a Team Tap (idle, socket 0 echo, or wired combination of rows), and what does the low byte of `$F14000` return?

## Why it matters

A program that probes sockets without detecting the tap reads phantom input or none.

## What the references say

Virtual Jaguar reads idle. MAME ANDs every row whose select bit is low. The Atari manual warns of a possible socket 0 echo. Pins and line citations are in the specification.

## How it could be settled

Run a probe on a real console that writes all 256 port nibble pairs with known switches held and logs both registers.

## Current implementation choice

Follow Virtual Jaguar: non-standard codes read idle.
