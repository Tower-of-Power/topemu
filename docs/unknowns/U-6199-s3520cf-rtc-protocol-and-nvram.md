---
system: arcade
component: "Seiko Epson S-3520CF RTC (NSS + SFC Box)"
question: "What are the exact S-3520CF serial edge timing, STA/LOST status bits, control-register effects and 15-byte NVRAM persistence rules?"
impact: medium
impact_note: "Shared by both Nintendo Super System and Super Famicom Box; affects bookkeeping clock and 15-byte battery RAM."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6199 — Seiko Epson S-3520CF RTC (NSS + SFC Box)

## Question

On the Seiko Epson `S-3520CF` serial 4-bit RTC shared by NSS and Super
Famicom Box, what are the exact clock-edge sample/drive timings (noting the
SFC Box data-setup difference), `STA` (`$E.3`) and `LOST` (`$E.2`) status bit
behaviour, `24/12`/`30ADJ`/`CNTR` (`$D`) semantics, and mode 2/3 15-byte
NVRAM addressing?

## Why it matters

Both boards depend on `S-3520CF` for real-time calendar display and small
battery-backed state. TopEmu's existing `top_snes::chips::misc::Rtc4513` is a
different Epson chip (parallel 4-bit bus without the 1-bit pipeline delay or
15-byte RAM modes).

## What the references say

- `single-source` (MAME `s3520cf.cpp:9–13,189–278,312–335`): flags `TODO` on
  address kludge, SRAM hookups/save and system bits; shifts LSB-first on rising
  clock with an 8-clock delayed output; does not set `STA`/`LOST`, `24/12`,
  `30ADJ` or `PM/AM`; uses a hardcoded `+15` offset for mode 3 vs nibble-packed
  15-byte buffer.
- `single-source` (`fullsnes.htm:25086–25175`): specifies 2 pages of 15×4 bits
  (120 bits = 15 bytes total), `STA` high for ~3.9 ms around second rollover,
  `LOST` battery-fail flag, `30ADJ`, `24/12`, `PM/AM` even in 24-hour mode, and
  notes NSS drives data on falling `/CLK` whereas SFC Box updates shortly after
  falling `/CLK`.

## How it could be settled

Obtain the Seiko Epson `S-3520CF` datasheet or run serial probes on an
`NSS-01-CPU` or `PU 0871-101` board covering modes 0–3, `STA` window timing,
`30ADJ`, `24/12` and power-loss `LOST` recovery.

## Current implementation choice

No driver yet. Implement a dedicated shared `top-s3520cf` (or module) with
deterministic crystal-derived seconds/3.9 ms `STA` phase and 15-byte
`RtcNvram` persistence separate from `top_snes::chips::misc::Rtc4513`.
