---
system: snes
component: "ST018 host bus & /IRQ"
question: "What exact $3800 aperture does U4 (74LS139A) decode, what do $3802/$3806 and empty mailbox reads return, and does STAT.2 drive SNES cartridge /IRQ via pin 12?"
impact: low
impact_note: "resolves open-bus/$00/$FF divergences and confirms whether STAT.2 can raise S-CPU IRQ."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3059 — ST018 S-CPU address decode aperture, empty-mailbox/unmapped reads, and `/IRQ` pin wiring

- System — `snes`
- Impact — low
- Source keys and contract — [ST018 specification](../../crates/top-core/src/snes/chips/st018.rs), S-SNES-ST018 #920, M-SNES epic #651

## Question

On the `SHVC-1DE3B-01` board:
1. Does `U4` (`74LS139A`) decode ST018 host MMIO across `$3800–$38FF` or a wider window within `$3000–$3FFF` in banks `$00–$3F` / `$80–$BF`?
2. What data byte is driven on S-CPU reads from `$3802` (acknowledge read), `$3806` (unused slot), and `$3800` when `STAT.0 == 0` (empty ARM-to-SNES latch), and on ARM reads from `$4000_0010` when `STAT.3 == 0` (empty SNES-to-ARM latch)?
3. Does `STAT.2` (the ARM-to-SNES flag set by writing `$4000_0010` and cleared by reading `$3802`) actively assert SNES cartridge `/IRQ` via `ST018` pin 12?

## Why it matters

Different emulators return open bus, `$00`, `$FF`, or stale latch data on unmapped and empty-mailbox reads, and claim different decode widths. Wiring `/IRQ` incorrectly could disrupt software if `STAT.2` ever fires while S-CPU `IRQ` is unmasked (nocash notes the retail title has a buggy IRQ handler and polls `STAT.2` instead).

## What the references say

- Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`, `Core/SNES/Coprocessors/ST018/St018.cpp:18-19,76-94,200-209`): registers `$3000–$3FFF` in banks `$00–$3F`/`$80–$BF` and switches on `addr & 0xFF06` (so only `$3800..$38FF` match), returns S-CPU open bus (`MDR`) for `$3802`, `$3806`, and non-`$38xx` addresses, returns the stored latch byte on `$3800` and `$4000_0010` regardless of `HasDataForSnes`/`HasDataForArm`, and does not assert SNES `/IRQ` (`single-source (Mesen2)`).
- ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `mia/Database/Super Famicom Boards.bml:611`, `ares/sfc/coprocessor/armdsp/io.cpp:5-27`, `memory.cpp:35-46`) and bsnes v115 (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`, `bsnes/sfc/coprocessor/armdsp/armdsp.cpp:46-72`, `memory.cpp:35-46`): map `$3800–$38FF` in banks `$00–$3F`/`$80–$BF`, return `$00` on `$3802`, `$3806`, and empty `$3800`/`$4000_0010` reads, and do not assert SNES `/IRQ` (`consensus` between ares and bsnes v115; shared heritage).
- MAME 0.289 (`src/mame/nintendo/snes.cpp:1204-1207`, `src/devices/bus/snes/st018.cpp:89-91,111-128`): maps `$3800–$38FF` mirrored across `$00–$3F`/`$80–$BF`, returns `$FF` on `$3802`/`$3806`, returns the underlying latch byte on empty `$3800`/`$4000_0010` reads via `generic_latch_8_device`, and does not assert SNES `/IRQ` (`single-source (MAME)`).
- nocash `fullsnes` ("SNES Cart Seta ST018"): reports `$3800–$3804` (also noting possible `$FF40..$FF63` mirroring in the memory map overview), states `ST018` pin 12 connects to SNES `/IRQ` and may correspond to `STAT.2`, and observes that *Hayazashi Nidan Morita Shougi 2* polls `STAT.2` because its IRQ handler omits acknowledgement (`single-source (fullsnes)`).

## How it could be settled

Trace `U4` (`74LS139A`) and `U3` pin 12 on a `SHVC-1DE3B-01` PCB with a multimeter/logic analyzer, and run an S-CPU probe reading `$3000–$3FFF` with known pre-loaded MDR values, reading `$3800` twice in a row, and enabling S-CPU IRQ (`CLI`) while triggering ARM `$4000_0010.W`.

## Current implementation choice

Follow the pinned Mesen2 baseline: claim `$3800–$38FF` in banks `$00–$3F`/`$80–$BF` (leaving `$3000–$37FF` and `$3900–$3FFF` unclaimed as console open bus, matching Mesen2's observable behaviour and ares/MAME decode), switch on `addr & 0xFF06`, return S-CPU MDR open bus on `$3802`/`$3806`, return the latched byte on `$3800` and `$4000_0010` even when ready is clear, and do not assert SNES `/IRQ` from `STAT.2`.
