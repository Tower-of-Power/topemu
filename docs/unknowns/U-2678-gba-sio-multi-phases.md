# U-2678 — GBA Multiplayer slot and timeout phases

## Question

When do receive slots become readable, when is the error latch cleared, and what are the disconnected, idle-SC and gap timing rules?

## Why it matters

Busy/ready polling and multi-unit synchronization depend on these transitions.

## What the references say

GBATEK and Nintendo describe the framing. mGBA provides total round timing, predicts high idle SC and sometimes lone completion. Its suite expects disconnected timeout and read-only receive behavior for its test sequence.

## How it could be settled

Capture SC, SD and each chain token for all rates and topologies. Sample registers around slot boundaries and inject a bad stop bit.

## Current implementation choice

Use the spec completion table and documented frame contents, treating intra-round gaps as model choices.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
