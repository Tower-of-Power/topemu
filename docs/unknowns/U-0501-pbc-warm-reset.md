---
system: md / pbc
component: "Warm reset after cartridge entry"
question: "Does host Reset re-arm the PLA or reset the mapper, RAM or peripheral latches? A game can distinguish cold and warm starts at its first fetch."
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0501 — Warm reset after cartridge entry

## Question and impact

Does host Reset re-arm the PLA or reset the mapper, RAM or peripheral latches? A game can distinguish cold and warm starts at its first fetch.

## What the references say

The [PLA investigation](https://www.smspower.org/forums/14084-PowerBaseConverterInfo) identifies the power-up RC pulse. The [connector investigation](https://gendev.spritesmind.net/forum/viewtopic.php?t=1712) reports B27 held low and an apparent Z80 reset (single-source). Neither traces the first warm fetch. See also [U-0448](U-0448-sms-reset-line-scope-and-cart-mapper-reset.md).

## How it could be settled

Set a distinctive mapper bank and WRAM signature, then compare power-on and Reset traces of Z80 reset, PLA select and the first media fetch on MD1 and MD2.

## Current implementation choice

Reset only the Z80, retain the released overlay and resume at mapped $0000.
