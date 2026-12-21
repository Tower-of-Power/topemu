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

Use the documented collision gate and provisional resume/abort rules in note 10.
