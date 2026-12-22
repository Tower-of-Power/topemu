---
system: snes
component: "S-SMP / S-DSP clock"
question: "What is the representative ceramic resonator frequency distribution across SNES / SFC board revisions, and should board rows beyond 32,040 Hz include additional warm-state rates?"
impact: medium
impact_note: "shifts CPU↔APU handshake timing and audio pitch."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1550 — SNES APU ceramic resonator frequency dispersion and thermal drift

- System — `snes`
- Impact — medium
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §6), S-DSP specification (`crates/top-sdsp/src/lib.rs` §10), S-SNES-APU #852, M-SNES epic #651 (D3, D4)

## Question

What is the representative ceramic resonator frequency distribution across SNES / Super Famicom board revisions (`SHVC-SOUND`, `SNS-CPU-GPM`, `SNS-CPU-RGB`, `SNS-CPU-APU`, `SNS-CPU-1CHIP`, `SNS-101`), and should named board rows beyond the `32,040 Hz` (`24,606,720 Hz`) default include additional measured warm-state rates?

## Why it matters

Because the SNES APU runs on an independent ceramic resonator asynchronous to the quartz-locked S-CPU master clock, the relative S-CPU-to-APU speed ratio changes audio pitch slightly and shifts exact handshake timing in games with tight CPU↔APU polling loops (such as *Kishin Douji Zenki* and *Kawasaki Superbike Challenge*). Under Epic #651 D4, the APU clock is part of the deterministic board-row identity rather than a floating enhancement.

## What the references say

The datasheet nominal ceramic resonator is `24,576,000 Hz` (`32,000 Hz` S-DSP sample rate, `1,024,000 Hz` S-SMP bus cycle), used by MAME (`src/devices/sound/s_dsp.cpp`) and Mesen2's raw C++ struct default (`Core/Shared/SettingTypes.h:594`). All three accuracy-focused SNES emulators ship **`32,040 Hz`** (`24,606,720 Hz` resonator, `1,025,280 Hz` S-SMP bus cycle) by default: Mesen2 UI (`20ba206c`: `UI/Config/SnesConfig.cs:62`, `SpcClockSpeedAdjustment = 40`), ares (`f14ca405`: `ares/sfc/system/system.hpp:39`), and bsnes v115 (`consensus`). Crowdsourced real-console measurements using `lidnariq`'s `smpspeed.sfc` (2023–2025, `hw-measured`) span `31,965–32,182 Hz` warm with a community average near `32,076 Hz`, and show consoles warming upward by several Hz over 25–60 minutes (e.g., 1CHIP NTSC `~32,036 -> 32,043 Hz`, 1/1/1 SFC `~32,080 -> 32,090 Hz`, PAL 1CHIP `~32,083 -> 32,091 Hz`, 2/1/3 SFC `~32,147 -> 32,152 Hz`).

## How it could be settled

Cross-board `smpspeed.sfc` logs indexed by motherboard revision and resonator part marking, combined with #865 (`S-SNES-SYS`) board-row definitions and regression sweeps across handshake-sensitive titles.

## Current implementation choice

Recommend **`24,606,720 Hz`** (`32,040 Hz` S-DSP sample rate, exact `267/400` ratio to `48,000 Hz`) as the named default board-row APU clock (`consensus`), with an explicit `24,576,000 Hz` (`32,000 Hz`, exact `2/3`) nominal board row and optional `24,634,368 Hz` (`32,076 Hz`) warm-mean row; never drift dynamically inside `top-core`.
