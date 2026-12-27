---
system: saturn
component: "SCSP MIDI port"
question: "Which divider clocks MIDI output, and when does the last queued byte signal empty?"
impact: low
impact_note: "diagnostics polling the FIFO or timing an interrupt"
filed_from: "[SCSP rule 17](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4848 — SCSP MIDI output clock and empty signal

## Question

How many SCSP clocks separate transmitted bits? Does the divider run
while idle? Does the FIFO report empty as the last frame starts or after
the stop bit? What data does a read of an empty input FIFO return?

## Why it matters

The Saturn lacks an external MIDI circuit. Software can still poll the
flags and time either processor's response to the output interrupt.
Moving the interrupt by one frame shifts it by about fourteen samples.

## What the references say

- Sega's [SCSP manual](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf)
  (official, pp. 90–92, 97–98) gives a nominal 31.25 kbit/s rate, four
  entries in each FIFO and an interrupt when the output FIFO becomes
  empty. It does not specify the divider or the transfer to the shifter.
- Mednafen at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
  `src/ss/scsp.inc:199–224,249–318,1419` (single-source) gives 32 bit
  clocks per 45 samples, or 31,360 bit/s. An idle clock keeps its phase.
  The first bit frees the entry and the next frame starts ten bit clocks
  later. Input data starts at zero.
- Ymir at `e12c8689a1fb8d85d679315abc815a6add9fd310`,
  `libs/ymir-core/include/ymir/hw/scsp/scsp.hpp:779–826` and
  `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:71–79,314–356`
  (single-source) starts with zero input data and sends complete messages
  to the host. This gives no independent measurement of the bit clock.

## How it could be settled

On a named board, probe the SCSP serial output and the sound interrupt
pins against the sample clock. Write bursts of one to four bytes after
different idle intervals. Record the first and last bits, both empty
flags, the returned input byte and pending bit 9. Repeat over enough
frames to distinguish the two rates.

## Current implementation choice

Use the Mednafen clock and first-bit transition. The input reads zero
with MIEMP set. Only frame timing affects the unconnected output, so
the saved word holds the divider phase and the remaining bit count.
Older files start empty with phase calculated from their saved 32-bit
sample count. They carry no history of earlier counter wraps.
