---
system: nes
component: "FDS CRC-16-CCITT LFSR & `$4025.4`"
question: "Does the `RP2C33` 16-bit CRC LFSR require two zero-byte shift-out cycles on write, raise IRQs during CRC writes, and update `$4030.4` on a specific bit edge?"
impact: medium
impact_note: "custom disk writers, copy protection, and `.qd` Error-27 tests"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1163 — RP2C33 CRC-16-CCITT 16-bit LFSR shift-out latency and `$4025.4` edge timing

- System — `nes`
- Impact — medium
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

During disk reads and writes on `RP2C33` silicon, when `$4025` bit 4 (`crc_control`) rises mid-byte or between bytes, does the internal 16-bit CRC LFSR require two zero-byte shift-out cycles on write, does it assert byte-transfer IRQs while shifting out the two CRC trailer bytes, and on which exact bit edge does `$4030.4` (`bad_crc`) update?

## Why it matters

Custom disk writers, copy-protection verifiers that intentionally write or inspect non-standard CRC sequences, and `.qd` Error-27 test disks depend on exact `$4025.4` transition timing relative to the 2-byte CRC trailer.

## What the references say

Both Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/Fds.cpp:304-354,380-390`) and ares (`f14ca405`: `ares/fc/fds/drive.cpp:60-100,160`) agree on the `CRC-16/KERMIT` polynomial (`$1021` / reflected `$8408`, LSB-first, init `$0000`, including the `$80` start mark). However, Mesen2 evaluates an immediate XOR-before-shift accumulator (no 2-byte zero flush on write), suppresses byte-transfer IRQs while `$4025.4 == 1` in write mode, and latches `_badCrc = (_crcAccumulator != 0)` once on the first byte step after `$4025.4` rises during read. ares models a literal 16-bit shift-register LFSR that injects two `$00` flush bytes immediately on the `$4025.4` `0 -> 1` write edge, continues asserting byte-transfer IRQs during CRC byte writes, and exposes live `crc16 != 0` on `$4030.4`.

## How it could be settled

Test-disk routine on `HVC-023` toggling `$4025.4` at varied cycle offsets around the final payload byte and two CRC bytes during both read and write, logging `/IRQ` edges and `$4030.4` readback.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) for the byte-level CRC update, `$4025.4` rising-edge `_badCrc` latch, and CRC-write IRQ suppression, while synthesizing real `CRC-16/KERMIT` trailers for `.fds` normalization and preserving `.qd` CRCs verbatim so `$4030.4` always reports live `bad_crc` without format-specific bypasses.
