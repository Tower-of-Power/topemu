<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — topsound MD Z80 driver contract

- Status: M14-0 skeleton. M14-2 establishes the cycle-counted schedule.
  M14-10 qualifies the standalone ROM; M14-11 qualifies the homebrew host contract.
- Authority: [ADR-0018 D8](../../adr/0018-music-editor.md#d8--measure-the-driver-schedule-first)

## Scheduled player

Use a project-authored Z80 player in `firmware/md-sound/`, with pinned GNU
Z80 binutils in `build.sh` and SHA-256 checked by `build.rs`. Keep source
and digests for fixture ROMs in Git. Build products contain the generated
ROMs. Follow the [embedded-runtime licence](../../adr/0018-music-editor.md#d7--embedded-runtime-licence).

V1 plays an uncompressed stream of per-tick writes generated from the
EventLog. One musical tick is one VBlank. Track interrupt entry and
missed-pulse exposure in the worst-case service path. The compiler
arranges writes, including generated DAC traffic, within this schedule.
Budget the following in a cycle-counted fixture on NTSC and PAL, with
and without DAC and with samples crossing a bank boundary.

| Budget item | M14-2 result needed |
|---|---|
| 8 KiB local Z80 RAM | Code, stack and staging allocations and high-water marks. |
| 32 KiB bank window | Fetch cost, refill and bank-change cost, and bytes per tick and per minute. |
| 68k DMA and BUSREQ | Maximum supported stall and time window for each, including combined load. |
| YM address and data | Minimum scheduled address→data, data→next address and repeated-data spacing in MCLK. Include re-selection after DAC or FM service. |
| DAC service | Achievable byte rate, worst-case service gap and per-write jitter under contention. |
| NTSC and PAL VBlank | IRQ latency, marker alignment, usable tick capacity and end-of-tick margin for each clock. |

All schedule numbers are pending M14-2 measurement. The memory sizes
describe the platform. They do not specify usable staging or fetch
capacity. The board interface and its confidence levels are documented
in [MD Z80, §§12–15](../md/z80.md). Timing gaps are tracked in
[U-0920](../../unknowns/U-0920-topsound-dac-jitter.md) and
[U-0921](../../unknowns/U-0921-topsound-z80-ym-spacing.md).

## MD homebrew package

Ship the driver binary, song blob, a C header and an assembly include.
The driver reserves the Z80 and YM/PSG access while active. The host
installs the driver and song data, supplies VBlank service and stays
within documented 68k DMA and BUSREQ occupancy limits. M14-2 supplies
the measured limits. M14-11 specifies the package ABI and verifies a
host that stays within them.

## Boot and delivery matrix

| Target | Delivery and qualification |
|---|---|
| MD / Genesis, M14-10 | Standalone cart with authored vectors, cartridge header, checksum and startup. When the hardware version nibble requires TMSS, perform the aligned unlock before touching the VDP. Verify boot and L2 with the headless ROM. [MD TMSS interface](../md/bus.md#io-width-version-and-tmss) |
| MD, M14-11 | Homebrew package under the preceding host contract. |
| SMS / GG / SG-1000, M14-12 | Native Z80 ROM with a TMR SEGA header where required by the exported target's BIOS. |
| Mega CD, M14-13 | Mode 1 cart boots its authored sub-CPU program and plays RF5C164 PCM. Mode 2 disc export is excluded because it would require Sega security bytes. [Sega CD technical bulletin](https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf#page=73) |
| 32X, M14-13 | Homebrew package. Standalone stock-cart boot depends on [U-0052](../../unknowns/U-0052-x32-cartridge-header-mars-check.md). |
| Neo Geo CD, M14-14 | Package with a Z80 player and a 68k loader for program and PCM RAM. Standalone disc acceptance is tracked in [U-0922](../../unknowns/U-0922-ngcd-music-disc-boot.md). |

## L2 acceptance

Use authored tone and DAC fixtures. Mark the song epoch and tick
boundaries and capture YM and PSG strobes at their effect edges in
headless `top-core`. Match their times relative to the song epoch in
half-open tick intervals. Account explicitly for initialization and
clock-maintenance writes. Fail if a strobe is missing, extra, out of order or outside its measured
per-write jitter budget. Replay the captured timed trace
through SoundRig for a separate PCM differential with the same initial
state and phase. A real-hardware claim requires named-board evidence.
