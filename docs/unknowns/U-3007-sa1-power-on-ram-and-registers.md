---
system: snes
component: "SA-1 power-on and region"
question: "What do cold volatile I-RAM/BW-RAM and unmapped `$2200–$23FF` holes read on silicon, and does PAL pin 127 (`Region`) affect anything beyond CIC lockout?"
impact: low
impact_note: "uninitialized-RAM reads, stray MMIO probes, and PAL SA-1 boards"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3007 — Cold power-on RAM/register state, unmapped $2200–$23FF hole readback, and PAL Region pin effects

- System — `snes`
- Impact — low
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

At cold power-on on physical SA-1 cartridges: (1) what deterministic or silicon-dependent patterns appear in volatile I-RAM and uninitialized BW-RAM? (2) What do SA-1 CPU reads from unused/write-only addresses inside `$2200–$23FF` return (SA-1 open bus vs `$FF`)? (3) Beyond selecting PAL CIC lockout, does tying SA-1 pin 127 (`Region`) to VCC (+5 V) alter any internal SA-1 register, timing divider, or H/V timer wrap count?

## Why it matters

Uninitialized-RAM reads, stray MMIO probes, and PAL SA-1 cartridges (*Kirby's Fun Pak*, *Dragon Ball Z: Hyper Dimension*, *PGA Tour '96*, *PGA European Tour*, *Power Rangers Zeo*) require a deterministic contract that does not rely on host randomness.

## What the references say

Mesen2 (`20ba206cef`: `Sa1.cpp:35,424,467`) initializes I-RAM via configurable console RAM fill (zero under deterministic D1 settings) and returns `_openBus` for unmapped SA-1 `$2200–$23FF` reads and S-CPU open bus for unmapped S-CPU `$2300–$23FF` reads. ares (`f14ca4059b`: `sa1.cpp:133–135`, `io.cpp:18–20,90`) and bsnes v115 zero-fill I-RAM on power-on, return S-CPU open bus on unmapped S-CPU reads, and return `$FF` (`unverified`) on unmapped SA-1 `$2200–$23FF` reads. MAME 0.289 (`sa1.cpp:160,412–440`) zero-fills I-RAM, returns S-CPU open bus on host reads, and returns `$FF` (`unverified`) on SA-1 reads. SNESdev pinout documentation notes pin 127 (`Region`) is grounded for NTSC and tied to VCC for PAL, and ares/MAME switch H/V timer V-wrap between 262 and 312 scanlines by console region, but no published hardware capture confirms whether pin 127 itself controls the V-timer wrap.

## How it could be settled

Dump cold-boot I-RAM and volatile BW-RAM on real NTSC and PAL SA-1 PCBs before initialization, read unused `$2200–$23FF` addresses from both CPUs with known open-bus bytes, and measure the SA-1 H/V timer period on a PAL SA-1 board (`SNSP-1L0N3S-01`) vs an NTSC SA-1 board.

## Current implementation choice

Zero-fill volatile I-RAM and uninitialized BW-RAM by default (with optional deterministic seeded configuration for testing), follow Mesen2's open-bus readback for unmapped `$2200–$23FF` holes, and select 262/312 H/V timer scanlines from the board's region profile (`crates/top-core/src/snes/chips/sa1.rs`, notes 9–10).
