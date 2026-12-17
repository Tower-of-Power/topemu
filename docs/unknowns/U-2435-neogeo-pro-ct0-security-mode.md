<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2435 — PRO-CT0 security mode details

- System — `neogeo`
- Impact — low
- Source keys and contract — protection.rs quirks 39-42; S-NG-PROT #843, M-NG epic

## Question

What does the PRO-CT0 shift register hold at power-on and after a reset, what is on the upper data byte when the 68000 reads it, does the chip decode the whole `$200000..$2FFFFF` window, and does a read clock it?

## Why it matters

Fatal Fury 2 and Super Sidekicks check the device in several places. The pin-level model must give the answers the games expect and nothing else must change their flow.

## What the references say

MAME models the chip at pin level (register zero at start, reads set EVEN and H without a clock, upper byte zero). Geolith and `FBNeo` return fixed answers at the addresses the games use and ROM or zero elsewhere.

## How it could be settled

Check the pin-level model against the fixed answers of Geolith and `FBNeo` (I-NG-PROT1). A hardware read of the window on a Fatal Fury 2 cartridge would settle the upper byte and the decode.

## Current implementation choice

MAME: register zero at power-on and kept across reset, reads do not clock, upper byte zero, the whole window decodes.
