---
system: snes
component: "5A22 HDMA"
question: "Does V=0 HDMA init set DoTransfer on disabled channels, what lands in DASxL on last-channel NTRL=0 indirect reload, and does H=1104 run when all channels finished?"
impact: medium
impact_note: "mid-frame HDMA enable, indirect termination, and post-HDMA raster timing."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1507 — 5A22 HDMA init `DoTransfer` on disabled channels, `NTRL=0` indirect low byte, and per-line entry gate

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) During scanline `V = 0` HDMA initialization when at least one channel is enabled in `$420C`, does real hardware set `DoTransfer = true` on all 8 channels (even those disabled in `$420C`), affecting a channel enabled mid-frame? (2) On indirect HDMA when `NTRLx == 0` triggers the 1-byte load oddity, is `DASxL` forced to `$00` or shifted from the previous `DASxH` (`indirectAddress >> 8`), and does this 1-byte load happen at `V = 0` init unconditionally or only for the last active channel? (3) On visible scanlines (`H = 1104`), if all channels enabled in `$420C` have already terminated (`HdmaFinished == true`), does the 5A22 still perform start/end sync + 8-clock overhead or skip HDMA completely?

## Why it matters

Mid-frame HDMA enabling (`$420C` writes after `V = 0`), indirect HDMA termination edge cases, and raster-timed CPU loops after an HDMA table finishes all depend on these exact cycle counts and `DASx`/`A2Ax` values.

## What the references say

- **Disabled-channel `DoTransfer`:** Both Mesen2 (`20ba206cef5b`: `SnesDmaController.cpp:133`) and `ares` (`f14ca4059b78`: `ares/sfc/cpu/dma.cpp:136`) set `DoTransfer = true` on all 8 channels during `V = 0` init if any HDMA channel is enabled; `ares` explicitly comments `//note: needs hardware verification`.
- **Indirect `NTRL = 0` low byte & init condition:** At `V = 0` init, Mesen2 (`SnesDmaController.cpp:147–159`) always does a 1-byte load (`TransferSize = lsb << 8`) whenever `NTRLx == 0`, whereas `ares` (`dma.cpp:154–159`) checks `hdmaCompleted && hdmaFinished()` (last active channel) and comments `//todo: should 0x00 be indirectAddress >> 8 ?`. During per-line reload, both check `NTRLx == 0 && IsLastActiveHdmaChannel(i)` and set low byte `$00`.
- **Per-line entry when all channels finished:** Mesen2 (`SnesDmaController.cpp:211,301`) enters `ProcessHdmaChannels()` whenever `_state.HdmaChannels != 0` (charging sync + 8 clocks even if every enabled channel already has `HdmaFinished == true`), whereas `ares` (`timing.cpp:41`) checks `if(hdmaActive())` (skipping completely once all enabled channels are finished).
- **Rev 1 `hdmaSetupPosition`:** `ares` (`timing.cpp:57`) uses `12 + 8 - dmaCounter()` for Rev 1 vs `12 + dmaCounter()` for Rev 2; Mesen2 models Rev 2 (`12 + (_masterClock & 7)`) only.

## How it could be settled

A real-SNES test ROM that: (a) enables ch0 at `V = 0` and enables ch1 mid-frame to observe whether ch1 transfers immediately, (b) pre-loads `DASx = $AA55` before an indirect `NTRL = 0` termination on both last and non-last channels and reads back `$43x5–$43x6`/`$43x8–$43x9`, and (c) latches `$2137` before/after `H = 1104` on a scanline after all enabled HDMA channels have terminated.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`) as the provisional contract for all three points, preserving `ares`'s Rev 1 `hdmaSetupPosition` formula on `CpuStepping::SCpuRev1` board rows.
