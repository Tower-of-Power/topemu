---
system: arcade
component: "CoJag AT28C16 EEPROM and DS1232 watchdog"
question: "How does the AT28C16 write-enable latch gate writes, do games poll write-cycle completion, and what is the DS1232 timeout?"
impact: medium
impact_note: "high scores, calibration persistence, and reset stability"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6135 — AT28C16 write-enable gate, busy timing, and DS1232 watchdog timeout

## Question

Does CoJag hardware strictly require a write to `A40000` (68EC020) / `16000000` (R3041) before every single `AT28C16` byte write, do GUTS routines poll `AT28C16` Data Polling (bit 7 complement) or Toggle Bit (bit 6) during the internal write cycle (`t_WC`), and which `TD` pin strapping sets the `DS1232` watchdog timeout (150 ms, 600 ms, or 1.2 s)?

## Why it matters

High scores, cabinet settings, and lightgun calibration persist in the 2 KiB `AT28C16` EEPROM. Ignoring the write-enable gate lets stray writes corrupt NVRAM, while missing write-busy polling or using the wrong `DS1232` timeout can fail GUTS EEPROM tests or trigger spurious resets.

## What the references say

M1 47, 60, 222, 224, 761–794, 1142–1144, 1158–1160 (`single-source (MAME)`) maps `AT28C16` in D31..D24 on 68EC020 and D7..D0 on R3041 with unused bits read as `1`, maps `eeprom_enable_w` at `A40000` / `16000000`, comments out the `if (m_eeprom_enable)` check on writes (clearing the flag afterward), models zero write-cycle delay, and attaches MAME's default `WATCHDOG_TIMER` without a configured `DS1232` `TD` period.

## How it could be settled

Inspect the `AT28C16` `/WE` gating logic and `DS1232` pin 7 (`TD`: GND / float / Vcc) in TM-405 Chapter 5, and observe GUTS EEPROM write/verify loops on hardware.

## Current implementation choice

No driver yet. Plan stores 2 KiB EEPROM with `0xFF` erased default, models per-board byte lanes (`D31..D24` vs `D7..D0`), and keeps write-gate enforcement and `t_WC` / `DS1232` period configurable until verified.
