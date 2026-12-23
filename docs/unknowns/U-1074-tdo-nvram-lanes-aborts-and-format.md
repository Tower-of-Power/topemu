---
system: tdo
component: "Battery-backed SRAM (NVRAM)"
question: "What happens on 8-bit `LDRB`/`STRB` to NVRAM byte lanes `0..2` vs `3` (`ABT_BITE`), what are Slow Bus wait/abort rules (`ABT_ROMF`), and what factory format bytes do each BIOS write?"
impact: medium
impact_note: "affects bare-metal NVRAM probes, Slow Bus timing, and virgin SRAM handling"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1074 — NVRAM Slow Bus byte-lane accesses, aborts, wait states, and factory format bytes

- System — `tdo`
- Component — Battery-backed SRAM (NVRAM)
- Impact — **medium** — affects bare-metal/homebrew NVRAM access, Slow Bus contention timing, and unformatted-SRAM tests
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, M-3DO epic #422

## Question

On real MADAM/Anvil silicon, what occurs when the ARM60 executes 8-bit `LDRB`/`STRB` accesses to NVRAM (`0x0314_0000..0x0317_FFFF`) on byte lanes `0..2` versus lane `3` (does MADAM assert `ABT_BITE`, ignore writes, or read zero/open-bus), what are the exact Slow Bus wait-state counts and `ABT_ROMF` abort conditions during concurrent DMA, and what exact commentary/padding bytes do retail Panasonic, GoldStar, and Sanyo BIOSes write when formatting virgin SRAM?

## Why it matters

Portfolio OS accesses NVRAM exclusively via 32-bit word loads/stores wrapped in an `ABT_ROMF` Data Abort retry handler (`ramdevice.c`), but homebrew or diagnostics may issue byte loads/stores or test unformatted SRAM detection.

## What the references say

- **Panasonic FZ-1 Technical Guide §3-1-4 (p. 3-3)** (`official`) — specifies `0x0314_0000..0x0317_FFFF`, lower byte (bits `7:0`) meaningful per 32-bit word, writes to upper 24 bits ignored, reads from upper 24 bits return `0`.
- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/app/oper/ramdevice.c:366-408,476-508`, `src/filesystem/format.c:115-165`, `official (vendor source)`) — performs 32-bit word accesses at stride 4 with `ABT_ROMF` retry, and `format.c` writes commentary `"formatted discdata"`.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:2061,2118,2147,2185`, `libopera/opera_nvram.c:42-81`, `single-source (Opera)`) — allows word accesses and byte accesses at `addr & 3 == 3`, returns `0xBADACCE5` for byte reads at lanes `0..2`, never raises `ABT_BITE` or `ABT_ROMF`, and pre-formats empty NVRAM with `"opera formatted"`.
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:161,573`, `single-source (MAME)`) — maps `0x0314_0000..0x0315_FFFF` mirrored by `0x20000` with `.umask32(0x000000ff)` and defaults unbacked NVRAM to `0xFF`.

## How it could be settled

Run a privileged ARM60 probe on an FZ-1 and FZ-10 executing `LDR`/`STR` and `LDRB`/`STRB` across all four byte lanes of `0x0314_0000` while logging `MADAM.Abortbits` (`0x0330_0020`) and cycle counts, and dump SRAM immediately after each retail BIOS's built-in format routine. Blocked until real 3DO hardware is available (D13).

## Current implementation choice

Follow `crates/top-machine-tdo/src/pbus.rs` §9: decode `0x0314_0000..0x0317_FFFF` at 4-byte stride with bits `7:0` active and upper 24 bits zero on 32-bit reads, map big-endian byte lane 3 (`addr & 3 == 3`), and initialize fresh NVRAM images with a valid empty LinkedMem volume (matching Opera).
