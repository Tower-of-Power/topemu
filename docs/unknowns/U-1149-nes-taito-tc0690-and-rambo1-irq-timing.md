---
system: nes
component: "Taito `TC0690` (`48`) & Tengen `RAMBO-1` (`64`)"
question: "What are the exact `M2` IRQ propagation delays, `$C000`/`$C001` reload/prescaler quirks, mode-switch clocks, and `K=0` `R0`/`R1` bit-0 masking on retail silicon?"
impact: medium
impact_note: "single-scanline status-bar splits in *Flintstones*, *Jetsons*, *Hard Drivin'*, and *Skull & Crossbones*"
filed_from: "NES tier-1 and tier-2 board research (#805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1149 — Taito TC0690 (Mapper 48) and Tengen RAMBO-1 (Mapper 64) delayed IRQ timing and quirks

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom tier-2 cartridge boards (`crates/top-cart/src/nes/tier2.rs`), S-NES-BOARD2 #805, M-NES epic #353

## Question

(1) On Taito `TC0690` / `TC0190+PAL16R4` (Mapper `48`), what is the exact `M2` propagation delay between the triggering `A12` rising edge and `/IRQ` assertion (`~6` vs `~22` M2 cycles across board revisions), does `$C000` reload `~value` or `~value + 1`, and do `$C000`/`$C001` acknowledge `/IRQ`? (2) On Tengen `RAMBO-1` (Mapper `64`), what exact silicon prescaler state governs `$C001` reloads (`latch + 1/2` vs `latch | 1` / prescaler-17), mode transitions (`CPU÷4 -> A12` extra clock), exact `M2` assertion delay (`2` vs `3` in A12 mode; `1` in CPU÷4 mode), and whether `K == 0` 2 KiB CHR registers `R0`/`R1` mask bit 0 (`& $FE`)?

## Why it matters

*The Flintstones*, *The Jetsons*, *Captain Saver* (Mapper `48`), *Hard Drivin'*, and *Skull & Crossbones* (Mapper `64`) rely on single-scanline and mid-scanline status-bar splits that jitter or misalign by one scanline when IRQ delay or reload semantics differ.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Taito/TaitoTc0690.h:26-92`, `Core/NES/Mappers/Tengen/Rambo1.h:12-177`) models Mapper `48` with `_irqDelay = 6` (submapper `1`) or `22` (submapper `0`), `_irqReloadValue = (value ^ 0xFF) + (sub == 1 ? 1 : 0)`, and `/IRQ` clear on `$C000`, `$C001`, and `$C003`; and models `RAMBO-1` with `PpuIrqDelay = 2`, `CpuIrqDelay = 1`, `A12Watcher<30>`, `_irqCounter = _irqReloadValue + (_irqReloadValue <= 1 ? 1 : 2)` on `$C001` reload, `_forceClock = true` when leaving CPU÷4 mode, and unmasked `R0`/`R0+1` when `K == 0`. ares (`f14ca405`: `ares/fc/cartridge/board/taito-tc0690.cpp:15-78`, `tengen-80003x.cpp:24-118,163-171`) models Mapper `48` with fixed `irqLineDelay = 6`, `irqLatch = ~data`, `/IRQ` clear only on `$C003`, and CHR-fetch-only A12 detection; and models `RAMBO-1` with `delay = 3` (A12) / `1` (CPU÷4), simple `irqLatch + 1` reload, no `_forceClock`, and `(characterBank[0] & ~1)` when `K == 0`. Public NESdev hardware investigations (`RAMBO-1`, `INES_Mapper_048`) note silicon `TC0690` up-counter + ~4–6 CPU cycle delay and `RAMBO-1` decapping/logic-analyzer prescaler-17 reload behaviour.

## How it could be settled

Cycle-accurate logic-analyzer captures on retail `TAITO-TC0690` (*Flintstones*, *Jetsons*, *Captain Saver*) and `TENGEN-800032` (*Hard Drivin'*, *Skull & Crossbones*, *Klax*) PCBs measuring `PPU A12`, `M2`, and `/IRQ` edges across `$C000`/`$C001` writes and odd `R0`/`R1` writes with `K = 0`.

## Current implementation choice

Adopt Mesen2's baseline for both Mapper `48` (`irq_delay = 6` submapper `1` / `22` submapper `0`, `$C000`/`$C001` IRQ ack, `(val ^ 0xFF) + (sub == 1 ? 1 : 0)`) and Mapper `64` (`PpuIrqDelay = 2`, `CpuIrqDelay = 1`, `<= 1 ? +1 : +2` reload, `_forceClock` on cycle->A12 exit), while applying immediate `$8000` mode updates and `& $FE` bit-0 masking for `K == 0` `R0`/`R1` per hardware documentation.
