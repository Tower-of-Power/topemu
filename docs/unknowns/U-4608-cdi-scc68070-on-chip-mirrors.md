---
system: cdi
component: "SCC68070 on-chip space"
question: "Are the on-chip registers mirrored across address bits 29–16, and what do unassigned on-chip addresses return?"
impact: low
impact_note: "stray accesses into the on-chip space"
filed_from: "[SCC68070 address decode](../../crates/top-scc68070/src/map.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4608 — Mirrors and holes of the on-chip space

## Question

Are the on-chip registers mirrored across address bits 29–16, and what do unassigned on-chip
addresses return?

## Why it matters

Software normally uses the documented addresses, but a decoder must answer something for every
address in the selected space, and the debugger shows it.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, §5.12 and Table 9 define
the select by address bits 31–30 and the supervisor state; §14 lists the registers. Neither
states the decode of the middle bits nor the value of holes, except that reserved DMA locations
read as all ones (official, incomplete).

## Current behaviour

`map::Register::decode` requires bits 29–16 to be zero and returns nothing elsewhere;
`Peripherals::read` then returns `None` and the caller decides.

## How to resolve

A test program on a real player reading the space at several mirrors.
