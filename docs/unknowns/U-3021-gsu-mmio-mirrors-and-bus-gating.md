---
system: snes
component: "Super FX MMIO mirrors and gating"
question: "What are the exact `$3000–$34FF` mirrors across MC1 vs GSU-2, what byte returns on gated `G == 1` reads, does `$3000–$301F` use an even-byte latch with `$301D`-only prefetch, and is `$3031` writable?"
impact: medium
impact_note: "single-byte host writes and MMIO polling while GSU runs."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3021 — Super FX MMIO mirrors, GO=1 gating, byte latching and SFR high writes

- System — `snes`
- Impact — medium
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

What are the exact S-CPU MMIO address mirrors across `$3000–$34FF` on MARIO CHIP 1 vs GSU-1/GSU-2, what byte is returned for write-only or gated registers while `SFR.G == 1` (open bus vs `$00`), does `$3000–$301F` use a shared even-byte latch with ROM prefetch triggered only on `$301D`, and are writes to `$3031` (`SFR` high) ignored or applied?

## Why it matters

Software or test ROMs that write single bytes to `$3000–$301E`, poll MMIO addresses while the GSU runs, or write `$3031` observe different register state and readback values across emulators.

## What the references say

Mesen2 (`Gsu.cpp:481–626`) masks MMIO with `addr & $33FF`, gates reads during `G == 1` to `$3030/$3031/$303B` (returning `$00` otherwise) and writes to `$3030/$303A` (ignoring `$3031` even when stopped), uses an 8-bit even-byte latch for `$3000–$301F`, and triggers `R14` prefetch only on `$301D`. ares and bsnes v115 (`io.cpp:1–113`) mask with `0x3000 | (addr & 0x3FF)`, do not gate accesses during `G == 1`, write `$3000–$301F` bytes directly, trigger `R14` prefetch on both `$301C` and `$301D`, and allow writing `$3031`. MAME 0.289 (`superfx.cpp:421–546`) matches ares/bsnes except it does not trigger `R14` prefetch on host writes. FXPAK v1.12.0 (`gsu.v:671–755`) leaves gated reads floating (open bus) while allowing `$3031` writes. Fullsnes documents distinct mirror maps for MARIO CHIP 1 (`$3000–$347F`, open bus in gaps) and GSU-2 (`$3000–$34FF`, `$00` on unused/write-only status registers) and describes the even-byte latch on `$3000–$301F`.

## How it could be settled

Run an S-CPU probe on MARIO CHIP 1 and GSU-2 cartridges that sweeps `$3000–$35FF` with known MDR values both while `G == 0` and while `G == 1`, tests single-byte even/odd writes to `$3000–$301F` (including `$301C` alone), and writes `$3031`.

## Current implementation choice

Follow Mesen2 (`addr & $33FF`, `G == 1` gate returning `$00`, shared even-byte latch with `$301D` prefetch trigger, `$3031` read-only) (`crates/top-core/src/snes/chips/superfx.rs`, §1 and §7).
