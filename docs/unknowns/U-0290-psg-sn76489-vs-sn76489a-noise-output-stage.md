---
system: md
component: "Discrete SN76489 vs SN76489A"
question: "Does the SN76489A take its noise output one or two LFSR stages after the SN76489, and did an SN76489N ÷2 / 500 kHz part exist?"
impact: low
impact_note: "discrete reference variants only, not an MD profile"
---
# U-0290 — Discrete SN76489 vs SN76489A: noise output stage and input divider

- System: `md` (discrete reference variants; SG-1000, ColecoVision and BBC-class boards, not an MD profile)
- Component: PSG discrete comparison profiles
- Impact: **low**

## Question

1. Does the SN76489A take its noise output one LFSR stage later than the
   SN76489, two stages later, or from the same stage?
2. Was any part marked SN76489 (non-A, "SN76489N") built with a ÷2 input
   stage and a 500 kHz maximum clock, or is that the SN76494 / SN94624?

## Why it matters

Both are discrete reference variants, not MD profiles. A different output
stage shifts the noise bit stream by one or two shifts after every LFSR
reset. That changes the first noise samples after each noise-control write
and any sample-exact comparison with a capture. A ÷2 part would run its
tones eight times faster at the same board clock.

## What the references say

- MAME@0392dc17be9b `src/devices/sound/sn76496.cpp` header comment:
  SN76489 "taps on bits D and E, output on E", output inverted; SN76489A
  "taps on bits D and E, output on F", not inverted (`single-source`, with
  credited sample captures in the 2009–2010 changelog).
- The same file's device constructors encode the SN76489 as feedback mask
  `0x4000`, taps `0x01/0x02`, and the SN76489A as `0x10000`, taps
  `0x04/0x08`. With output at bit 0 in both, the A part is two stages
  behind its taps, not one. The comment and the code disagree.
- The same table gives both parts a ÷8 prescaler (overall ÷16). The parts
  without it are the SN94624 and SN76494. The TI SN76489AN datasheet
  footnote says the same of the SN76494N: no "divide-by-eight" stage,
  500 kHz maximum, 4 clocks per load instead of 32 (`official`).
- [Maxim, SMS Power SN76489 notes](https://www.smspower.org/Development/SN76489):
  "Some versions (specified as the SN76489N in the datasheets) instead have
  a divider of 2 and a maximum clock of 500kHz" (`single-source`; it names
  no datasheet revision). Wikipedia rev. 1373755338 ties the 500 kHz part
  to the TMS9919/SN94624 and the SN76494, not to the SN76489.
- Nuked-PSG models only the YM7101 die and cannot settle either question.

## How it could be settled

Capture the noise output pin of an SN76489N and an SN76489AN side by side
on one clock. Write noise control `$E4` repeatedly at a known phase and
align the first output edges after each clear against the known 15-stage
sequence. Count the shift offset between the two parts. Measure the tone
period at a known clock on any part marked SN76489N. A die photo of both
parts would also settle the stage question. The original TI SN76489 (non-A)
datasheet would settle the divider question if it lists an N-suffix ÷2
part.

## Current implementation choice

The spec ([Discrete SN76489 and SN76489A](../../crates/top-psg/src/lib.rs))
uses one discrete profile for both parts: ÷16, period 0 counted as 1024,
15 stages, white taps on the two lowest stages, and the SN76489A output stage. The SN76489
differs only by negated output. No hack id.
