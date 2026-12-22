---
system: tdo
component: "CLIO RAND / DSPP NOISE"
question: "What exact LFSR polynomial, width and stepping clock generate CLIO `RAND` (`0x003C`) and DSPP `NOISE` (`0x0EA`/`0x17F0`)?"
impact: low
impact_note: "RNG-dependent titles and noise instruments"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1048 — CLIO SEED/RAND and DSPP NOISE LFSR polynomial and clock rate

- System — `tdo`
- Impact — low
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §1, register map), DSPP specification (`crates/top-dspp/src/lib.rs` register map), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What exact LFSR polynomial, bit width, stepping clock, and seed-load behaviour generate CLIO `RAND` (`0x003C`, seeded via `SEED` at `0x0038`) and DSPP `NOISE` (`0x0EA` / host `0x17F0`), and are the two generators independent or coupled?

## Why it matters

Titles read `0x0340_003C` and `0x0340_17F0` for RNG (for example, mahjong tile dealing and gameplay randomness) and DSPP white-noise synthesis instruments read `0x0EA`. Deterministic replay requires a fixed, non-host-random generator; exact parity requires the silicon LFSR.

## What the references say

The 1993 Opera Hardware Addresses spec (pp. 23, 33, `official`) lists `SEED` (`0x0038`, 32-bit video dither / random seed), `RAND` (`0x003C`, read-only), and DSPP `NOISE` (`0x17F0`, 16-bit), and `Opera Hardware Specification` §3.15.10 (p. 89) describes the pseudo-random dither generator without publishing its polynomial. Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:826,870`, `libopera/opera_dsp.c:292`, `single-source (Opera)`) uses its own deterministic `prng32()` / `prng16()` seeded from a core option. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:349-360`, `src/devices/cpu/dspp/dspp.cpp:1985`, `single-source (MAME)`) masks `SEED` to `0x0FFF_0FFF`, returns constant `0` on `RAND`, and returns host `machine().rand()` on `NOISE`.

## How it could be settled

Write known seeds (including `0x0000_0001`, `0x8000_0000`, `0xFFFF_FFFF`, and `0xC693_B70F`) to `0x0340_0038` on real hardware, read back `0x0340_0038` (to confirm active mask width), and sample consecutive reads of `0x0340_003C` and `0x0340_17F0` at known `X25M` intervals to recover both LFSR polynomials via Berlekamp–Massey.

## Current implementation choice

Use deterministic, savestate-tracked integer PRNGs in `top-clio` and `top-dspp` (never host randomness, per `AGENTS.md` determinism rules), seeded from `SEED` writes / power-on constant, until hardware captures yield the exact silicon polynomials.
