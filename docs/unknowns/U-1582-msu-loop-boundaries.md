---
system: snes
component: "MSU-1 loop and EOF boundaries"
question: "What does FXPAK output and report in status at loop/EOF, including malformed loop offsets and sub-buffer-length tracks?"
impact: medium
impact_note: "A patch can poll playing or depend on a seamless repeat. Invalid offsets can hang a naive playback loop."
---
# U-1582 — MSU-1 loop and EOF boundaries

## Question

What does FXPAK output and report in status at loop/EOF, including malformed
loop offsets and sub-buffer-length tracks?

## Why it matters

A patch can poll playing or depend on a seamless repeat. Invalid offsets can
hang a naive playback loop.

## What the references say

FXPAK v1.12.0 refills from the loop position and clears playing for one-shot
EOF (official device source). Mesen2 detects EOF during batched sample reads.
ares and bsnes process EOF on a sample edge and may produce silence on the
loop transition.

## How it could be settled

Compare the bus and stereo capture for a short stepped waveform and a longer
track crossing a buffer boundary. Probe the last valid, exact-EOF and beyond-
EOF loop offsets.

## Current implementation choice

Require a valid loop frame at import, preserve contiguous repeated samples and
define status from native sample consumption.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
