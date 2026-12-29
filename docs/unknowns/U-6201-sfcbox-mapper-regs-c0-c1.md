---
system: arcade
component: "Super Famicom Box mapper ($C0/$C1)"
question: "How do HD64180 OUT ports $C0 and $C1 map ROM sockets, cartridge slots, SRAM bases/sizes and DSP/GSU into SNES space?"
impact: high
impact_note: "No SFC Box game or ATROM-to-game launch can run until $C0/$C1 switching is exact."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6201 — Super Famicom Box mapper ($C0/$C1)

## Question

What is the complete address-decode truth table of `HD64180` OUT ports `$C0`
and `$C1`, including socket decoding (`0..3`), `LoROM`/`HiROM`/`GSU` modes,
slot 0 vs slot 1 routing, shared `PSS-61` SRAM bank/size slices, and bus
behaviour if `$C0`/`$C1` are written while the `5A22` is not held in reset?

## Why it matters

`KROM` uses `$C0`/`$C1` to switch between `ATROM-4S-0`, each game ROM across
both cartridge slots, `DSP-1` (*Super Mario Kart*), `MARIO CHIP 1` (*Star
Fox*), and shared `PSS-61` SRAM banks. `fullsnes.htm` reports `KROM` even
reprograms `$C0`/`$C1` dynamically without holding `/RESET`.

## What the references say

- `consensus` on bit assignments of `$C0` (`1:0` socket `ROM5`/`ROM1,7,12`/
  `ROM3,9`/`IC20`, `2` ROM slot, `3` SRAM en, `4` SRAM slot, `5` DSP en,
  `6` DSP slot, `7` LoROM/HiROM) and `$C1` (`1:0` mode `Rsv/GSU/LoROM/HiROM`,
  `3:2` SRAM base ×32 KiB, `4` GSU slot, `7:6` SRAM size `2K/8K/Rsv/32K`)
  (MAME `sfcbox.cpp:253–275`; `fullsnes.htm:24320–24334`).
- `single-source` (MAME `sfcbox.cpp:17,253–275`): logs writes only; does not
  implement banking, open-bus behaviour, or dynamic switching.
- `single-source` (`fullsnes.htm:24055–24069`): notes `KROM` changes `$C0`/`$C1`
  without pausing/resetting the `5A22`, and that `$C1` bits 1:0 = `0` may
  select `ATROM`.

## How it could be settled

Trace the ~42 discrete logic ICs on `MAIN 0871-100A` and `GD 0871-103` (or
probe cartridge `/CS` lines while sweeping `$C0`/`$C1` from test `HD64180`
code with `5A22` halted and running).

## Current implementation choice

No SFC Box driver yet. Model `$C0`/`$C1` as immediate live bank latches on
the SNES A-bus decoder, keeping `ATROM` selectable and marking `$C1[1:0]=0`
and `SRAM size=2` as provisional.
