---
system: snes
component: "ST018 ARM I/O & status"
question: "What hardware function do ARM writes to $4000_0020..$4000_002C perform (timer vs config), and what are the silicon definitions of status bits 1, 4, 5, and 6?"
impact: low
impact_note: "retail title boots without them; needed for hardware-accurate config/error/redirect flags."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3057 — ST018 ARM-side `$4000_0020..$4000_002C` writes and status bits 1, 4, 5, and 6

- System — `snes`
- Impact — low
- Source keys and contract — [ST018 specification](../../crates/top-core/src/snes/chips/st018.rs), S-SNES-ST018 #920, M-SNES epic #651

## Question

What hardware function do ARM-side writes to `$4000_0020`, `$4000_0024`, `$4000_0028`, `$4000_002A`, and `$4000_002C` perform (a 24-bit timer, clock/wait-state configuration registers, or IRQ/exception controls), and what are the exact hardware meanings and read visibility on both CPUs of status register bits 1, 4, 5, and 6 (`$3804.R` and `$4000_0020.R`)?

## Why it matters

While *Hayazashi Nidan Morita Shougi 2* boots and plays with only status bits 0, 2, 3, and 7 implemented and writes to `$4000_0020..$4000_002C` ignored, hardware-accurate emulation and future diagnostics need to know whether those writes alter clock division, wait states, interrupts, or status flags (such as bit 4 fatal error or bit 5 exception redirection to `$6000_00xx`).

## What the references say

- Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`, `Core/SNES/Coprocessors/ST018/St018.cpp:275-320`): accepts writes at `$4000_0020`, `$4000_0024`, `$4000_0028`, and `$4000_002A` as no-ops (marked unknown), and exposes only bits 0, 2, 3, and 7 in `GetStatus()` for both CPUs (`single-source (Mesen2)`).
- ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/sfc/coprocessor/armdsp/memory.cpp:86-90`, `armdsp.cpp:41-42`, `armdsp.hpp:59-67`) and bsnes v115 (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`, `bsnes/sfc/coprocessor/armdsp/memory.cpp:86-90`, `armdsp.cpp:40-41`, `registers.hpp:14-21`): latch 24 bits across `$4000_0020/$24/$28` and reload a countdown timer on `$4000_002C` that decrements each clock with no side effect at zero; `status()` exposes only bits 0, 2, 3, and 7 (`consensus` between ares and bsnes v115; shared heritage).
- MAME 0.289 (`src/devices/bus/snes/st018.cpp:69-75,91-92`): maps `$4000_0020..$4000_002F` writes as `nopw()` ("Unknown write") and exposes only bits 0, 2, 3, and 7 in `status_r()` (`single-source (MAME)`).
- nocash `fullsnes` ("SNES Cart Seta ST018"): labels `$4000_0020/$24/$28/$2C` as Config 1–4, notes status bit 4 as a fatal-error flag checked by the SNES game (skipping transfers if set), bit 5 as an ARM-checked flag redirecting exceptions to `$6000_00xx`, bit 6 as ready/busy gated by `$FF41`, and bit 1 as unknown (`single-source (fullsnes)`).

## How it could be settled

Probe `$4000_0020..$4000_002F` from uploaded ARM test code on a physical `SHVC-1DE3B-01` board while reading both `$4000_0020` and `$3804`, observing any timing change, interrupt assertion, or status bit transition on bits 1, 4, 5, and 6.

## Current implementation choice

Follow the pinned Mesen2 baseline (and MAME consensus on observable effects): treat `$4000_0020..$4000_002F` writes as no-ops and return `0` for status bits 1, 4, 5, and 6 on both `$3804.R` and `$4000_0020.R`.
