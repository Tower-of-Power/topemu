---
system: nes
component: "FDS `$4023.0` / `$4026` / `$4033`"
question: "Do `$4030–$4033` remain readable when `$4023.0 = 0`, which writes are gated, and how do `$4026` and the battery comparator couple to `$4033`?"
impact: medium
impact_note: "diagnostics, BIOS boot checks, and Error `01` battery probes"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1161 — RP2C33 `$4023.0` master I/O disable and `$4026` / `$4033` external connector & battery readback

- System — `nes`
- Impact — medium
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

When `$4023` bit 0 (`disk_reg_enabled`) is cleared to `0`, do reads from `$4030–$4033` return live status registers or CPU open bus, which write registers among `$4020–$4026` remain writable, and what exact electrical coupling exists between `$4026` bits 7..0, the external connector inputs, and the `$4033` bit 7 battery comparator?

## Why it matters

Hardware diagnostics, BIOS initialization sequences, and homebrew polling disk insertion (`$4032`) or battery health (`$4033.7`) before enabling `$4023.0` or without pre-writing `$4026 = $80` observe different values under open-bus gating vs live readback.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/Fds.cpp:394-427,452-454,469,522-528`) ignores writes to `$4024–$4026` (still allowing `$4020–$4021` while `$4022` forces `_irqEnabled = false`) and returns CPU open bus for `$4030–$4033` reads whenever `_diskRegEnabled == false`; on `$4033` read it returns raw `_extConWriteReg` without forcing bit 7 = `1`. ares (`f14ca405`: `ares/fc/fds/drive.cpp:103-132,145,154`, `ares/fc/fds/timer.cpp:40`) ignores writes to `$4022`, `$4024`, and `$4025` when `$4023.0 == 0` while keeping `$4030–$4033` readable, and forces `$4033.7 = 1` over open bus without implementing `$4026` loopback. NESdev Wiki hardware tests report that `$4030–$4033` remain readable when `$4023.0 == 0`, `$4026` is a 7-bit external port output latch, and `$4033.7` is driven by the physical battery comparator (`1` = good, `0` = low -> BIOS Error `01`).

## How it could be settled

Run a small test program on an `HVC-023` RAM adapter that clears `$4023.0 = 0`, reads `$4030–$4033` across multiple open-bus values, writes `$4026` values `$00` and `$FF` while probing `$4033` with normal vs low battery supply voltage, and checks `$4020–$4022` reload/control persistence.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) for `$4023.0` write gating and `$4030–$4033` disable gating, while returning `($4026 & $7F) | (battery_good << 7)` on `$4033` (default `battery_good = 1`) so both `$4026` 7-bit loopback and the hardware battery status bit work reliably without requiring a prior `$4026.7 = 1` write.
