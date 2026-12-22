---
system: snes
component: "ST018 reset & ready"
question: "How does $3804.W encode reset (bit 0 vs nonzero vs $01/$FF), what is STAT.7 ready latency (instant vs 65,536 cycles), and what survives $3804 or console /RESET?"
impact: medium
impact_note: "governs boot/recovery handshake timing and console soft-reset recovery."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3058 — ST018 `$3804` reset register encoding, `STAT.7` ready latency, and console `/RESET` behaviour

- System — `snes`
- Impact — medium
- Source keys and contract — [ST018 specification](../../crates/top-core/src/snes/chips/st018.rs), S-SNES-ST018 #920, M-SNES epic #651

## Question

What is the exact hardware behaviour of S-CPU writes to `$3804` and of the SNES console `/RESET` line on `SHVC-1DE3B-01` — specifically:
1. Does `$3804.W` inspect all 8 bits (any non-zero = reset, or distinct `$00` normal / `$01` hard reset / `$FF` soft reset) or only bit 0 (`data & 1`)?
2. Does ARM reset occur on the `0 -> 1` assertion edge, continuously while held, or on the `1 -> 0` release edge, and does `STAT.7` rise immediately on release or after a hardware reset-sequence delay (such as 65,536 ARM clocks)?
3. Does a `$3804` reset or a console `/RESET` button press clear the mailbox latches (`STAT.0`, `STAT.2`, `STAT.3`) and/or preserve the 16 KiB internal work RAM?

## Why it matters

Reset-handshake timing (`$3804.W` followed by polling `STAT.7`) is executed during boot and recovery; furthermore, Mesen2's empty `St018::Reset()` interacts poorly with `_masterClock = 0` on console soft reset, so TopEmu needs an explicit, well-defined reset contract.

## What the references say

- Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`, `Core/SNES/Coprocessors/ST018/St018.cpp:54-69,122-128,313-320`): treats any non-zero `$3804.W` as holding reset (`ArmReset = value != 0`), halts ARM execution while held, calls `ArmV3Cpu::PowerOn(true)` on the `ArmReset: true -> false` release edge, immediately reports `STAT.7 = !ArmReset` with zero startup delay, preserves mailbox latches across `$3804` reset, and leaves `St018::Reset()` empty on console Reset (`single-source (Mesen2)`).
- ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/sfc/coprocessor/armdsp/io.cpp:39-43`, `armdsp.cpp:21-33,47-66`, `cartridge/cartridge.cpp:77`) and bsnes v115 (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`, `bsnes/sfc/coprocessor/armdsp/armdsp.cpp:21-33,84-107`): mask `data & 1`, invoke `reset()` on the `0 -> 1` rising edge, clear `ready`, `signal`, `cputoarm.ready`, and `armtocpu.ready`, hold `STAT.7 = 0` for `65,536` ARM clocks after reset release before setting `STAT.7 = 1`, and run full `power()` (randomizing 16 KiB RAM) on console Reset (`consensus` between ares and bsnes v115; shared heritage).
- MAME 0.289 (`src/devices/bus/snes/st018.cpp:43-48,69-75,138-141`): masks `BIT(data, 0)`, drives `INPUT_LINE_RESET` directly with `STAT.7 = !m_copro_reset` (zero delay), leaves latches untouched on `$3804.W`, and resets `m_signal`, `m_copro_reset`, and `INPUT_LINE_RESET` on `device_reset()` (`single-source (MAME)`).
- nocash `fullsnes` ("SNES Cart Seta ST018"): annotates `$3804.W` as `00h = Normal`, `01h = HardReset`, `FFh = SoftReset?` (`single-source (fullsnes)`).

## How it could be settled

Write `$00`, `$01`, `$02`, and `$FF` to `$3804` from an SNES test ROM on a real `SHVC-1DE3B-01` board (or bus-captured cartridge), polling `$3804.R` with an H/V counter to measure exact `STAT.7` latency, checking whether `STAT.0`/`STAT.2`/`STAT.3` and `$E000_0000` RAM survive each reset pattern and console `/RESET`.

## Current implementation choice

Follow the pinned Mesen2 `$3804.W` contract (`ArmReset = value != 0`, ARM held in reset while asserted, reset applied on release, immediate `STAT.7 = !ArmReset`, mailbox latches preserved across `$3804.W`), while on console `/RESET` re-synchronizing the ST018 clock domain cleanly to the console reset epoch and resetting ST018 CPU and host-interface state (avoiding Mesen2's clock-skew stall bug) until hardware measurements settle reset preservation and `STAT.7` delay.
