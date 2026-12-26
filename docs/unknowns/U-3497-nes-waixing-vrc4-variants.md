---
system: nes
component: "Waixing VRC4e clones, mappers `252` and `253`"
question: "How do mapper `252` CHR-RAM pages, mapper `253` CHR-ROM override (`$88`/`$C8`), and IRQ/address-decode details behave on real cartridges?"
impact: low
impact_note: "top-level banking and mixed 2 KiB CHR-RAM match the documented boards; edge-case writes and IRQ ack polarity differ between references"
filed_from: "[Waixing VRC4e board specification](../../crates/top-cart/src/nes/tier2/waixing_vrc4.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3497 — Waixing VRC4e clone variants (mappers 252 and 253)

## Question

1. On mapper `253`, is the `force_chr_rom` latch toggled specifically by slot-0
   low bytes `$88` / `$C8`, or by a dedicated hardware address/bit mask?
2. On mapper `252`, are 1 KiB CHR pages `6` and `7` backed by a separate 2 KiB
   CHR-RAM chip (as declared in `nes20db.xml` and the `NESdev` wiki), or is the
   entire CHR space writable as in `Mesen2`?
3. What exact address decode masks and VRC4 IRQ control bits (`bit 0`
   enable-after-ack, `bit 2` cycle mode, `$F000`/`$F004` acknowledge, `$F00C`
   register) do both clone ASICs implement?

## Why it matters

Divergent CHR-RAM mapping or IRQ mode/acknowledge behaviour could affect games
that write outside pages `6`–`7` on mapper `252` or rely on VRC4 cycle-mode or
enable-after-ack IRQs on mapper `253`.

## What the references say

- [iNES Mapper 253](https://www.nesdev.org/wiki/INES_Mapper_253): describes both
  `253` (pages `4`–`5` CHR-RAM) and `252` (pages `6`–`7` CHR-RAM) as VRC4e
  clones with 8 KiB PRG-RAM. `single-source`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Waixing/Mapper253.h:59-130`): toggles `force_chr_rom` on
  slot-0 `$88`/`$C8`, uses a fixed `114`-cycle divider without mode/after-ack,
  acknowledges on `$F000`/`$F004`/`$F008` (no `$F00C` arm), and matches exact
  `$8010`, `$9400`, `$A010`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Waixing/Waixing252.h:42-70`): maps all CHR pages as
  read/write, omits mirroring and high CHR nibbles, and uses standard `VrcIrq`.

## How it could be settled

Trace PCB pinouts and run targeted read/write and IRQ-timing tests on real
Waixing `252` and `253` cartridges.

## Current implementation choice

TopEmu follows `NESdev`/`nes20db.xml` for 2 KiB CHR-RAM (pages `4`–`5` on
`253`, pages `6`–`7` on `252`), `Mesen2` for mapper `253`'s `$88`/`$C8`
override and `114`-cycle divider, and standard `VRC4` IRQ/mirroring with full
`VRC4e` window decoding on both boards.
