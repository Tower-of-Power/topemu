---
system: arcade
component: "ALG 3DO BIOS and ROM map"
question: "How does the reported 512 KiB alg3do firmware (saot_rom2.bin) map into 0x0300_0000..=0x030F_FFFF, and does it pair with a stock 1 MiB ROM1?"
impact: high
impact_note: "blocks cold boot and reset-vector fetch"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6231 — `alg3do` BIOS (`saot_rom2.bin`) mapping, ROM1/ROM2 split, and RSA omission

## Question

How does the ALG 3DO arcade firmware image `saot_rom2.bin` (also referred to as `3do_arcade_saot.bin`, reported as 524,288 bytes / 512 KiB) map into the 1 MiB CPU boot window `0x0300_0000..=0x030F_FFFF` (mirrored twice, padded with `0xFF`, or banked via CLIO `ADBIO` bit 2 as `ROM2` alongside a separate 1 MiB `ROM1`)? Also, are there multiple ALG arcade BIOS revisions, and how does the arcade boot sequence omit or alter the retail RSA disc check?

## Why it matters

`top-tdo/src/config.rs:18` currently hardcodes `ROM_LEN = 1_048_576` (1 MiB). Cold boot requires exact placement of the reset vector and `0x0000_0000..=0x02FF_FFFF` reset shadow, and clean-room rules forbid patching out retail RSA checks.

## What the references say

- **MAME `src/mame/misc/3do.cpp`** (`single-source (MAME)`, live web references) — defines the `alg3do` BIOS set containing `saot_rom2.bin` as the arcade parent firmware for `sht3do` and `orbatak`.
- **Secondary hash databases** (Spawn.link, Libretro/RetroBat docs, `single-source`) — report `saot_rom2.bin` / `3do_arcade_saot.bin` as 524,288 bytes (512 KiB, CRC32 `b832da9a`, SHA-1 `520d3d1b5897800af47f92efd2444a26b7a7dead`) booting unencrypted arcade media without consumer RSA verification.
- **TopEmu retail 3DO spec** (`crates/top-machine-tdo/src/board.rs:110-145`) — documents 1 MiB `ROM1` and optional 1 MiB `ROM2` bank-switched via CLIO `ADBIO` bit 2 on Green boards.

## How it could be settled

Verify the pinned MAME `alg3do` ROM definition and dump a real ALG 3DO PCB ROM socket (size, pinout, address lines wired to A19, and whether both `ROM1` and `ROM2` sockets are populated). Record boot reads across `0x0300_0000..=0x030F_FFFF` from reset.

## Current implementation choice

No driver yet. Retail `ROM_LEN` stays strict at 1 MiB until the arcade ROM mapping is confirmed.
