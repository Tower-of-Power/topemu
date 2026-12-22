---
system: 3do
component: "ARM60 / MADAM alignment"
question: "Do retail MADAM and ANVIL assert `ABORT` (`BWACC`) on unaligned word accesses or allow ARM60 big-endian `LDR` rotation?"
impact: high
impact_note: "halfword `LDR [Rn, #2]` idioms versus fault handling"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1016 — Unaligned word accesses: MADAM BWACC abort versus ARM60 rotation

- System — `3do`
- Impact — high
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` note 11), M-3DO epic #422, issue #436

## Question

Does production 3DO MADAM (RED/GREEN on FZ-1/GoldStar) or ANVIL (FZ-10) silicon actually assert the ARM60 `ABORT` pin and set `AbortBits` bit 12 (`BWACC`) on a CPU word access (`nBW = 1`) with `A[1:0] != 0`, or does the memory controller ignore `A[1:0]` and let ARM60 complete big-endian right-rotation on `LDR`/`SWP`?

## Why it matters

Because ARMv3 lacks `LDRH`/`STRH`, the ARM60 datasheet (§4.15.6 p.64) explicitly recommends `LDR Ra, [Rb, #2]` followed by `LSR #16` / `ASR #16` to load big-endian halfwords. If MADAM aborts every unaligned word access, any code using ARM60's standard halfword-load idiom traps to `0x10`; conversely, if MADAM does enforce `BWACC`, unaligned word bugs in software or Portfolio fault-handling tests must take Data Abort.

## What the references say

- Opera Hardware Specification (18 Aug 1993, §2.3.0.0 p.19 and §2.4.1 item 7 p.27) and Opera Hardware Addresses (20 Oct 1993, `AbortBits` `0x0020` bit 12 `BWACC`, p.14): state that any CPU word access with non-zero `A[1:0]` is prevented and triggers an `ABORT` setting `BWACC`. Confidence: `official` (pre-production/design specification).
- Zarlink ARM60 Data Sheet (`DS3553` Issue 4.2, §4.7.3 p.38, §4.8.3 p.42, §4.9.1 p.48): ARM60 itself drives `A[1:0]` unmodified and rotates word `LDR`/`SWP` right by `8 * (addr & 3)` if not aborted. Confidence: `official`.
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:1589-1590, 1844-1848`) and MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/arm7/arm7.cpp:2846-2854`, `src/mame/misc/3do_madam.cpp`): neither raises `BWACC` Data Abort; both execute ARM60 rotation. Confidence: `consensus`.

## How it could be settled

Run a 3DO test CD-R on real FZ-1 (MADAM) and FZ-10 (ANVIL) consoles that installs a Data Abort handler, executes `LDR`, `STR`, `LDM`, `STM`, and `SWP` to DRAM, VRAM, ROM, and MADAM/CLIO addresses with `A[1:0] = 01, 10, 11`, and logs whether the abort vector fires, the value of `AbortBits`, and the loaded register value.

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The ARM60 core always presents the unmasked `addr` (including `A[1:0]`) on `top-bus::CycleReq` and applies `ROTR(word, 8 * (addr & 3))` on `LDR`/`SWP` when the bus returns `Ok`, or takes Data Abort if the bus returns `BusError`. The 3DO board bus defaults to no `BWACC` abort (Opera/MAME consensus) until real-hardware probing settles MADAM/ANVIL behaviour.
