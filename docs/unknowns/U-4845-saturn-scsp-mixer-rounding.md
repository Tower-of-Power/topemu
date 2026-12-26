---
system: saturn
component: "SCSP mixer"
question: "How are sends and MVOL rounded, when does the sum clip, and which bits reach an 18-bit DAC?"
impact: medium
impact_note: "channel balance, low-level detail and distortion when several slots peak together"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4845 — SCSP mixer rounding and clipping

## Question

How many fractional bits survive each send, the sum and the master volume
stage? Can lowering MVOL recover a sum outside the signed 16-bit range?
Does the wide output carry extra precision?

## Why it matters

The answers affect quiet panned sounds, cancellation between channels and
whether a loud group of voices still distorts at low master volume.

## What the references say

- Sega's [SCSP User's Manual](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf),
  ST-077-R2-052594, pp. 84–88 (official), gives send and pan levels in dB
  and specifies the two DAC widths. Page 88 warns that lowering MVOL
  cannot undo clipping. That suggests an earlier limit, but the manual
  gives neither its width nor the MVOL gain curve.
- [Mednafen](https://github.com/libretro-mirrors/mednafen-git/blob/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss/scsp.inc#L1666-L1699)
  (`src/ss/scsp.inc:328–348,509–531,1666–1699`) and
  [Ymir](https://github.com/ymir-emu/Ymir/blob/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core/src/ymir/hw/scsp/scsp.cpp#L990-L1035)
  (`libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:990–1035,1071–1100`) agree
  on three quarters for an odd 3 dB step, arithmetic rounding down per
  send, 3 dB steps of MVOL above mute and two zero low bits in wide mode.
  Both limit the result after MVOL. This is reference evidence only.
  The clipping order on silicon remains unknown.

## How it could be settled

Capture the serial DAC words on a named board revision. Sweep both pan
directions and MVOL with positive and negative odd PCM codes. Mix two
centred slots of 24,000 each at MVOL 13. Clipping the sum to 16 bits
first predicts 16,383, while applying the gain first predicts 24,000.
Check the low bits with DAC18B set.

## Current implementation choice

The [mixer](../../crates/top-scsp/src/mix.rs) follows the two reference
models pending a hardware capture. The tests distinguish the two clipping
orders and verify signed rounding and the wide words.
