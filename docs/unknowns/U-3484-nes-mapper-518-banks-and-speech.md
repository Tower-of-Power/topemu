---
system: nes
component: "NES 2.0 mapper `518`"
question: "How does the Subor `UNL-DANCE2000` board number its 32 KiB banks, decode its registers and answer speech reads?"
impact: medium
impact_note: "a wrong 32 KiB bank number crashes the game, and speech is silent"
filed_from: "[Small banking chip specification](../../crates/top-cart/src/nes/tier2/small_asics.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3484 — Banks, decode and speech of mapper 518

- System — `nes`
- Impact — medium

## Question

1. In 32 KiB mode, does the bank number count 32 KiB units, or does the chip ignore its lowest bit?
2. Do `$5000`, `$5200` and `$5300` have mirrors?
3. When does the speech chip report that it is ready, and what does it play?

## Why it matters

A wrong bank starts the wrong code. A game can wait for the speech chip.

## What the references say

- The [NESdev wiki page for mapper 518](https://www.nesdev.org/wiki/NES_2.0_Mapper_518) (revision `22909`) says that the
  field selects "16 or 32 KiB" banks. It names the three addresses without a mask, and describes the
  speech register without its timing. `single-source`.

## How it could be settled

On a cartridge, select several banks in 32 KiB mode and read back the ROM. Write a speech message and
record the status register.

## Current implementation choice

The number counts 32 KiB units. Only the exact addresses answer. Speech is silent, and `$5300` always
reads as ready with energy 15, the end of a message.
