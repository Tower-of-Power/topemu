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

The [MD Z80 bus spec](../specs/md/z80.md) documents bank access waits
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

Pending M14-2. The [driver contract](../specs/music/topsound-driver.md)
reserves DAC service and leaves timing limits unset.
