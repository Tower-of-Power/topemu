---
system: nes
component: "FDS `RP2C33` `$4030` status"
question: "Which `$4030` bit carries the byte-transfer flag (`D1` vs `D7`), which bits are driven (`D6`/`D3`/`D2`) vs open bus, and which accesses clear Disk IRQ?"
impact: high
impact_note: "direct `$4030` polling (*Tonkachi Editor*, copiers) and IRQ dispatch"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1160 — RP2C33 `$4030` status bit layout (`D1` vs `D7` byte-transfer flag, `D6` end-of-head, and IRQ clear matrix)

- System — `nes`
- Impact — high
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

On real `RP2C33` and `RP2C33A` silicon, which `$4030` bit carries the byte-transfer flag (`D1` vs `D7`), which bits are driven (`D6` end-of-head, `D3` mirroring, `D2` DRAM-refresh watchdog on early revisions) versus floating open bus, and does reading `$4030` clear the byte-transfer flag and Disk IRQ or are those cleared exclusively by servicing `$4024` / `$4031` (and `$4025` / `$4023.0`)?

## Why it matters

Software that polls `$4030` directly instead of calling BIOS IRQ routines (such as *Tonkachi Editor*, disk copiers, and custom loaders) and IRQ handlers that distinguish Timer IRQ from Disk IRQ depend on exact `$4030` bit assignments and acknowledge side effects.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/Fds.cpp:429-450,471-490`) preserves open bus on bits 5 and 2 (`& 0x24`), drives bit 0 = Timer IRQ, bit 1 = `_transferComplete`, bit 3 = mirroring (`$4025.3`), and bit 4 = CRC error (commenting out bits 6 and 7 so they read `0`), and clears `_transferComplete` plus both Timer and Disk IRQs on `$4030` read (and clears Disk IRQ on `$4024` write, `$4025` write, and `$4031` read). ares (`f14ca405`: `ares/fc/fds/drive.cpp:106-120,145-156`, `ares/fc/fds/timer.cpp:17-22`) drives bit 0 (Timer IRQ), bit 1 (`pending`), bit 4 (`crc16 != 0`), bit 6 (`completed` / end-of-head), and bit 7 (`available` / write-ready), leaves bit 3 open bus, and clears `pending` on `$4030` read, `$4031` read, `$4024` write, and `$4025` write. NESdev Wiki hardware notes report bit 7 as the byte-transfer flag cleared by `$4024`/`$4031` rather than `$4030`, bit 6 as end-of-head, and note early `RP2C33` DRAM-refresh watchdog interactions.

## How it could be settled

Logic-analyzer and test-disk probe on identified `RP2C33-01`, `RP2C33A-01A`, and Sharp Twin Famicom `RP2C33A-02` boards polling `$4030` via `LDA`/`BIT` before and after `$4031` reads, `$4024` writes, `$4025` writes, and end-of-track arrival, while verifying open-bus persistence on undriven pins.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) as the Stage 1 baseline (`D0` Timer IRQ, `D1` byte-transfer complete, `D3` mirroring, `D4` live `bad_crc` for both `.fds` and `.qd`, `D2`/`D5` open bus, `D6`/`D7` `0`; `$4030` clears Timer and Disk IRQs, `$4031`/`$4024`/`$4025` clear Disk IRQ). Revisit once bench captures confirm `RP2C33`/`RP2C33A` bit 7 and bit 6 semantics.
