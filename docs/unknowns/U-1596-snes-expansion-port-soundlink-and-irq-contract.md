---
system: snes
component: "Expansion port"
question: "How do `EXPAND` (pin 24) sense, shared `/IRQ` (pin 26), and `SL-IN`/`SR-IN` Soundlink analogue mixing gains behave across retail boards?"
impact: low
impact_note: "interface contract for S-SNES-BSX-ST (#918) and offline Satellaview (#935)."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1596 — Expansion port EXPAND sense, /IRQ sharing, and Soundlink analogue audio mixing

- System — `snes`
- Impact — low
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651, S-SNES-BSX-ST #918

## Question

How does the BS-X cartridge observe the `EXPAND` presence-detect line (expansion port pin 24 → cartridge slot pin 24), what electrical/arbitration constraints govern expansion port `/IRQ` (pin 26) shared with cartridge `/IRQ`, and what are the exact relative gains and filtering of the `SL-IN`/`SR-IN` (pins 27–28) analogue stereo inputs mixed into the console output across `SHVC-CPU-01`, `SNS-CPU-GPM/RGB`, and `1CHIP` boards?

## Why it matters

Needed to finalize the board-to-expansion interface when S-SNES-BSX-ST (#918) and X7a-SNES-BSX (#935) implement the offline Satellaview base unit and Soundlink audio path.

## What the references say

- Hardware schematics and Fullsnes document the 28-pin underside connector pinout (`PA0–PA7`, `/PARD`, `/PAWR`, `D0–D7`, `/RESET`, `VCC`, `SMPCK`, `DOTCK`, `GND`, `EXPAND`, `MONO-OUT`, `/IRQ`, `SL-IN`, `SR-IN`), noting `EXPAND` is pulled up via a 10 kΩ resistor inside the console and wired to the cartridge slot, and `SL-IN`/`SR-IN` enter the console's analogue audio output stage (`official` / hardware schematic).
- Mesen2 (`Core/SNES/Coprocessors/BSX/BsxCart.cpp:25-28`, `BsxSatellaview.cpp:36-97`, pin `20ba206`) and ares (`ares/sfc/expansion/satellaview/satellaview.cpp:4,12-125`, pin `f14ca40`) both map the Satellaview B-Bus registers at `$2188–$219F` without modelling analogue `SL-IN`/`SR-IN` board gain curves or expansion `/IRQ` timing (`consensus` on `$2188–$219F` decode; `unknown` on analogue mix levels).

## How it could be settled

Inspect the `SHVC-CPU-01` and `SNS-CPU-1CHIP` audio mixer schematic paths for `SL-IN`/`SR-IN`, and measure injected test tones against `S-DSP` full-scale output on a Super Famicom with a Satellaview base unit attached.

## Current implementation choice

Expose the `$2100–$21FF` B-Bus decode hook (`$2188–$219F` for BS-X), `/RESET`, `/IRQ`, `EXPAND`, and a unity-gain stereo mix tap on all full-size board rows, and reject expansion port attachment on `ntsc-jr-213` (`SNN-CPU-01`). Defer BS-X protocol and Soundlink stream specifics to S-SNES-BSX-ST (#918).
