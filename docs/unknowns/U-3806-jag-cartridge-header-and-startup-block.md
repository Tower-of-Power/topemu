---
system: jag
component: "Cartridge header"
question: "Do bits 31:1 of the flags long at cartridge offset `$408` mean anything, and does any software read the header after start?"
impact: low
impact_note: "only bit 0 of the flags changes what the stock ROMs do"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3806 — Cartridge header after the entry address

- System — `jaguar`
- Impact — low
- Source and contract — [Jaguar cartridge specification](../../crates/top-cart/src/microwire.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Do bits 31:1 of the flags long at cartridge offset `$408` mean anything, and does any software read the header after start?

## Why it matters

A field that selects a boot mode or a checksum would change which cartridges start. Test cartridges also need a layout that stays clear of the startup block.

## What the references say

The [hand-over specification](../specs/jag/cartridge-handoff.md) describes the header. The 68000 code of both retail ROMs reads three things before entry: the byte at `$400`, the entry address at `$404` and the flags at `$408`. Bit 0 of the flags skips the animation and the startup sound. `$FFFFFFFE` behaved like 0 (observed in an emulator). The startup block starts at offset 0 and ends by `$28A`. Atari reserves `$800000–$801FFF` for security code (official, Technical Overview V10, pp. 8 and 15). No checksum field was seen; the GPU also reads large parts of the cartridge during the check (observed). A few
non-commercial cartridges use a shorter block as their whole GPU program; the specification says how to
recognise them.

## How it could be settled

List the longs at `$408` and `$40C` over a cartridge library by hash. Set a read watch on `$800000–$801FFF` after entry.

## Current implementation choice

None in the emulator, which passes the bytes to the guest. The open ROM reads `$400`, `$404` and bit 0 of `$408`, and ignores everything else.
