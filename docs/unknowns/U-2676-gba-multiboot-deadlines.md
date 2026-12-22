---
system: gba
component: "GBA multiboot timing and failure edges"
question: "What are stock receiver/sender timeouts, last-response ordering, retry limits and no-cart mode selection delays?"
impact: medium
---
# U-2676 — GBA multiboot timing and failure edges

## Question

What are stock receiver/sender timeouts, last-response ordering, retry limits and no-cart mode selection delays?

## Why it matters

Cable boot can fail at otherwise valid payload lengths if the two ends advance on different rounds.

## What the references say

GBATEK specifies the transfer sequence, checksum and normal inter-exchange pacing. Exact state deadlines and some reply edges remain provisional.

## How it could be settled

Capture exchanges with a real parent and one to three children, then inject one delayed, dropped or malformed exchange in each state.

## Current implementation choice

Use the documented protocol and the explicit open-image timeout. The open
receiver alternates between Normal32 and Multiplayer until it reads a probe,
because the way a stock receiver picks the mode is not recorded. The JOY Bus
upload protocol before entry `020000E0` is not specified, so the open image has
no JOY Bus boot.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
