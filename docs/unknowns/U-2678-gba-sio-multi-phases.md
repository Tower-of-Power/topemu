---
system: gba
component: "GBA Multiplayer slot and timeout phases"
question: "When do receive slots become readable, when is the error latch cleared, and what are the disconnected, idle-SC and gap timing rules?"
impact: medium
---
# U-2678 — GBA Multiplayer slot and timeout phases

## Question

When do receive slots become readable, when is the error latch cleared, and what are the disconnected, idle-SC and gap timing rules? How do a missing token, a mismatched child mode or a child entering STOP affect a round?

## Why it matters

Busy/ready polling and multi-unit synchronization depend on these transitions.

## What the references say

GBATEK and Nintendo describe the framing. mGBA provides total round timing, predicts high idle SC and sometimes lone completion. Its suite expects disconnected timeout and read-only receive behavior for its test sequence.

## How it could be settled

Capture SC, SD and each chain token for all rates and topologies. Sample registers around slot boundaries, inject a bad stop bit or suppress a token, and stop a child after it becomes busy.

## Current implementation choice

Use the spec completion table and documented frame contents, treating intra-round gaps as model choices. The ideal local cable delivers tokens in order. A START while the seats cannot participate has no effect. If a child enters STOP during a round, end the round with a link error at the next cable dispatch. The stopped child retains its words and busy latch until it resumes, then reports the error through the normal completion path.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
