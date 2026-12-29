---
system: arcade
component: "Super Famicom Box DSP-1 and Super FX wiring"
question: "How are DSP-1A/1B and MARIO CHIP 1 wired, clocked, reset and gated on PSS-61 (GS 0871-102)?"
impact: medium
impact_note: "Super Mario Kart requires DSP-1A/1B and Star Fox v1.1 requires MARIO CHIP 1 inside PSS-61."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6209 — Super Famicom Box DSP-1 and Super FX wiring

## Question

On cartridge `PSS-61` (`GS 0871-102`), how are `DSP-1A`/`DSP-1B` (*Super
Mario Kart*) and `MARIO CHIP 1` (Super FX, *Star Fox* v1.1) clocked, reset,
chip-selected via `$C0`/`$C1`, and isolated from unselected games and
`ATROM-4S-0`? Does `MARIO CHIP 1` share any `PSS-61` SRAM bank or use its
own dedicated `32 KiB` RAM?

## Why it matters

TopEmu already implements both `top_snes::chips::nec_dsp` (`DSP-1/1A/1B`) and
`top_snes::chips::superfx` (`MARIO CHIP 1`), but `PSS-61` multiplexes both
coprocessors onto one multi-game cartridge board behind the `$C0`/`$C1`
mapper rather than standing alone as retail cartridges.

## What the references say

- `single-source` (MAME `sfcbox.cpp:18,86–89,540–547`): notes `PSS-61` carries
  `DSP-1B` (or `DSP-1A` in earlier units), `MARIO CHIP 1`, `1 Mibit` SRAM and
  `256 Kibit` SRAM; leaves both coprocessors unhooked (`TODO`).
- `single-source` (`fullsnes.htm:9250,24001–24008,24320–24334`): notes
  `PSS-61` `DSP-1` ROM is 8 KiB unpadded LE, `$C0` bits 5–6 control DSP
  enable/slot, `$C1` bits 1–0 = 1 selects `GSU` and bit 4 selects GSU slot.
- TopEmu `crates/top-snes/src/chips/superfx.rs:34–36` already identifies
  *Star Fox* v1.1 inside `PSS61` (`GS 0871-102`) as `MARIO CHIP 1`.

## How it could be settled

Inspect `GS 0871-102` PCB traces around the `DSP-1`, `MARIO CHIP 1`, SRAM
chips and edge connector, checking `/RESET`, clock input (`21.477 MHz` vs
dedicated crystal) and `/CS` gating against `$C0`/`$C1`.

## Current implementation choice

No SFC Box driver yet. Reuse `top_snes::chips::nec_dsp` (`DSP-1A`/`DSP-1B`
selectable per revision) and `top_snes::chips::superfx` (`MARIO CHIP 1`),
gating visibility strictly behind `$C0`/`$C1` enable and slot bits.
