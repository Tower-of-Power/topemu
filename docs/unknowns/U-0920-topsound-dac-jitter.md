---
system: md
component: "topsound DAC"
question: "How much can DAC service slip under bank switching, DMA and BUSREQ?"
impact: high
impact_note: "sets the DAC and L2 driver budget"
filed_from: "[M14 music editor](../adr/0018-music-editor.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0920 — topsound DAC jitter during bank switches and DMA

- System — `md`
- Impact — high — sets the DAC and L2 driver budget
- Source keys and contract — [ADR-0018](../adr/0018-music-editor.md) and M14

## Question

How much can a scheduled YM2612 DAC write slip when the Z80 crosses a ROM
bank and the 68k or VDP contends for the bus, including DMA and BUSREQ?

## Why it matters

The compiler and L2 trace check need a service-gap and per-write jitter
budget. A delayed DAC byte can change PCM or cross the next VBlank tick.

## What the references say

The [MD Z80 bus spec](../../crates/top-z80/src/lib.rs) documents bank access waits
and DMA and BUSREQ arbitration. Its bank stall baseline is consensus
for average behaviour. Per-phase waits are unknown (see
[U-0005](U-0005-md-bus-arbiter-waits-refresh-dma.md)). These are bus
observations. The combined DAC service envelope remains unknown.

## How it could be settled

In M14-2, count cycles and measure strobe effect times on authored DAC
fixtures in headless TopEmu. Sweep bank crossings, DMA phase and
BUSREQ on NTSC and PAL. Record the longest service gap and per-write
jitter under the supported host bounds. Repeat on named boards for a
hardware-qualified limit.

## Current implementation choice

M14-2 [fixture measurements](../specs/music/topsound-driver.md#measured-budgets),
**emulated profile; hardware unqualified**. Reserve 315 T per sample
(4,725 MCLK), 189 samples NTSC or 226 PAL. The bank switch replaces one
FM companion without delaying DAC. Maximum gaps across all ticks were
7,770 / 7,350 MCLK idle and 7,530 / 7,170 loaded (NTSC / PAL).
Maximum absolute per-write error from the song schedule was 30 MCLK idle
and 420 / 405 loaded. Minimum loaded margins were 955 / 550 MCLK.
These bounds cover the four launch phases of one eight-word ROM DMA and
one BUSREQ per tick. Other host traffic and hardware remain unqualified.
