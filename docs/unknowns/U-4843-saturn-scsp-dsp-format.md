---
system: saturn
component: "SCSP DSP"
question: "How does a running SCSP DSP arbitrate CPU accesses, conflicting RAM requests and MEMS writes without a read?"
impact: medium
impact_note: "reverb and effects in most sound drivers"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4843 — SCSP DSP number format, step encoding and saturation

## Question

When do CPU writes become visible to a running step, which MIXS
generation can the CPU see, and can continuous TEMP writes stall it?
What reaches MEMS after simultaneous delay read and write requests
or a missing read? Do the unused exponent codes alias on silicon?

## Why it matters

Effects depend on the exact delayed sample. A collision can change
both the sample and the time when the sound CPU resumes.

## What the references say

Sega gives the bus layout, arithmetic widths and register access
classes (official, ST-077-R2 pp. 11, 31–33, 103, 106–107). Its two
program-width labels disagree. The [R-08 DSP note](../research/saturn/scsp.md#effect-dsp)
maps all four words and derives the conversion, shift limits and read
latency. Mednafen and Ymir agree on 60 active bits and the ordinary
conversion. Their treatment of MIXS buffering differs. Use Mednafen
as the single-source contract. Neither model proves collision timing.

## How it could be settled

For SCSP-13, write a program that sends one impulse through each
shift mode, then through delay RAM with and without NOFL. Compare
the stored words with the R-08 boundary examples. Feed exponents
12–15 with the same sign and payload. Move the MEMS write across
steps t + 1 through t + 3 relative to a read at t, then omit the
read or request a simultaneous write. Alternate two recognizable
MIXS values on successive samples. Time CPU reads and writes to
TEMP and MEMS while increasing the number of DSP writes per pass.

## Current implementation choice

[The DSP](../../crates/top-scsp/src/dsp.rs) runs a complete pass at
the sample edge before collecting the next MIXS sums. Between passes
the CPU can read and write TEMP, MEMS, MIXS and EFREG. A CPU write
to MIXS changes the input to the next pass.
There is no sub-step CPU arbitration. EXTS is read-only. Exponents
13–15 expand like 12.

The delay port services a read before a simultaneous write. The write
remains pending and uses the address latched by the following step,
unless replaced by a newer write. IWT without a fresh read reuses the
last completed value, initially zero. These are single-source choices
(Mednafen 1.32.1, `src/ss/scsp.inc:40–44,176–180,1345–1392`). The
upper half of the 19-bit word space has no fitted RAM. As with slot
fetches, the model supplies a zero bus word there and drops writes.
