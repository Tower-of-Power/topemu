---
system: neogeo
component: "BrezzaSoft unclaimed reads and inputs"
question: "What do unclaimed reads of the banked window return on the BrezzaSoft cartridges, what is the input at `$2C0000`, and what does a new battery RAM hold?"
impact: low
impact_note: "Jockey GP and V-Liner; MAME window, `$2C0000` idle `$0003`"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2437 — BrezzaSoft unclaimed reads and inputs

- System — `neogeo`
- Impact — low
- Source keys and contract — protection.rs quirks 49-51; S-NG-PROT #843, M-NG epic

## Question

What do reads of `$202000..$2FFFFF` (outside the V-Liner ports) return on the BrezzaSoft cartridges, what is the input at `$2C0000`, and what does the battery RAM hold on a new cartridge?

## Why it matters

Geolith reports that the game skips its title screen when these reads do not return all ones. The `$2C0000` input is read by V-Liner and its meaning is unknown.

## What the references say

`FBNeo` and Geolith return `$FFFF` outside the RAM and ports. MAME shows the plain banked window, which is `$FFFF` for Jockey GP (its P is filled with `$FF`) and the P data for V-Liner. `$2C0000` reads `$0003` idle in MAME and `FBNeo` and `$FFC0` in Geolith.

## How it could be settled

A dump of the cartridge's decode logic, or a test ROM on a BrezzaSoft cartridge that reads the window.

## Current implementation choice

MAME: plain banked window, `$2C0000` idle `$0003`, RAM zero when a cartridge instance is first created.
