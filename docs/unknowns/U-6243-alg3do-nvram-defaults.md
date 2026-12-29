---
system: arcade
component: "ALG 3DO SlowBus NVRAM defaults and schema"
question: "How is fresh 32 KiB SlowBus SRAM formatted on ALG 3DO cabinets, and what files store coinage, bookkeeping, high scores, and gun calibration?"
impact: medium
impact_note: "affects first-boot defaults, calibration persistence, and battery-loss recovery"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6243 — ALG 3DO NVRAM factory defaults and arcade file schema

## Question

On a blank or battery-depleted ALG 3DO cabinet, does the firmware expect pre-formatted `LinkedMemDisk` v2 SRAM or auto-format `0xFF`-erased SRAM at `0x0314_0000..=0x0317_FFFF`? What filenames and byte layouts store coin/pricing settings, bookkeeping counters, high scores, and light-gun calibration offsets?

## Why it matters

If an arcade title assumes pre-formatted `LinkedMem` (similar to certain retail titles noted in `pbus.rs:733-741`), booting with `0xFF` bytes breaks operator settings and calibration persistence.

## What the references say

- **TopEmu retail 3DO spec** (`crates/top-machine-tdo/src/pbus.rs:703-745`, `crates/top-machine-tdo/src/nvram.rs:1-128`) — documents the 32 KiB word-strided SlowBus SRAM and `LinkedMemDisk` v2 header; notes Opera pre-formats empty volumes while MAME initializes unbacked NVRAM to `0xFF`.
- **No ALG 3DO arcade NVRAM dump analysis** was reviewed for this study.

## How it could be settled

Boot `alg3do` firmware with both `0xFF`-erased and empty `LinkedMem`-formatted 32 KiB images, enter the operator menu, save pricing and gun calibration, and inspect the resulting `LinkedMem` directory entries.

## Current implementation choice

No arcade driver yet. Plan allocates a cabinet-scoped 32 KiB `BatterySram` image under ADR-0070, separate from retail `TdoNvramProfiles`, defaulting to an empty `LinkedMem` volume matching retail TopEmu until tested.
