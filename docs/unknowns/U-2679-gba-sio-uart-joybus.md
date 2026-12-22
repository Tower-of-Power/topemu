---
system: gba
component: "GBA UART and JOY Bus wire timing"
question: "What are the verified UART wire polarity, threshold and phase timings, and JOY Bus pulse and status sampling rules?"
impact: medium
---
# U-2679 — GBA UART and JOY Bus wire timing

## Question

What are the verified UART wire polarity, threshold and phase timings, and JOY Bus pulse, command IRQ and status sampling rules?

## Why it matters

The UART and JOY Bus follow-ups need exact peripheral interoperability and per-command IRQ timing.

## What the references say

Nintendo specifies UART IRQ thresholds. GBATEK documents both modes but leaves JOY timing unqualified. mGBA provides command-level JOY behavior.

## How it could be settled

Capture UART frames with each parity and FIFO option and test error IRQs. Reproduce host JOY commands while sampling registers and wire pulses.

## Current implementation choice

Apply the register and byte-level contracts from the SIO header.

In JOY Bus mode (RCNT bits 15-14 = 3) the unit drives SC and SD low. The evidence is indirect: with no cable the mGBA suite reads both lines as 0 there, where a floating line would read 1. No capture shows the level a second unit would see.

See the [firmware header](../../crates/top-core/src/gba/firmware.rs), [SIO header](../../crates/top-core/src/gba/sio.rs) and [open BIOS specification](../../firmware/gba-openbios/README.md) for cited behavior.
