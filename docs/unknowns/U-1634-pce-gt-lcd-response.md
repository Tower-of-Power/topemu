---
system: pce
component: "GT screen response"
question: "How much of the previous picture does the PC Engine GT and TurboExpress LCD keep, per colour and direction?"
impact: low
impact_note: "flicker transparency in the optional screen effect."
---
# U-1634 — PC Engine GT and TurboExpress screen response

## Question

How does the passive LCD of the PC Engine GT and TurboExpress respond over time:
how much of the previous picture remains, and does it differ per colour or
between a pixel switching on and off?

## Why it matters

Games that flicker sprites on alternate fields read as translucent or blinking
depending on the persistence of the screen.

## What the references say

The hardware specs used by this core do not cover the panel.

## How it could be settled

Show alternating full-screen patterns on a real unit and capture them with a
high-speed camera or a photodiode, per primary colour and in both directions.

## Current implementation choice

The optional GT screen setting blends each picture with the previous one at three
parts new to one part old, in presentation only. It is off by default and never
changes machine state or digests. See [PC Engine session].

[PC Engine session]: ../../crates/top-session/src/pce/video.rs
