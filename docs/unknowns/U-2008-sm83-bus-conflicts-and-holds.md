---
system: gb
component: "CPU and DMA bus"
question: "Which cycles of an instruction can the CGB general-purpose and H-blank DMA hold, how does OAM DMA change what the CPU reads and writes outside HRAM, and how do these..."
impact: medium
impact_note: "Games run code from HRAM during OAM DMA; HDMA timing affects tile streaming; a wrong hold shifts every..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2008 — CPU-side DMA conflicts and holds

- System — `gb`
- Impact — medium
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

Which cycles of an instruction can the CGB general-purpose and H-blank DMA hold, how does OAM DMA change what the CPU reads and writes outside HRAM, and how do these interact with HALT, STOP and the speed-switch pause?

## Why it matters

Games run code from HRAM during OAM DMA; HDMA timing affects tile streaming; a wrong hold shifts every following access.

## What the references say

SameBoy advances DMA from its cycle step (`Core/timing.c:472–560`), restarts a pending DMA on interrupt dispatch and wake-up (`Core/sm83_cpu.c:1648–1651`) and returns $FF to a CPU read of OAM while a DMA writes it (`Core/memory.c:555–558`). Pan Docs describes the HDMA stall. Mooneye `oam_dma/*`, `oam_dma_start`, `oam_dma_restart`, `oam_dma_timing` claim hardware passes. The system spec (R-SYS) owns the answer; this entry records the CPU-side interface need.

## How it could be settled

R-SYS specification plus hardware DMA ROMs from Mooneye and SameSuite `dma/*`.

## Current implementation choice

The board may withhold a grant before the access takes effect and substitutes read data for OAM DMA conflicts (the SM83 spec §11).
