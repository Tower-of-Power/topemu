---
system: gb
component: "Super Game Boy (ICD2)"
question: "Does switching `$6003[1:0]` (÷4/÷5/÷7/÷9) preserve ICD2 prescaler phase, why does ÷4 glitch on hardware, and what exact reset-pin vs clock-gate and latch-clear behaviour occurs on `$6003.7` edges?"
impact: medium
impact_note: "Embedded GB clock adapter phase and reset semantics"
filed_from: "[Super Game Boy (ICD2) spec](../../crates/top-core/src/gb/sgb.rs) (issue #780) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2073 — ICD2 clock-divider live switching, ÷4 instability, and $6003.7 reset semantics

- System — `gb`
- Impact — medium
- Source keys and contract — Super Game Boy (ICD2) specification (`crates/top-core/src/gb/sgb.rs`), R-SGB #780, M-GB epic #742, ADR-0025 §9

## Question

When the SNES writes `$6003`, (1) does changing bits 1–0 (÷4, ÷5, ÷7, ÷9) while the embedded Game Boy runs preserve or reset the ICD2 prescaler counter phase, and what causes ÷4 (`00`, ~5.37 MHz on NTSC SGB1 / 5.24 MHz on SGB2) to glitch on real hardware; (2) does `$6003` bit 7 = `0` continuously assert the SM83 `/RESET` pin, gate `XI`, or both, and which ICD2 internal latches (row buffers, packet state, active player index) reset on `1 -> 0` versus `0 -> 1`?

## Why it matters

The embeddable clock-step adapter in ADR-0025 §9 must maintain deterministic phase across divider switches, reset assertions/releases, and save/restore cuts on both SGB1 (SNES-master derived) and SGB2 (dedicated 20.971520 MHz crystal).

## What the references say

`ares` (`f14ca4059b`, `ares/sfc/coprocessor/icd/icd.cpp:36-84`, `io.cpp:42-64`) stops stepping the GB core and emits zero audio frames while `$6003.7 == 0`, performs a soft power-reset of both the GB SoC and all ICD2 internal state (including the 4×512 row buffers, packet latches, active player index, and scanline/pixel counters) on a `0 -> 1` rising edge of `$6003.7`, and updates the GB step rate and APU sample rate immediately for ÷4/÷5/÷7/÷9 with a note that ÷4 is glitchy even on real hardware (single-source (ares)). `gb-ctr` (`8a7a0128e6`, `chapter/console/clocks.typ:20-22`) confirms ICD2 directly drives `XI` via ÷5 of SNES master (SGB1) or the 20.971520 MHz crystal (SGB2). `Pan Docs` (`728441ad54`, `SGB_Functions.md:83-104`) and `Fullsnes` document the ÷4/÷5/÷7/÷9 rates and `$6003.7` reset control without characterizing prescaler phase or ÷4 silicon timing violations. `SameBoy` (`ea667ad79a`) and `mGBA` (`568c431e0d`) do not model dynamic `$6003` divider switching or hardware reset edges.

## How it could be settled

Capture `XI`, `/RESET`, `PHI`, and `$6003` write strobes with a logic analyser on SGB1 and SGB2 while a SNES-side test program toggles `$6003.7` with varying pulse widths and switches `$6003[1:0]` mid-frame across ÷5/÷7/÷9/÷4, logging whether ICD2 row buffers and packet flags survive a `$6003.7` toggle and whether ÷4 glitches originate in SM83/cartridge access-time violations or ICD2 divider metastability.

## Current implementation choice

Follow `ares` and ADR-0025 §9: `$6003.7 = 0` holds the embedded GB in reset (outputting silent audio spans), `0 -> 1` releases cold GB reset and resets ICD2 latches, and `$6003[1:0]` updates the clock-step adapter's divisor cleanly at the timestamped write edge while preserving pending fractional phase.
