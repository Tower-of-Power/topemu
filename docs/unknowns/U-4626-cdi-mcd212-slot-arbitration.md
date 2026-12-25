---
system: cdi
component: "MCD212 DRAM controller"
question: "Does a system access that arrives after the start of a system slot still use it, and which display slots does a run-length line leave free?"
impact: medium
impact_note: "speed of every program that runs from the shared DRAM"
filed_from: "[MCD212 memory control](../../crates/top-mcd212/src/memory.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4626 — System accesses against the video slots of the DRAM

## Question

Does a system access that arrives after the start of a system slot still use it, and which display
slots does a run-length line leave free?

## Why it matters

Programs run from the same DRAM that the display reads. The rule decides how many clocks each
instruction loses during the picture, so it sets the speed of the machine.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §4.2 (official): a
half period of 16 clocks has 11 for a channel and 5 for one system access; without video work "a
system bus access can be accepted at any time", for example "during run-length files". It gives no
rule for a request inside the five clocks and no count for a run-length line. MAME at commit
`6d6de13e5f38`, `src/mame/philips/mcd212.cpp:1148`, accepts a request until the end of the system
slot and does not treat run-length lines apart (reference behaviour, one witness).

## Current behaviour

`Mcd212::dram_wait` starts a system access at the first clock of a system slot only, because the
slot is as long as one access. A run-length line keeps all its display slots.

## How to resolve

A loop of reads from DRAM timed on a real player, with the display off, with a bitmap and with a
run-length picture.
