---
system: snes
component: "Super FX revisions (`VCR`/`MS0`)"
question: "What exact byte does `VCR` (`$303B`) return across MARIO CHIP 1 (blob/SMD), GSU-1, GSU-1A, GSU-2 and GSU-2-SP1, and which revisions implement `CFGR.MS0` fast multiply?"
impact: low
impact_note: "revision probes and exact board profiles (complements U-1577)."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3020 — Super FX VCR readback and MS0 support across silicon revisions

- System — `snes`
- Impact — low
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

What exact byte does `VCR` (`$303B`) return on each Super FX silicon package — `MARIO CHIP 1` (black blob vs 100-pin SMD), `GSU-1`, `GSU-1A`, `GSU-2` and `GSU-2-SP1` — and which revisions implement `CFGR.MS0` high-speed multiplication?

## Why it matters

Diagnostic programs, revision probes and exact board profiles distinguish MARIO CHIP 1, GSU-1 and GSU-2 by `VCR` and multiplier speed behavior. This complements `U-1577` (clock pins and `CLSR` across revisions).

## What the references say

Mesen2 (`Gsu.cpp:515`), ares (`gsu.cpp:32`), bsnes v115, MAME 0.289 (`superfx.cpp:604`) and FXPAK v1.12.0 (`gsu.v:646`) all hardcode `VCR = $04` regardless of cartridge board (consensus among emulators, not revision-aware). Fullsnes reports `VCR = $01` on the black-blob MARIO CHIP 1 and `VCR = $04` on GSU-2, leaves SMD MARIO CHIP 1, GSU-1, GSU-1A and GSU-2-SP1 unverified, and notes that `CFGR.MS0` is unimplemented on the black-blob MARIO CHIP 1 (single-source hardware notes).

## How it could be settled

Read `$303B` and time `FMULT`/`MULT` with `CFGR.MS0` toggled on verified cartridges spanning `SHVC-1C0N` (blob), `SHVC-1C0N5S-01` (SMD MC1), `SHVC-1CA0N5S-01` (GSU-1), `SHVC-1RA2B6S-01` (GSU-1A), `SHVC-1CB5B-01` (GSU-2) and `SHVC-1CB5B-20` (GSU-2-SP1).

## Current implementation choice

Follow the Mesen2 baseline (`VCR = $04` and `CFGR.MS0` functional) until per-revision measurements confirm exact `VCR` values and `MS0` gating (`crates/top-core/src/snes/chips/superfx.rs`, §8).
