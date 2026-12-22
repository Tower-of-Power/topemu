---
system: snes
component: "5A22 H/V IRQ & NMI"
question: "What internal gate path causes the HTIME=0 extra 4-clock delay and 8-clock IRQ / 4-clock NMI delays, and does V=0,H=339 double-trigger?"
impact: medium
impact_note: "cycle-exact t-1/t/t+1 IRQ and NMI edge fixtures."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1509 — 5A22 H/V IRQ `HTIME=0` extra delay, 8-clock IRQ / 4-clock NMI gate path, and `V=0,H=339` double-trigger

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) What exact internal 5A22 gate path causes `HTIME = 0` H-IRQs to fire `4` master clocks later than `HTIME > 0` H-IRQs, and causes the `8`-clock IRQ assertion delay / `4`-clock NMI trigger delay (`H = 2` flag vs `H = 6` NMI)? (2) Does configuring `VTIME = 0, HTIME = 339` trigger an HV-IRQ twice (on scanline 0 at `H = 2` right after `_vCounter` resets to `0`, and again at the end of scanline 0 / start of scanline 1)?

## Why it matters

Raster-split demos and cycle-exact IRQ timing tests probing `t-1`/`t`/`t+1` edges around `HTIME = 0`, `HTIME = 339`, and `VTIME = 0` depend on exact 4-clock granularity of `$4210`, `$4211`, and CPU vector entry.

## What the references say

Mesen2 (`20ba206cef5b`: `Core/SNES/InternalRegisters.h:79–158`) models the 5A22's internal H/V counters from `rgalland/SNES_S-CPU_Schematics` and explicitly lists these exact three open questions in its source notes: `_needIrq` is loaded with `3` (`12` clocks) when `EnableHorizontalIrq && hClock == 6` (`HTIME == 0`) versus `2` (`8` clocks) otherwise, NMI triggers at `hClock == 6` while `_nmiFlag` sets at `hClock == 2`, and `V = 0, H = 339` double-triggering is marked unverified. `ares` (`f14ca4059b78`: `ares/sfc/cpu/irq.cpp:1–49`) instead polls `vcounter(10)` / `hcounter(10)` every 4 clocks with `(vcounter(6) || hcounter(6))` last-dot suppression, `htime = (raw + 1) << 2`, and `status.irqLock = 1` on `$4200` writes.

## How it could be settled

Inspect the decapped S-CPU-B gate schematics (`rgalland/SNES_S-CPU_Schematics`) alongside a real-SNES test ROM probing `HTIME = 0`, `HTIME = 1`, `HTIME = 338`, `HTIME = 339` at `VTIME = 0` and `VTIME = 261`, recording exact `$2137` H/V latches inside the IRQ/NMI handlers.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`): explicit 5A22 internal `_hCounter`/`_vCounter` clocked at `hClock = 2, 6, 10, …`, `_needIrq = 3` at `hClock == 6` (`HTIME = 0`) vs `2` otherwise, `_nmiFlag` set at `H = 2` and NMI triggered at `H = 6`.
