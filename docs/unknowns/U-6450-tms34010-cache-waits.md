---
system: arcade
component: "TMS34010 cache & waits"
question: "What are the exact local memory wait-state counts across Midway Y/T/Wolf DRAM, VRAM, and ROM fetches relative to 256-byte instruction-cache fills?"
impact: high
impact_note: "UMK3 17-entry palette ring timing between DPYINT interrupts"
filed_from: "[TMS34010 specification](../../crates/top-tms34010/src/lib.rs) ([README](../research/midway-mk/README.md#9-initial-unknowns-list-u-6450u-6489))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6450 — TMS34010 cache fill and local memory wait states

- **Question** — What are the exact local memory wait-state counts on Midway Y-Unit, T-Unit, and Wolf Unit DRAM, VRAM, and ROM fetches relative to 256-byte instruction-cache subsegment fills?
- **Why it matters** — *Ultimate Mortal Kombat 3* queues palette updates in a 17-entry circular buffer flushed on `DPYINT`; an unrealistically fast cacheless TMS34010 overflows the buffer between display interrupts.
- **What the references say** — TI *TMS34010 User's Guide* (SPVU001A §4) specifies a 256-byte 4-segment × 8-subsegment × 4-word LRU instruction cache with 1-state hits and 4-word subsegment fills on miss (`official`). MAME (`src/mame/williams/midwunit_m.cpp:173–195`) omits the instruction cache and attaches a per-title cycle-penalty hack (`umk3_palette_hack_w`) (`single-source (MAME)`).
- **How it could be settled** — Measure `LOCALCLK`, `/RAS`, `/CAS`, and `LINT1`/`DPYINT` cycles on a Midway Wolf Unit PCB during cached loops versus cache-missing code across DRAM, VRAM, and ROM.
- **Current implementation choice** — Model the exact 256-byte 4-segment LRU cache (1 state on hit, 4 × `(2 + wait_states)` on subsegment fill, `2 + wait_states` when `CONTROL.CD = 1`) and expose `Tms34010Bus::wait_states` so each board supplies its own wait counts without per-title hacks.
