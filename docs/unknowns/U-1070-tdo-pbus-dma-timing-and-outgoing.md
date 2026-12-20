<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1070 — PBUS DMA serial timing, `PBCLK` bit period, and outgoing buffer latency

- System — `tdo`
- Component — Control Port (PBUS) DMA
- Impact — **high** — governs polling latency, short-frame transfers, and outgoing pod commands
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-core/src/tdo/pbus.rs`), S-3DO-IO #448, M-3DO epic #422

## Question

What is the exact `PBCLK` waveform (slow Load pulse duration and fast shift period) produced by MADAM on shipping Green, Preen, and Anvil silicon, how does a full 200-byte transfer fit within a single 16.67 ms NTSC field, when does `MCTL.PLAYXEN` clear relative to `INT1_PLYINT`, and what happens on mid-transfer abort or non-word-aligned `PBUS_LEN` values?

## Why it matters

Portfolio OS enables short Control Port DMA frames (`cpDMASize <= 200`) specifically to lower input latency, relies on `INT1_PLYINT` to complete reads on OS >= 1.3 while holding reads until the next VBlank on OS < 1.3 (*Who Shot Johnny Rock*), and ships reverse-packed outgoing commands (headphone audio switch, light-gun LEDs, 3D-glasses flip-bits, splitter configuration) through `0x0330_0578`.

## What the references say

- **Panasonic FZ-1 Technical Guide §3-2 (pp. 3-6..3-7)** (`official`) — states a ~1000 us slow Load high pulse and a ~12.7 us fast clock rate, shifting output on falling `PBCLK` and sampling input on rising `PBCLK`. At 12.7 us per bit, a full 200-byte (1600-bit) transfer would require ~21.3 ms, exceeding one 16.67 ms NTSC field.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_madam.c:1431-1487`, `single-source (Opera)`) — completes the entire PBUS DMA instantaneously when `MCTL.PLAYXEN` is written, ignores outgoing data at `0x0330_0578`, sets `PBUS_LEN` to `0xFFFF_FFFC`, clears `PLAYXEN`, and immediately raises `INT1` bit 0.
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_madam.cpp:477-527`, `single-source (MAME)`) — advances one 32-bit word every 2 MADAM clocks (~160 ns/word) and overwrites `PBUS_SRC + 4..12` with stubbed inputs rather than shifting an outgoing buffer.
- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/app/oper/ControlPort.c:170-290`, `src/input/EventBroker.c:1255-1285,2100-2156`, `official (vendor source)`) — writes `PBUS_DST`, `PBUS_SRC`, `PBUS_LEN = cpDMASize - 4` during VBlank (`(VCNT & 0xFF) <= 20`), expects a 4-byte leading sludge word, and packs outgoing bits from the tail of the active transfer window backward.

## How it could be settled

Capture `PBCLK`, `PBDO`, `PBDI`, and VSync on a logic analyser on an FZ-1 (Green) and FZ-10 (Anvil) while running a probe that varies `PBUS_LEN` from 4 to 196 bytes, polls `MCTL.PLAYXEN` and `VCNT` at `INT1_PLYINT`, and aborts `PLAYXEN` mid-transfer. Blocked until real 3DO hardware is available (D13).

## Current implementation choice

Baseline follows Opera (`crates/top-core/src/tdo/pbus.rs` §2): complete DMA with a 4-byte `0xFFFF_FFFF` leading sludge word, copy padded PBUS packets, fill trailing words with `0xFFFF_FFFF`, write `0xFFFF_FFFC` to `0x0330_0574`, clear `MCTL.PLAYXEN`, and assert CLIO `INT1` bit 0. Decode outgoing bits from `0x0330_0578` when implementing audio passthrough, LEDs, or splitters.
