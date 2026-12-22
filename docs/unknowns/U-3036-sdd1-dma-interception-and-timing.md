---
system: snes
component: "S-DD1 DMA / timing"
question: "How does S-DD1 silicon distinguish DMA from CPU reads at snooped `$43x2–$43x4`, handle non-fixed DMA or multi-channel overlap, and pace decompression cycles?"
impact: medium
impact_note: "bus-exact DMA/HDMA timing and non-standard interception probes"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3036 — S-DD1 DMA-vs-CPU interception, non-fixed addressing, multi-channel overlap, and timing

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

How does physical S-DD1 silicon distinguish A-bus DMA reads from ordinary CPU reads at a snooped `$43x2–$43x4` address, what happens on incrementing/decrementing DMA or when multiple channels are simultaneously enabled in `$4800 & $4801`, and does real decompression ever stall or insert wait states on the SNES bus?

## Why it matters

Cycle-exact DMA/HDMA timing, homebrew tests that read armed addresses from the CPU, and non-standard DMA configurations depend on whether S-DD1 intercepts purely by address match or inspects bus timing/DMAs, and whether decompression finishes within a single 8-master-clock DMA cycle.

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/SDD1/Sdd1Mmc.cpp:47-70`, pin `20ba206`), ares (`ares/sfc/coprocessor/sdd1/sdd1.cpp:94-119`, pin `f14ca40`), bsnes v115 (`bsnes/sfc/coprocessor/sdd1/sdd1.cpp:97-122`, pin `8e80d2f`), and MAME 0.289 (`src/devices/bus/snes/sdd1.cpp:542-580`) all intercept any read in `$C0–$FF` whose address equals the snooped 24-bit source address for the lowest channel `ch` with `($4800 & $4801) & (1 << ch) != 0`, without checking whether the read originated from 5A22 DMA or CPU execution (`consensus`).
- All four emulators assume fixed-address DMA (`$43x0.3 = 1`), keep a single active decompressor instance, and complete each byte within normal DMA read cycles with zero extra wait states (`consensus`).
- FXPAK v1.12.0 (`verilog/sd2snes_sdd1/SDD1.vhd`, pin `d3cf84b`) implements a pipelined hardware decoder running ahead of SNES bus cycles to serve one byte per DMA transfer without bus stalls.

## How it could be settled

Run a logic-analyzer test on an `SHVC-LN3B-01` or `SHVC-1N0N-01` cartridge performing: (a) a direct CPU `LDA` from an armed `$C0–$FF` address, (b) an incrementing-mode DMA transfer with `$4800/$4801` armed, and (c) two simultaneously armed channels pointing to distinct addresses, while capturing `/RD`, `/ROMSEL`, and `A0–A23`.

## Current implementation choice

Follow the Mesen2/ares/bsnes byte-by-byte streaming contract (`consensus`): match reads in `$C0–$FF` against snooped `$43x2–$43x4` for channels `0..7` in ascending order when `($4800 & $4801)` bit `ch` is set, decrement the 16-bit snooped length modulo 65,536, clear `$4801` bit `ch` at zero, and add zero extra bus wait states.
