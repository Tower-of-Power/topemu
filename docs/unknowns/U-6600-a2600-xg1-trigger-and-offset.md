---
system: a2600
component: "XG-1 trigger level and aim offset on the Atari 2600"
question: "Which level does a pulled XG-1 trigger put on pin 1 of a 2600 jack, and where does the first lit read of Sentinel land compared with the point that the gun aims at?"
impact: medium
filed_from: "[Atari 2600 I/O specification](../../crates/top-a2600/src/io.rs) §15 (#5364) on 2027-01-01"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6600 — XG-1 trigger level and aim offset on the Atari 2600

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-a2600/src/io.rs` §15), ADR-0020, issue #5364

## Question

Which level does a pulled XG-1 trigger put on pin 1 of a 2600 jack, and where does the first lit read of Sentinel land compared with the point that the gun aims at?

## Why it matters

The level decides whether a shot is fired on the press or on the release. The offset decides whether a shot hits what the player aims at.

## What the references say

Stella (commit `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, `Lightgun.cxx`) pulls pin 1 low while the button is down. The Atari 7800 emulators A7800 and js7800 put it high. Sentinel (SHA-1 `fcf5f8a7d6e59a339c2002e3d4084d87deb670fe`) fires when the bit of pin 1 rises.

Stella moves the aim 24 columns to the left and 5 lines up for Sentinel. Light then starts 24 to 38 columns to the right of the aim and 5 lines below it, and lasts to the end of the frame. U-1843 has what the 7800 emulators do.

## How it could be settled

Measure pin 1 of an XG-1 with a meter, open and pulled. Aim a fixed XG-1 at a test pattern on a real 2600 and record which INPT4 read sees light first. The calibration screen of Sentinel on a console then gives the offset of that game.

## Current implementation choice

Pin 1 is high while the trigger is pulled. The sensor uses the disc of radius 8 and the delay of 28 colour clocks of U-1843, with no offset for a title. The first lit read of Sentinel is then about 21 to 35 columns to the right of the aim and starts 4 to 7 lines above it: about 3 columns and 9 lines from Stella.
