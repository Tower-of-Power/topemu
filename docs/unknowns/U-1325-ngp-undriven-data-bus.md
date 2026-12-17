# U-1325 — Undriven bus

## Question

What is sampled in board holes and absent flash ranges on each byte lane?

## Why it matters

A flash probe, invalid pointer or instruction fetch can sample an undriven lane. An erased fitted chip and an absent chip are distinct.

## What the references say

ares `cpu/cpu.cpp:299–321` and `cartridge/cartridge.cpp:61–68` return $00 in holes and on missing devices. Mednafen `mem.cpp:198–241` also falls back to $00. These results establish emulator behavior. No capture of the two bus lanes was found. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Read holes, the second flash aperture on a one-chip cartridge, and a fitted erased sector after priming both lanes with contrasting values. Repeat at several bus delays.

## Current implementation choice

Read $00 on absent/unconnected targets and charge the selected bus access.
