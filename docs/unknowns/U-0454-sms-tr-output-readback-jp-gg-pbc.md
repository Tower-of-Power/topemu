---
system: sms / gg / pbc
component: "Controller pins"
question: "What does TR output read back when the button externally holds it low?"
impact: medium
impact_note: output readback
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0454 — TH and TR output readback

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

What does TR output read back when the button externally holds it low? How do Japanese SMS, GG SMS mode and domestic MD/PBC handle TH and TR outputs?

## Why it matters

Games use output readback both to detect region and to poll peripherals.

## What the references say

MacDonald measured output levels echoed in export mode and zero in domestic mode on a switchable Genesis. [Hardware notes §4](https://www.smspower.org/uploads/Development/smstech-20021112.txt) (hw-measured for that Genesis). [Peripheral Ports](https://www.smspower.org/Development/PeripheralPorts) describes Japanese SMS TH outputs as zero, while [Region Detection](https://www.smspower.org/Development/RegionDetection) describes inversion on domestic PBC (single-source). MAME masks the sampled TR with the drive value. ares substitutes its modeled output level. GPGX suppresses Japanese output levels, and MiSTer treats the two TR pins differently in Japanese mode. GG SMS mode has additional EXT routing. `ref: mame@14a711c:src/mame/sega/sms_m.cpp:245-327,458-495`, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:147-165,242-263`, `ref: Genesis-Plus-GX@2499cd3:core/io_ctrl.c:517-525`, `ref: mister-sms@bb77fbd:rtl/io.vhd:604-608,634-638` (single-source each).

## How it could be settled

Drive each output high and low with the peripheral disconnected, then with TR held low. Read both pad ports across regions and GG compatibility mode.

## Current implementation choice

Export SMS2 returns the configured output level even for externally low TR. Japanese SMS TH output reads zero. Keep the remaining model-specific differences open.
