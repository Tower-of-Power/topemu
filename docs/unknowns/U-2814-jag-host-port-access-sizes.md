---
system: jaguar
component: "Tom and Jerry host ports"
question: "What happens if software uses a lone byte, an unpaired word or a reversed pair at a host port with width-sensitive staging?"
impact: medium
impact_note: "correct visibility of writes into coprocessor RAM and MMIO."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2814 — Host-port access sizes and ordering

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

What happens if software uses a lone byte, an unpaired word or a reversed pair at a host
port with width-sensitive staging?

## Why it matters

This affects correct visibility of writes into coprocessor RAM and MMIO.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 29–31, 36 states the
normal GPU host pair ordering and 32-bit write window (official). [Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
models a CPU-side word latch for coprocessor RAM (single-source).

## How it could be settled

Seed adjacent words with distinct values. Probe each size and order on retail hardware and
observe the port readback and owner-visible RAM.

## Current implementation choice

Route each original access and its lanes to the target, with documented pairing and the
write-only path.
