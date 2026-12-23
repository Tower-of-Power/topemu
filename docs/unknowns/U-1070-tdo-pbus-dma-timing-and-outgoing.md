---
system: tdo
component: "Control Port (PBUS) DMA"
question: "Is `PBCLK` strictly locked to `VICK` horizontal scan-line edges on Green/Preen/Anvil silicon, what accounts for the FZ-1 guide's `12.7 us` print erratum, what rate does `PBTEST` select, and how does silicon handle illegal mid-transfer/mid-tail rewrites? (Stage 2 implemented: `LOAD_CLOCKS = 12_500` / `500 us`, `BIT_CLOCKS = 200` / `8.0 us` from official 8 bits/scanline spec, 200 B `0xC4` uses `13.044 ms` to `INT1[0]` / `13.300 ms` to wire idle before RAM grant time, MSB-first outgoing shift.)"
impact: high
impact_note: "governs 200-byte NTSC field completion, polling latency, short-frame transitions, and outgoing pod commands"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1070 — PBUS DMA serial timing, `PBCLK` bit period, and outgoing buffer latency

- System — `tdo`
- Component — Control Port (PBUS) DMA
- Impact — **high** — governs 200-byte NTSC field completion, polling latency, short-frame transitions, and outgoing pod commands
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs` §§1–2), MADAM specification (`crates/top-madam/src/lib.rs` note 13), S-3DO-IO #448, M-3DO epic #422

## Question

What is the exact `PBCLK` waveform measured on shipping Green, Preen, and Anvil silicon — specifically whether `PBCLK` is strictly locked to `VICK` horizontal scan-line boundaries (lines 4–11 high, 12–19 low, 8 clocks/line aligned to `HSYNC`) vs arm-relative, why the Panasonic FZ-1 Technical Guide prints `~12.7 us` instead of the Opera specification's `~8 us` (8 bits/scanline), what rate `MSYSBits[12]` (`PBTEST`) produces, and what exact silicon behavior occurs on illegal mid-transfer descriptor rewrites, mid-tail re-arms during the 4-scanline window after `INT1_PLYINT`, or non-word-aligned `PBUS_LEN` writes?

## Why it matters

Portfolio OS always starts at `cpBufSize = cpDMASize = 200` bytes (`PBUS_LEN = 0xC4`, 50 words = 1,600 bits) for initial holdoff (`5` frames), pod login/logout debounce (`10` frames), and permanently on `DiscOS < 1.3` titles (*Who Shot Johnny Rock*). `ControlPortSetup` runs every VBlank (`INT_V1`, line 5–7, guarded by `(VCNT & 0xFF) <= 20`) and re-arms channel 8 without clearing `MCTL[15]` (`PLAYXEN`) first, relying on hardware completion to have cleared `PLAYXEN`, written `0xFFFF_FFFC` to `PBUS_LEN`, and fired CLIO `INT1[0]` (`INT1_PLYINT`) within the same 16.65 ms NTSC field. Using the FZ-1 guide's `12.7 us/bit` figure (`21.3 ms` for 50 words) starves `INT1_PLYINT`, leaves `frame_open` permanently open, prevents `Load` from re-running, and blocks all controller input (observed in *Road Rash (USA)*, `U-1079`).

## What the references say

- **Official Opera Hardware Specification** (1993-08-18 / 1993-11-16 footer, `official`) — §3.19 (pp. 96–98) and Errata DMA #2 & #6 (p. 120):
  - `PBCLK` is derived from video timing (`VICK`): held **high for 8 scan lines** (lines 4–11: `508.4 us` NTSC / `512.0 us` PAL) and **low for 8 scan lines** (lines 12–19: `508.4 us` NTSC / `512.0 us` PAL), totaling a **16-scanline (~1.0 ms) slow-clock framing window** with `Load` latching at the falling edge (start of scan line 12) and Beat 0 transferring the leading sludge word on scan line 19.
  - Serial shifting runs at **8 bits per horizontal scan line** (`1/8` scanline = **`7.944 us/bit`** / `125.87 kHz` NTSC; **`8.000 us/bit`** / `125.0 kHz` PAL; **4 scan lines per 32-bit word**, up to 60 words = 1,920 bits = 240 scan lines per field).
  - Both incoming (`PBDI`) and outgoing (`PBDO`) 32-bit words shift **MSB-first (bit 31 first, bit 0 last)** (§3.19 p. 97).
  - `INT1_PLYINT` fires on Beat `N - 1` (`PBUS_LEN` exhausting to `0xFFFF_FFFC`), **4 scan lines before** the final 32-bit outgoing word finishes shifting out; restarting during that 4-scanline window trashes those last 32 bits (Errata DMA #2), and rewriting active DMA descriptors while enabled is explicitly prohibited (Errata DMA #6).
- **Official Opera Hardware Addresses** (1993-10-20 / 1993-11-16 footer, `official`) — documents `MSYSBits[12]` (`PBTEST`, high-speed PBUS test mode, retail `0`) and `MCTL[15]` (`PLAYXEN`, pp. 8–10), DMA stack `0x0570..0x057C` (`0x057C` = DRAM refresh, p. 17), and CLIO `INT1[0]` (`PLYINT`, p. 25).
- **Panasonic FZ-1 Technical Guide §3-2 (pp. 3-6..3-7)** (`official`) — prints *"Fast clock rate is about 12.7 us and slow clock rate is about 1000 us"*, shifting pod outputs on falling `PBCLK` and sampling pod inputs on rising `PBCLK`. While `~1000 us` agrees with the 16-scanline slow-clock window (`1,017 us`), `12.7 us/bit` is an erratum/discrepancy that cannot complete a 200-byte (`0xC4`, 50-word) transfer inside either an NTSC (`16.65 ms`) or PAL (`20.0 ms`) field (`21.3 ms`).
- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `official (vendor source)`) — `src/app/oper/ControlPort.c:153-469`, `src/kernel/firq.c:71,262-280,370-385,489-535`, `src/input/EventBroker.c:243,490,640-760,1249-1285,1574-2160`, `src/input/ControlPadDriver.c:122-148`, `src/input/includes/poddriver.h:39`, `src/input/includes/event.h:183-193`:
  - `ControlPortSetup` runs on `INT_V1` (`DEFAULT_HLINT_LINE = 5`), guards `(VCNT & 0xFF) <= 20`, and calls `EnableControlPort()` (`PBUS_DST`, `PBUS_SRC`, `PBUS_LEN = cpDMASize - 4`, `*MCTL |= PLAYXEN`) without clearing `PLAYXEN` first.
  - `ControlPortDone` runs on `INT1_PLYINT` (`DiscOS >= 1.3`) or at the following VBlank (`DiscOS < 1.3`) and does not touch MADAM registers.
  - `EventBroker` runs `5` `bufferHoldoff` frames + `1` detection frame + `10` `POD_LoginLogoutDelay` debounce frames + `1` driver-load frame at full 200 B (`0xC4`) before shrinking `cpDMASize` to 20 B (`0x10`, 5 words) for a single standard pad (`DiscOS >= 1.3`).
  - `PackControlBits` packs Pod 1 at bit 0 of the final active 32-bit word progressing upward to bit 31 then backward toward word 0, matching MADAM's MSB-first outgoing shift so Pod 1's bits clock out last.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_madam.c:1054-1056,1431-1487`, `single-source (Opera)`) — completes PBUS DMA instantaneously on `MCTL.PLAYXEN` writes, writes `0xFFFF_FFFF` sludge, sets `PBUS_LEN = 0xFFFF_FFFC`, clears `PLAYXEN`, fires `INT1[0]`, and ignores outgoing data at `0x0578`.
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_madam.cpp:405-424,475-540`, `single-source (MAME)`) — paces words every 2 MADAM clocks on `0 -> 1` of `PLAYXEN`, aborts on `1 -> 0`, masks `0x0400..0x05FF` to `0x003F_FFFC`, and injects 3 stubbed words into `PBUS_SRC + 4..12`.

## How it could be settled

Capture `PBCLK`, `PBDO`, `PBDI`, `HSYNC`, and `VSYNC` on a logic analyzer on an FZ-1 (Green) and FZ-10 (Anvil) while running a probe that:
1. Measures the exact `PBCLK` high/low slow pulse and fast bit period (confirming 8 bits/scanline `VICK` alignment and resolving the FZ-1 guide's `12.7 us` print figure).
2. Varies `PBUS_LEN` from `0` to `236` (`0xEC`), polls `MCTL.PLAYXEN` and `VCNT` at `INT1_PLYINT`, and tests `MSYSBits[12]` (`PBTEST`).
3. Exercises mid-transfer `PLAYXEN` aborts, mid-transfer `0x0570`/`0x0574`/`0x0578` rewrites, mid-tail re-arms during the 4-scanline window after `INT1_PLYINT`, and non-word-aligned `PBUS_LEN` values.

Blocked until real 3DO hardware is available (D13).

## Implemented Stage 2 contract (behavior epoch 15)

1. **25 MHz pacing (`crates/top-machine-tdo/src/pbus.rs` §§1–2, `crates/top-madam/src/lib.rs` note 13):**
   - `LOAD_CLOCKS = 12_500` B-ticks (`500.0 us`, 8-line high `Load` pulse; latches around line 13–14 when armed at VBlank line 5–6, arming light guns before active video).
   - `BIT_CLOCKS = 200` B-ticks (`8.000 us/bit`, exact `125.0 kHz`, `6,400` B-ticks / `256.0 us` ≈ 4 scan lines per 32-bit word).
   - A full 200-byte (`PBUS_LEN = 0xC4`, 50-word) transfer commits Beat 49 (`PLAYXEN = 0`, `PBUS_LEN = 0xFFFF_FFFC`, `frame_open = false`, CLIO `INT1[0]` asserted) at `13.044 ms` and finishes shifting the 50th outgoing word at `13.300 ms` (~47 scan lines margin in a `16.652 ms` NTSC field; 60-word spec max finishes at `15.860 ms`; 1-pad 20-byte short frame fires `INT1[0]` at `1.524 ms`).
2. **Bit shift order:** Both incoming (`PBDI`) and outgoing (`PBDO`) 32-bit words shift **MSB-first (bit 31 first, bit 0 last)** so `PackControlBits` outgoing data (starting at bit 0 of the final active word) shifts out last and latches into Pod 1.
3. **Descriptor rewrites and `PLAYXEN`:** Clearing `MCTL[15]` or writing a negative `PBUS_LEN` cancels pending grants and closes `frame_open` for a fresh `Load`. Active-frame writes (`PLAYXEN == 1`, `PBUS_LEN >= 0`, `frame_open == true`) update aligned registers without forcing a mid-frame `Load`; re-arming during the 4-scanline tail waits for the trailing word to finish before issuing a fresh `Load`.

The live ARM regression arms on line 6 for three consecutive fields and
checks the 50 DMA commits and the final wire edge. It measures the serial
budget separately from the grant time. Every field finishes before wrap,
and the second receive word follows the neutral, held and released pad
inputs at successive Load edges. Tests also cover cancellation, descriptor
rewrites, the outgoing tail, and commands across mixed pod widths. The
logic-analyzer questions above remain open.
