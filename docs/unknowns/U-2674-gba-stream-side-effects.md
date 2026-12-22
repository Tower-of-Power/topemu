---
system: gba
component: "GBA BIOS stream tails and malformed inputs"
question: "Which memory accesses and register outputs occur on zero or odd sizes, invalid trees/tokens, overlap and disallowed source regions?"
impact: medium
---
# U-2674 — GBA BIOS stream tails and malformed inputs

## Question

Which memory accesses and register outputs occur on zero or odd sizes, invalid trees/tokens, overlap and disallowed source regions?

## Why it matters

Data adjacent to a compressed asset or VRAM transfer can be affected by store width and tail rules.

## What the references say

GBATEK specifies legal format and destination alignment, including the LZ77 VRAM distance-one restriction. It lacks a complete error/tail contract.

## How it could be settled

Use guarded synthetic payloads with sentinels, vary alignment and tail length, and record final RAM and caller registers.

## Current implementation choice

Follow the specified access widths. Use the open-image invalid-header and padded-store policies.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
