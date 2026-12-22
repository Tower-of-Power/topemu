---
system: gba
component: "GBA STOP wake and IF timing"
question: "For each keypad, Game Pak and GPIO SI wake, when do oscillator restart, IF visibility and CPU resume occur? Does an event already active at entry wake STOP?"
impact: medium
---
# U-2671 — GBA STOP wake and IF timing

## Question

For each keypad, Game Pak and GPIO SI wake, when do oscillator restart, IF visibility and CPU resume occur? Does an event already active at entry wake STOP?

## Why it matters

Wake handlers may poll IF immediately and serial accessories can wake a stopped unit.

## What the references say

GBATEK names the asynchronous sources and reports separate flag behavior. NanoBoyAdvance models HALT and leaves STOP disabled in its HALTCNT write path.

## How it could be settled

Arrange independent time-stamped keypad, Game Pak and link-edge stimuli and report the first retired instruction and IF sample.

## Current implementation choice

Freeze the native domains, latch wake independently of IF and resume paused domains without catching them up.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
