---
system: snes
component: "SA-1 BW-RAM and I-RAM"
question: "Does `BWPA = 0` protect 256 B or 0 B, does protection block bitmap writes, does `$50–$5F` mirror BW-RAM on all silicon, and what do `$0800–$0FFF`/`$3800–$3FFF` return?"
impact: medium
impact_note: "BW-RAM protection boundaries, bitmap buffers, and memory-mirror probes"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3005 — BW-RAM protection boundaries, bitmap-write protection, $50–$5F mirror, and unmapped I-RAM upper half

- System — `snes`
- Impact — medium
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

On physical SA-1 silicon: (1) does `BWPA = 0` protect 256 bytes (`$0000–$00FF`) or 0 bytes? (2) Does BW-RAM write protection (`SWEN`/`CWEN`/`BWPA`) block SA-1 writes through the `$60–$6F` and `BMAP.7 = 1` bitmap windows, or only linear writes? (3) Do SA-1 banks `$50–$5F` mirror linear BW-RAM on every SA-1 silicon revision? (4) What do reads from the unmapped upper half of the I-RAM page (`$0800–$0FFF` on SA-1 and `$3800–$3FFF` on both CPUs) return (`$00` vs open bus)?

## Why it matters

SA-1 software probing memory mirrors, initializing BW-RAM protection with `BWPA = 0`, writing protected bitmap buffers, or accidentally reading `$3800–$3FFF` observes different data depending on these decode and protection rules.

## What the references say

Mesen2 (`20ba206cef`: `CpuBwRamHandler.h:44–53`, `Sa1BwRamHandler.h:39–48,104–112`, `Sa1.cpp:41–47,70`, `Sa1IRamHandler.h:13–20`) protects `256 << min(BWPA, 10)` bytes when `!SWEN && !CWEN`, enforces protection on bitmap-mode writes, maps SA-1 `$50–$5F` to BW-RAM, and returns `$00` for `$0800–$0FFF` and `$3800–$3FFF`. ares (`f14ca4059b`: `bwram.cpp:39–41,76–82,108–130`, `memory.cpp:36–55`) agrees on `256 << BWPA` when `!SWEN && !CWEN` and SA-1 `$50–$5F` BW-RAM mirroring, but bypasses protection in `writeBitmap()` and leaves `$0800–$0FFF`/`$3800–$3FFF` as open bus. bsnes v115 (`8e80d2f8a4`) and MAME 0.289 (`sa1.cpp:27,1143,1218,1299–1305`) omit BW-RAM write protection altogether; MAME also leaves SA-1 `$50–$5F` unmapped (`$FF`).

## How it could be settled

Run a hardware memory-probe ROM on an SA-1 cartridge testing `BWPA = 0` at `$40:0000` and `$40:0100`, testing `$60:0000` bitmap writes with `SWEN = CWEN = 0` and `BWPA = $0F`, reading/writing `$50:0000` from the SA-1 CPU, and reading `$0800` and `$3800` with known open-bus residue on both CPUs.

## Current implementation choice

Follow Mesen2: protect `256 << min(BWPA, 10)` bytes when `!SWEN && !CWEN` across both linear and bitmap windows, mirror SA-1 `$50–$5F` to linear BW-RAM, and return `$00` on `$0800–$0FFF`/`$3800–$3FFF` (`crates/top-core/src/snes/chips/sa1.rs`, notes 2–3).
