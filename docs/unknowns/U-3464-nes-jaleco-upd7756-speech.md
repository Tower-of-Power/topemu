---
system: nes
component: "Mappers `72`, `92` and `86` (Jaleco `JF-17`, `JF-13`), `µPD7756C`"
question: "Which samples does the internal ROM of each `µPD7756C` hold, and how does the board start them?"
impact: low
impact_note: "speech is silent; banking and video do not depend on it"
filed_from: "[Jaleco board specification](../../crates/top-cart/src/nes/tier2/jaleco.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3464 — Speech of the Jaleco µPD7756C boards

- System — `nes`
- Impact — low

## Question

What does the internal sample ROM of each `µPD7756C` on the `JF-17` and `JF-13` boards contain, and
which control sequence starts, repeats and stops a message?

## Why it matters

Some games on these boards play short recorded phrases through this chip. The cartridge dump holds
only the PRG-ROM and the CHR-ROM.

## What the references say

- The NESdev wiki pages for [mapper 72](https://www.nesdev.org/wiki/INES_Mapper_072) (revision
  `24541`) and [mapper 86](https://www.nesdev.org/wiki/INES_Mapper_086) (revision `24513`) give the
  reset bit, the start bit and the message number. The older notes on the mapper 72 page call the
  direction of the start edge unknown. `single-source`.
- The NEC data sheet *µPD7755/56/P56/57/58 ADPCM Speech Processors* gives a 256 Kbit internal ROM, the
  message latch on the rising edge of `/ST`, and a reset time of at least 12 clocks of the 640 kHz
  oscillator. `official`.
- The wiki page for mapper 86 says that a set of sample files is needed besides the cartridge dump.

## How it could be settled

Record the analog output of each chip for every message, or read the internal ROM from the die.
Trace `/ST`, `/RESET` and the message inputs on a board while a game plays a phrase.

## Current implementation choice

Speech stays silent. The banking logic is complete. No audio interface exists for this chip.
