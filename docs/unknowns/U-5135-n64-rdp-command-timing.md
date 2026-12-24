---
system: n64
component: RDP
question: "When do the busy bits of `DP_STATUS` clear relative to the pixels a command writes, and how long does each drawing and loading command take?"
impact: medium
impact_note: "games poll the status bits; frame-buffer reads by the processor race with drawing"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5135 — RDP command timing

## What is known

The N64brew wiki pages *Reality Display Processor/Commands* and
*Reality Display Processor/Interface* (read 2026-12-24, community
documentation) state these:

- `SyncLoad`, `SyncTile` and `SyncPipe` hold the pipeline for 25, 33 and 50
  clocks whatever it is doing; a no-operation takes 1 clock.
- `CMD_BUSY` is set while the command queue is not empty, `PIPE_BUSY` from
  the first command to the end of a `SyncFull`, and `TMEM_BUSY` while texture
  memory is being loaded, without the time spent waiting for main memory.
- A line of a primitive above the scissor region costs one clock.

They give no duration for drawing or loading, and no size for the queue.

## Current code path

`top-rdp` has the status bits, the counters and the fixed waits. Nothing
advances the counters yet.

## How to settle

Ticket R-SPEC-RDP-PIPE collects what else is documented; the remainder
follows the reference emulator and is confirmed by hardware tests later.
