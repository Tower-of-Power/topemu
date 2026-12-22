---
system: gb
component: "Super Game Boy (ICD2)"
question: "How do `ICD2-N` and `ICD2-R` (`$600F` `$21` vs `$61`) differ in partial address decode, unused-port mirrors/open bus, `$6000` VBlank row clamping (`$11` vs `18–19`), and the `$6002.0` clear edge on `$7000`?"
impact: medium
impact_note: "SNES-side ICD2 register polling and `#953` integration"
filed_from: "[Super Game Boy (ICD2) spec](../../crates/top-core/src/gb/sgb.rs) (issue #780) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2072 — ICD2 partial address decode, chip revisions ($600F), and $6000/$7000 edge semantics

- System — `gb`
- Impact — medium
- Source keys and contract — Super Game Boy (ICD2) specification (`crates/top-core/src/gb/sgb.rs`), R-SGB #780, M-GB epic #742, ADR-0025 §9

## Question

Across retail `ICD2-N` and `ICD2-R` silicon revisions (`$600F` returning `$21` versus `$61`), what is the exact SNES-side address decode mask and readback on write-only/unassigned ports (`$6001`, `$6003–$600E`, `$6800–$6FFF`), does `$6000` clamp bits 7–3 to `$11` during VBlank or expose rows 18–19 (`scanline & ~7`), and does reading `$7000` alone (or any read in `$7000–$700F` / `$700F`) clear the `$6002` packet-ready flag?

## Why it matters

SNES-side SGB firmware, homebrew SNES/SGB tools, and the `#953` SNES-side ICD2 integration rely on `$6000` polling for VBlank/row synchronization, `$6002`/`$7000` handshaking for packet reception, and `$600F` revision identification.

## What the references say

`ares` (`f14ca4059b`, `ares/sfc/coprocessor/icd/io.cpp:1-34`, `mia/Database/Super Famicom Boards.bml:111,572`) maps `00-3F,80-BF:6000-67FF,7000-7FFF`, applies mask `$40F80F` on reads (while writes mask 16 bits only), returns `(scanline & ~7) | write_bank` at `$6000` (so VBlank lines 144–153 yield rows 18–19), returns constant `$21` at `$600F`, returns `$00` for all other reads, and clears the packet-ready flag specifically when `(address & 15) == 0` (`$7000`). `Fullsnes` and NESdev hardware surveys report `$600F` returning `$21` on unbranded `ICD2-R` chips (with internal read mirrors: `$6001/$6004–$6005 -> $6000`, `$6003/$6006–$6007 -> $6002`, `$6008–$600E -> $600F`) versus `$61` on logo-marked `ICD2-R` chips (returning SNES open bus, typically with bit 3 set), and describe `$6000` bits 7–3 as `$00–$11` with `$11` during VBlank and bit 2 clear (single-source hardware documentation). `SameBoy` (`ea667ad79a`) and `mGBA` (`568c431e0d`) emulate SGB at HLE and do not model SNES-side ICD2 registers.

## How it could be settled

Run a SNES-side probe ROM (uploaded via `DATA_TRN` + `JUMP` on retail SGB1 `SGB-R-10`/`SGB-N-10` and SGB2 `SHVC-SGB2-01` cartridges) that dumps `$6000–$7FFF` reads across active scanlines and VBlank, verifies `$600F` (`$21` vs `$61`) and unused-port mirrors/open bus, and reads `$7001–$700F` before `$7000` to confirm the exact `$6002.0` clear trigger.

## Current implementation choice

Adopt `ares`'s LLE baseline (`$40F80F` decode mask, `$600F = $21`, `$7000`-read clearing `$6002.0`, and `(scanline & ~7) | write_bank` at `$6000`), keeping the ICD2 stepping (`$21` vs `$61`) as a profile parameter for `#953`.
