---
system: snes
component: "SA-1 timers"
question: "Do the SA-1 H/V and 18-bit linear timers synchronize with PPU short/long scanlines, what is the exact `CTR` phase reset, and do timers run while SA-1 is halted or in reset?"
impact: high
impact_note: "raster-aligned SA-1 timer IRQs and linear cycle budgeting; Mesen2 omits timers"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3001 — SA-1 H/V and 18-bit linear timer PPU synchronization, phase, and halt behavior

- System — `snes`
- Impact — high
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

On physical SA-1 silicon, does the H/V timer (`TMC.7 = 0`) run strictly free-running at fixed 341 dots × 262/312 scanlines from `CTR` (`$2211`), or does it track the console's short NTSC scanline (line 240 non-interlace) and long PAL interlace lines? What is the exact sub-dot phase reset on `$2211`, and do the H/V and 18-bit linear timers keep ticking while `SA1-RDYB = 1` or `SA1-RESB = 1`?

## Why it matters

SA-1 software using H/V timer IRQs for raster-aligned work or linear timers for cycle budgeting will drift relative to S-PPU scanlines if the scanline/field lengths or halt gating differ from hardware.

## What the references say

Mesen2 (`20ba206cef`: `Sa1.h:16`, `Sa1.cpp:122–155,369–380`) latches `$2210–$2215` writes but leaves timer counting, `HCR`/`VCR` (`$2302–$2305`), `CFR.6`, `CIC.6`, and timer IRQ unimplemented (`TODO`). ares (`f14ca4059b`: `sa1.cpp:58–87,140`, `io.cpp:36–47,267–296`), bsnes v115 (`8e80d2f8a4`), and MAME 0.289 (`sa1.cpp:208–258,452–474,742–763`) agree on a 4-master-clock (1-dot) free-running cadence: H/V mode wraps H at 341 dots and V at 262 (NTSC) or 312 (PAL) lines without short/long line adjustments; linear mode runs an 18-bit dot counter (9-bit H + 9-bit V); `$2211` clears both counters to 0; `$2302` latches H and V into `HCR`/`VCR`; timers keep ticking while SA-1 is halted (`RDYB`/`RESB`). Official documentation describes the H/V timer as independent of the PPU and requiring periodic `CTR` resynchronization (`official`).

## How it could be settled

Run a test ROM on real NTSC and PAL SA-1 cartridges that starts `CTR` at a known PPU VBlank, samples `HCR`/`VCR` after 1, 10, and 100 frames in progressive and interlaced modes, and tests timer progression across `SA1-RDYB = 1` and `SA1-RESB = 1`.

## Current implementation choice

Adopt the ares/bsnes/MAME consensus timer model (4-master-clock dot cadence, fixed 341 × 262/312 H/V wrap, 9+9-bit linear wrap, atomic `$2302` latch, free-running across `RDYB`/`RESB`) because Mesen2 omits timers (`crates/top-core/src/snes/chips/sa1.rs`, note 9).
