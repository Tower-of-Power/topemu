---
system: cdi
component: "CD-i Mono-I board"
question: "How many processor clocks does an access to DRAM and to ROM take, from the acknowledge times of the MCD212?"
impact: medium
impact_note: "speed of every program"
filed_from: "[CD-i machine](../../crates/top-machine-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4675 — Processor clocks of a DRAM and of a ROM access

## Question

How many processor clocks does an access to DRAM and to ROM take, from the acknowledge times of
the MCD212?

## Why it matters

Programs run from these two memories, so the number sets the speed of the machine.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, table 3-2
(official), gives the ROM acknowledge in periods of its clock after the strobe, 11–12 unless
programmed shorter. Philips, *SCC68070 Product specification*, April 1993, §5.6 (official), gives
four clocks for a bus cycle without waits. Neither gives the total for this pair of chips; the
phase of the strobe inside the processor's cycle is needed.

MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
`src/mame/philips/mcd212.cpp:1148-1189` (emulator, single source), adds two clocks to every DRAM
access and the wait for the slot, and makes a ROM access as long as the later acknowledge value,
with four clocks as the least.

## Current behaviour

`Board::cycle_clocks` follows the reference for both totals. The wait for the slot is that of
`Mcd212::dram_wait` (U-4626).

## How to resolve

A loop of reads from each memory, timed on a real player with the display off.
