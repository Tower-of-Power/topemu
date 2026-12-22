---
system: ngp
component: "Sound interrupt latches"
question: "Does only OUT ($FF) acknowledge the sound IRQ, what lowers INT5, and how are repeated NMIs latched? What byte does the Z80 sample on interrupt acknowledge?"
impact: medium
impact_note: "audio IRQ and event delivery"
---
# U-1328 — Sound interrupt latches

## Question

Does only OUT ($FF) acknowledge the sound IRQ? What lowers INT5, and
how are repeated NMIs latched? What byte does the Z80 sample during
interrupt acknowledge?

## Why it matters

Incorrect clear or merge behavior changes repeated interrupts and wake-up of a sound driver.
The acknowledge byte selects the vector in IM2, and in IM0 the Z80 executes it
as an instruction ($00 runs as NOP, $FF as RST 38h).

## What the references say

ares `apu/apu.cpp:33–49,68–81`, `apu/memory.cpp:24–42` and `cpu/timers.cpp:83–87` model a one-bit pending NMI, rising TO3 IRQ and a low-byte-$FF OUT that clears both pins. MAME `ngp.cpp:327–329,582–608,649–654` pulses NMI, accepts any OUT and explicitly guesses INT5 clearance. The merged spec gives no hardware value for the interrupt-acknowledge byte.
The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Exercise multiple OUT address high/low combinations, hold the Z80 in reset during repeated strobes, and observe TO3, Z80 IRQ/NMI and TLCS INT5 at the pins and on re-entry. Capture the Z80 data bus on
an interrupt-acknowledge cycle, or use distinct IM2 table entries to identify
the sampled byte.

## Current implementation choice

Follow ares for the strobe and port acknowledge and model the MCU pending state independently. The Z80 currently
receives $00 during interrupt acknowledge as a placeholder for the unknown byte.

See also [U-1319](U-1319-ngp-z80-ack.md).
