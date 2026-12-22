---
system: neogeo
component: "SMA random numbers"
question: "Is the NEO-SMA random sequence the same on every SMA title, do byte reads advance it, does a read return the value before or after the step, and does a soft reset reload the seed?"
impact: medium
impact_note: "SMA titles; MAME: word reads, value before the step, seed `$2345`"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2431 — SMA random numbers

- System — `neogeo`
- Impact — medium
- Source keys and contract — protection.rs quirk 25; S-NG-PROT #843, M-NG epic

## Question

Is the NEO-SMA random sequence the same on every SMA title, do byte reads advance it, does a read return the value before or after the step, does `mslug3` have RNG addresses, and does a soft reset reload the seed?

## Why it matters

Games use the numbers for gameplay randomness and possibly as a protection check. A one-step offset or a missing advance changes every later number and every input replay.

## What the references say

MAME, `FBNeo` and Geolith use the same 16-bit polynomial and the seed `$2345`. MAME and `FBNeo` return the value before the step, Geolith after it. `FBNeo` and Geolith advance on byte reads, MAME installs word handlers only. MAME states the generator was confirmed for kof99 only. Geolith gives mslug3 RNG addresses, MAME and `FBNeo` none.

## How it could be settled

A hardware trace of the first reads after reset on two SMA titles, or a test ROM on an SMA cartridge that reads the addresses with byte and word accesses.

## Current implementation choice

MAME: word reads, value before the step, seed `$2345` at every reset, no RNG on mslug3 and mslug3a.
