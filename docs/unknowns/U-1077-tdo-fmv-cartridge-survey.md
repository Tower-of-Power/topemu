---
system: tdo
component: "FMV Cartridge (Woody / MPEG-1)"
question: "What are the empty-slot `ABT_CLIOT` timeout, `FMVID` values across Panasonic/GoldStar variants, Woody `LFSRREG` ROM-read behavior, and CL450/AV110 DMA FIFO thresholds?"
impact: low
impact_note: "post-demo scope (#903); absent-slot probe behavior matters at boot"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1077 — FMV cartridge (Woody/CL450/AV110/L64111) absent-slot timeout, variant IDs, and DMA thresholds

- System — `tdo`
- Component — FMV Cartridge (Woody / MPEG-1 expansion, post-demo #903)
- Impact — **low** (post-demo scope #903; absent-slot probe behavior matters at boot)
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, X-3DO-FMV #903, M-3DO epic #422

## Question

What is the exact CLIO `ABT_CLIOT` bus-timeout duration when software probes `0x0340_C000` with no FMV cartridge inserted; what exact `FMVID` (`0x0340_C000`) values are returned by Panasonic `FZ-FV1`, `FZ-FV10`, GoldStar Digital Video Module (`GPA-511M`), and Panasonic `N-1005` Robo units; how does Woody's `LFSRREG` (`0x0340_C02C`) interact with indirect ROM reads (`0x0340_C00C`); and what are the exact FIFO handshaking thresholds between Woody, the C-Cube CL450, and the TI TMS320AV110 / LSI L64111?

## Why it matters

During boot, Portfolio OS probes `0x0340_C000` under a Data Abort trap expecting `ABT_CLIOT` when no FMV cartridge is attached (or a valid Woody ID with `UNC_NOROM` clear when a cartridge ROM is present). Full MPEG-1 cartridge emulation is deferred to post-demo milestone #903, which will require a dedicated deep-dive specification.

## What the references say

- **Panasonic FZ-1 Technical Guide §4-5 (pp. 4-11..4-12)** (`official`) — documents the 68-pin FMV connector signals (`D[31:0]`, `A[5:2]`, `A14`, `A15`, `CLC[2:0]`, `CREADY-`, `UNCINT-`, `X25M`, and the four `UNCREQ/ACK` + `EXTREQ/ACK` DMA pairs).
- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/app/oper/ramdevice.c:242-270`, `src/drivers/fmv/Woody.h:37-185`, `Woody.c:55-285`, `CL450.h`, `AV110.h`, `FMVDriver.c`, `FMVVideoDriver.c`, `FMVAudioDriver.c`, `official (vendor source)`) — documents the Woody register set at `0x0340_C000..0x0340_C038`, `FMVID` fields (`0x03xx_xxxx`, bit 0 vendor `0=LSI / 1=TI`), `LFSRREG` write during `FMVReadROM`, and the four MADAM DMA channels (`0x04D0`, `0x04E0`, `0x0550`, `0x0560`).
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:167,345`, `src/mame/misc/3do_m.cpp:217-229`, `single-source (MAME)`) — stubs `0x0340_C000..0x0340_C00F` returning `0x0380_0000` (`UNC_NOROM` set) and `0` on ROM reads instead of aborting.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`) — leaves `0x0340_C000..0x0340_FFFF` unmapped.

## How it could be settled

Capture `CREADY-` and Data Abort timing on a bare FZ-1/FZ-10 probing `0x0340_C000`, then probe an attached `FZ-FV1` / `FZ-FV10` / GoldStar DVM to record exact `FMVID`, ROM readback with/without `LFSRREG`, and CL450/AV110 DMA burst traces. Blocked until real 3DO hardware and an FMV cartridge are available (D13, post-demo #903).

## Current implementation choice

For the demo milestone (no FMV cartridge attached), raise `ABT_CLIOT` (or follow Opera's unmapped behavior per S-3DO-SYS #433) on `0x0340_C000..0x0340_FFFF` reads so Portfolio OS cleanly detects an absent cartridge. Full Woody/CL450/AV110 emulation belongs to #903.
