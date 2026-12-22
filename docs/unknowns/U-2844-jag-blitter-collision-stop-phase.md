---
system: jaguar
component: "Collision stop timing and bus ownership"
question: "At which transfer edge do stop, resume and abort change counters, pointers and bus ownership?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2844 — Collision stop timing and bus ownership

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

At which transfer edge do stop, resume and abort change counters, pointers and bus ownership?

## How it could be settled

Trigger each comparator on the first, middle and last pixel with and without Z writes. Record bus grant, status, pointers, count and the transfer after each strobe.

## Current implementation choice

Use the documented collision gate and provisional resume/abort rules in note
10. The stopped operation has no bus request or deadline. Resume schedules
retirement of the held slot on the next Tom tick. Abort publishes the
current pointers, discards the operation and does not signal completion.
