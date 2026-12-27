---
system: nes
component: "J.Y. Company ASIC (mappers 90, 209, 211)"
question: "Which outer-bank bits, $5802 accumulator, IRQ funky/prescaler edges, and reset behaviours match J.Y. Company silicon?"
impact: medium
impact_note: "Affects 2048 KiB multicarts, $D003.7 CHR mirroring vs latching, and IRQ edge timing"
filed_from: "[J.Y. Company ASIC specification](../../crates/top-cart/src/nes/tier2/jy_company.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3914 — J.Y. Company ASIC outer banking, IRQ edges, and variant wiring

## Question

Several J.Y. Company ASIC silicon details diverge across reference emulators
and are not settled by a published hardware capture covering all three mapper
wirings (`90.0`, `209.0`, `211.0`):

1. Whether `$D003` bits `2..1` drive outer 512 KiB PRG blocks across all
   boards and whether `$D003.5 == 1` leaves CHR unmasked or applies 512 KiB
   outer bits (`$D003` bits `4..3`).
2. Whether PRG Mode `3` (7-bit reversal) preserves bit `3` (`0x08`).
3. Whether `$D003.7` mirrors CHR registers `2`/`3` to `0`/`1` in 1 KiB/2 KiB
   modes or instead gates Mapper `209` `$FD8`/`$FE8` latching.
4. Whether `$5802` implements a hardware 8-bit accumulator (cleared on `$5803`
   writes), whether `$5000` leaves bits `5..0` at open bus, and whether
   `$8000–$DFFF` requires `A11 == 0`.
5. How the IRQ prescaler wraps when counting down (`0 -> mask` borrow vs
   `1 -> 0`), whether disabling IRQ stops the prescaler or clears it to zero,
   how `$C001.3` and `$C007` ("funky mode") alter clocking, and whether PPU
   read mode (`source == 2`) clocks on `$2007` reads in addition to rendering
   reads.
6. Whether ROM nametables apply `$D003` outer CHR blocks or wrap directly
   against CHR-ROM, whether Mapper `209` `$0FD8`/`$0FE8`/`$1FD8`/`$1FE8`
   latches update after the pattern read or on address presentation, and what
   M2-only console reset clears.

## Why it matters

Eighteen unlicensed standalone releases and several large multicarts use this
ASIC. Wrong PRG outer banking breaks 2048 KiB cartridges, wrong Mode 3 bit
reversal or `$D003.7` behaviour corrupts graphics/code, and off-by-one
prescaler underflow shifts split-screen status bars by one scanline or eight
cycles.

## What the references say

- **PRG outer banking and Mode 3 bit reversal:** Nestopia UE, MAME, FCEUX, and
  puNES mask inner PRG to 6 bits (`0x3F`) and derive 512 KiB outer blocks from
  `($D003 & 0x06) << 5` (`consensus`); Mesen2 (`b9fa69dd`) masks PRG to 7 bits
  without `$D003` outer bits and shifts Mode 0 `prg[3]` without `<< 2`. MAME
  and puNES preserve bit `3` during 7-bit reversal (`consensus`), whereas
  Mesen2 and Nestopia UE drop bit `3`.
- **CHR `$D003.7`, outer blocks, and Mapper 209 latches:** Mesen2 and MAME
  mirror CHR regs `2`/`3` to `0`/`1` when `$D003.7 == 1` in 1 KiB/2 KiB modes
  and enable `$FD8`/`$FE8` latches unconditionally on Mapper `209`
  (`consensus`). puNES instead uses `$D003.7` to enable `$FD8`/`$FE8` latching
  and masks `$D003.5 == 1` to 512 KiB with bits `4..3` (`single-source`).
  Nestopia UE and puNES update latches on pattern reads across both pattern
  tables (`$0FD8`/`$0FE8`/`$1FD8`/`$1FE8`), whereas Mesen2 hooks address
  changes with a `$2FF8` mask that misses `$1FD8`/`$1FE8`.
- **`$5000–$5FFF` and register decode:** Nestopia UE, MAME, and puNES drive
  only bits `7..6` on `$5000` reads (`consensus`); Mesen2 returns `0x00`.
  puNES models a `$5802` accumulator and requires `A11 == 0` for
  `$8000–$DFFF` (`single-source`); Mesen2, Nestopia UE, FCEUX, and MAME leave
  `$5802` open bus and decode `$8000–$DFFF` via `$F007`.
- **IRQ prescaler, funky mode, and PPU reads:** Nestopia UE, MAME, puNES, and
  FCEUX clock down-mode on prescaler underflow `0 -> mask` (`consensus`);
  Mesen2 checks `--prescaler == 0`. Mesen2 and MAME keep the prescaler running
  while IRQ is disabled (`consensus`); Nestopia UE and puNES gate clocking on
  IRQ enable, and puNES clears the prescaler on disable. puNES freezes
  `irq_counter` when `$C001.3 == 1` (`single-source`); Mesen2 stores `$C001.3`
  and `$C007` without altering clocking. MAME and puNES clock PPU-read IRQ on
  all PPU reads; Mesen2 limits it to rendering reads.

## How it could be settled

Run a custom test ROM on physical J.Y. Company PCBs (all three jumper wirings)
to probe `$5000`/`$5802`, `$8800` aliasing, PRG Mode 3 bit `3`, `$D003` outer
bits and bit `7`, down-counting prescaler borrow cycles, `$C001.3`/`$C007`,
`$2007` read clocking, and warm reset retention.

## Current implementation choice

Implement 6-bit inner PRG + `($D003 & 0x06) << 5` outer 512 KiB PRG blocks,
7-bit reversal preserving bit `3`, Mode 0 `<< 2` 32 KiB shift, `$D003.7` CHR
`2`/`3` mirroring in 1 KiB/2 KiB modes, Mapper `209` post-read latching on
`$0FD8`/`$0FE8`/`$1FD8`/`$1FE8`, `$5000` partial readback (`mask = 0xC0`),
`$5802` open bus, `$F007` register decode, free-running prescaler with
symmetric `0 -> mask` down-underflow, stored-but-inactive `$C001.3`/`$C007`,
PPU-read clocking on all `read_ppu` calls, direct CHR-wrapping ROM nametables
with CIRAM write pass-through, and IRQ-only clear on M2-only reset.
