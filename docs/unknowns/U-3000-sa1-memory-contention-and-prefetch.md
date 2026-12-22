---
system: snes
component: "SA-1 bus contention"
question: "What are the exact silicon SA-1 bus-contention stall cycles for ROM, I-RAM, and BW-RAM, does DRAM refresh or S-CPU idle cause conflicts, and do odd ROM branches conflict?"
impact: high
impact_note: "tight SA-1 loops, inter-CPU sync budgets, and ADR-0008 lookahead proofs"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3000 — Exact silicon SA-1 bus-contention stalls, DRAM-refresh masking, and ROM prefetch penalties

- System — `snes`
- Impact — high
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

On real Ricoh RF5A123 silicon, how many 10.74 MHz wait cycles does each SA-1 CPU or DMA access lose when colliding with an S-CPU ROM, BW-RAM, or I-RAM cycle (including FastROM vs SlowROM vs S-CPU DMA speeds), does S-CPU DRAM refresh or an S-CPU internal idle cycle ever cause a conflict, and do taken odd-address ROM branches or interrupt entries incur an extra ROM-conflict wait cycle?

## Why it matters

Tight SA-1 execution loops and inter-CPU synchronization budgets (and ADR-0008 lookahead proofs) depend directly on exact cycle-by-cycle stall counts and whether S-CPU idle/refresh cycles leave the cartridge bus free.

## What the references say

Mesen2 (`20ba206cef`: `Sa1Cpu.cpp:91–144`, `SnesMemoryManager.cpp:259,326`) checks the persistent last Bus-A memory type (so S-CPU idle cycles and DRAM refresh still report the prior Bus-A type), adds +1 cycle on ROM conflict, +2 cycles on BW-RAM conflict, and +1 cycle on I-RAM conflict (+2 when S-CPU speed is 6 master clocks); odd-address taken branches in ROM add +1 cycle without checking ROM conflict (`single-source (Mesen2)`). ares (`f14ca4059b`: `memory.cpp:5–55`, `rom.cpp:1–5`, `bwram.cpp:1–5`, `iram.cpp:1–4`) and bsnes v115 (`8e80d2f8a4`: matching files) test `cpu.r.mar` per wait step (up to +2 cycles on I-RAM and BW-RAM), suppress I-RAM conflicts during DRAM refresh (`cpu.refresh() == 0`), and route odd-address ROM branches through `idleJump()` (adding +1 on ROM conflict). MAME 0.289 (`sa1.h:76–78`, `sa1.cpp:1185–1220`) adds +1 on ROM, +2 on I-RAM, and +3 extra (4 total) on BW-RAM conflict, with no jump or odd-branch ROM prefetch penalties.

## How it could be settled

Run a cycle-counting SA-1 benchmark ROM on a real SA-1 cartridge (such as *Super Mario RPG* or *Kirby Super Star* donor hardware) while the S-CPU executes controlled loops in WRAM, SlowROM, FastROM, I-RAM, BW-RAM, S-CPU DMA, and DRAM refresh windows, comparing iteration counts and logic-analyzer bus traces.

## Current implementation choice

Follow Mesen2's contention and ROM jump/odd-branch rules as the baseline contract (`crates/top-core/src/snes/chips/sa1.rs`, note 4), synchronizing conservatively on S-CPU Bus-A accesses to ROM, I-RAM, and BW-RAM.
