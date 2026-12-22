---
system: a7800
component: "Which titles require the XG-1, and its trigger circuit"
question: "Which of Alien Brigade, Crossbow, Barnyard Blaster, Meltdown and Sentinel require the gun rather than merely support it, and what is the XG-1 trigger circuit behind the 0-at-rest reading?"
impact: low
filed_from: "[Atari 7800 I/O specification](../../crates/top-core/src/a7800/io.rs) (S-A78-IO #588) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1844 — Which titles require the XG-1, and its trigger circuit

- System — `a7800`
- Impact — low
- Source keys and contract — Atari 7800 I/O specification (`crates/top-core/src/a7800/io.rs`, issue #588), M-A78 epic #535

## Question

Which of Alien Brigade, Crossbow, Barnyard Blaster, Meltdown and Sentinel require the gun rather than merely support it, and what is the XG-1 trigger circuit behind the 0-at-rest reading?

## Why it matters

Decides the default device per catalog entry, and how an output-configured pin 1 interacts with the trigger.

## What the references say

MAME's software list marks all five as light-gun titles. ProSystem's database gives Barnyard Blaster, Meltdown and Sentinel the light-gun type and Alien Brigade and Crossbow a value outside its named constants. Issue #588 records that Crossbow also accepts a joystick. A7800 and js7800 agree the trigger reads 1 when pulled; neither describes the circuit.

## How it could be settled

Period manuals for the five titles; continuity measurement of an XG-1.

## Current implementation choice

Gun is the default for all five from the header or catalog; Alien Brigade and Crossbow also play with a stick. Trigger is a normally closed switch to ground.
