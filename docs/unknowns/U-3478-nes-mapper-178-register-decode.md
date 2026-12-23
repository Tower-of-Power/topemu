---
system: nes
component: "Mappers `178` and `551`"
question: "Which address lines does the banking chip of mappers `178` and `551` decode for its four registers?"
impact: low
impact_note: "matters only to code that writes to a mirror of `$4800-$4803`"
filed_from: "[Waixing board specification](../../crates/top-cart/src/nes/tier2/waixing.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3478 — Register decode of mappers 178 and 551

- System — `nes`
- Impact — low

## Question

The registers are at `$4800` to `$4803`. Do they have mirrors, and up to which address?

## Why it matters

A game that writes through a mirror would keep its old bank and crash.

## What the references say

- The [NESdev wiki page for mapper 178](https://www.nesdev.org/wiki/INES_Mapper_178) (revision `22866`)
  and the [page for mapper 551](https://www.nesdev.org/wiki/NES_2.0_Mapper_551) (revision `8189`) list
  the four addresses. Neither gives a mask. `single-source`.

## How it could be settled

On a cartridge, write different bank numbers to `$4804`, `$4900`, `$5000` and `$5800`, and read back
the selected PRG-ROM bank.

## Current implementation choice

Only the four exact addresses respond.
