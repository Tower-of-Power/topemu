---
system: snes
component: "MSU-1 analog mix and mute"
question: "How do FXPAK variants scale and mix MSU audio into the SNES analog path, and how does S-DSP mute affect that input?"
impact: medium
impact_note: "Physical gain or mute differences may affect loudness comparisons and external audio capture."
---
# U-1583 — MSU-1 analog mix and mute

## Question

How do FXPAK variants scale and mix MSU audio into the SNES analog path, and
how does S-DSP mute affect that input?

## Why it matters

Physical gain or mute differences may affect loudness comparisons and external
audio capture.

## What the references say

Mesen2, ares and bsnes mix PCM with S-DSP and mute MSU output when S-DSP mute
is active (consensus emulator behavior). FXPAK firmware exposes an independent
PCM volume control. No calibrated board comparison was collected.

## How it could be settled

Capture left/right reference tones and gain steps with named console revisions
and cartridges. Compare independently muted and combined channels.

## Current implementation choice

Use deterministic linear digital volume and summing with native S-DSP mute
applied to MSU output.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
