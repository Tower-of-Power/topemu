---
system: tdo
component: "XBUS `ExpCtl` / DIPIR / MEI boot"
question: "What are the exact sub-beat `ARMCTL`/`ARMCTLRQ` grant latency, Green `SetExpCtl` bit-7 writability, and FZ-1 cold-boot `MDAFF`/DIPIR/`0x8D` handoff? (Stage 2 contracts implemented. The CD2 smoke passes and *Road Rash* reaches the title and scrolling credits.)"
impact: high
impact_note: "hardware confirmation open. [U-1039](U-1039-madam-sport.md) resolves the former SPORT abort."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1078 — Stock FZ-1 BIOS / Portfolio XBUS `ExpCtl` arbitration, DIPIR handoff, and MEI cold-boot contracts

- **System** — `tdo`
- **Impact** — the Stage 2 contracts unblock the stock FZ-1 CD2 data-read smoke and the *Road Rash* handoff. The U-1039 Stage 2 SPORT fix also advances boot through the opening movie to the title. [U-1079] records the epoch 15 Milestone D pass after the PBUS timing fix.
- **Source keys and contract** — CLIO specification (`crates/top-clio/src/lib.rs` §4 notes 12–15), CD drive specification (`crates/top-machine-tdo/src/drive.rs` notes 1, 2, 3, 5, 9), board specification (`crates/top-machine-tdo/src/board.rs` notes 4, 8), Epic #422 / Issue #715

## Question

What are the exact sub-beat `X25M`-tick grant latency of `ExpCtl.ARMCTL` (`b7`) / `ARMCTLRQ` (`b6`) after `WR_SEL` (`0x0500..=0x053F`) during active XBUS DMA, the exact `SetExpCtl` (`0x0400`) bit-7 writability on Green silicon, and the exact hardware cold-boot `MDAFF` / `DIPIR1` / `0x8D` session-info handoff on stock Panasonic FZ-1 USA BIOS (SHA-1 `34bf189111295f74d7b7dfc1f304d98b8d36325a`) booting *Road Rash* (normalized OperaFS SHA-256 `17dc1b9e05d6fc454b5581c318901a1b7f0ce898b680d59f5c782f9645468df7`)?

## Why it matters

After the `U-1001` cold-boot POST specs (`#1559`) unblocked Milestone A (stock FZ-1 logo display with `MSYSBits = 0x29` and VDL at `0x002F_1000`), Milestones C (CD2 data disc) and D (*Road Rash*) stalled with the drive `Ready` at frame 150 (`ARM PC` looping in `0x0002_19A4..=0x0002_19B0`, repeatedly reading CLIO `SetExpCtl` `0x0340_0400` and observing `0x0000_0040`: `ARMCTLRQ = 1`, `ARMCTL = 0`, `DMAACT = 0`). Auditing the full cold-boot XBUS -> DIPIR -> MEI CD-ROM -> Portfolio path also uncovered several downstream blockers (`MDAFF` absent at power-on, `0x8D` hardcoding the multisession Trojan flag `0x80`, inverted `WR_POL` bit 3 local reset, `DIPIR1`/`DIPIR2` stale `OLDDPR` retention, and `POLL` bit 6 mislabelled as attention instead of write-chunk valid).

## What the references say

- **Official hardware manuals:** *Opera Hardware Addresses* (1993-10-20 / 1993-11-16, pp. 30–31, `official`) defines `SetExpCtl`/`ClrExpCtl` (`0x0400`/`0x0404`): bit 15 `EXPRST` is level-latched ("Bus is reset when this bit is high. Set on, Clr off"), bit 14 `DMARST` pulses reset/flush and reads high when `EXPRST` is high, bit 11 `DMAON` enables DMA, bit 10 `DMAACT` reads high while `DMAON` or a DMA cycle is running, bit 9 `DMAWR` selects direction, bit 7 `ARMCTL` indicates CPU ownership (`R/Clr`), and bit 6 `ARMCTLRQ` (`R`) sets on `WR_SEL` and clears when `ARMCTL` is granted. *Opera Hardware Specification* (§3.22.1 p. 103, §3.22.4 pp. 106–107, `official`) mandates that attached devices latch `MDAFF` (`POLL` bit 7) on release from power-on reset, XBUS `RESET-`, or `WR_POL` bit 3 local reset, and defines `POLL` bit 6 as write-chunk valid.
- **Portfolio vendor source (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `official (vendor source)`):**
  - `src/app/oper/xbusdevice.c:201-213,330-349,1457` (`expansionInit` -> `StartDma(0)` clears `ARMCTL` while idle; `GrabXBus` writes `WR_SEL` and calls `WaitXBus()` spinning on `SetExpCtl & XB_CPUHASXBUS`).
  - `src/app/oper/xbusdevice.c:559-572,610-622,887-899,1015,1032-1036` (`DMAXferIn`/`DMAXferOut` write `SetExpCtl = DMARST [| DMAISOUT]`, clear `ARMCTL`, set `DMAON`, enable `DMAREQEN[20]`; `cExpInt` preempts active DMA via `SelectXBus(XBUS_EXTERNAL|15)` + `WaitXBus()` (`887-899`) and hands the bus back via `ReleaseXBus` (`330-339`, `1015`); `cExpDmaInt` clears `DMAREQEN[20]` and `DMAON` (`1032-1033`)).
  - `src/app/oper/xbusdevice.c:433-434,1752-1755` (`myAbortIO` writes `SetExpCtl = DMARST | ARMCTL`, `ClrExpCtl = DMAON`; `ResetXBus` holds `EXPRST` high then clears it via `ClrExpCtl`).
  - `src/app/oper/xbusdevice.c:280-310` (`GrabXBus` requires `POLL & XBUS_POLL_MEDIA_ACCESS` to acknowledge `MDAFF`, latch `DIPIR1`, and trigger `SoftReset()` into ROM DIPIR).
  - `src/app/oper/CDROMDriver.c:678-685` (accepts MEI `0x0010`/`0x0001` directly and selects CR-563 separately by revision `0x3633`).
  - `src/dipir/cdromdipir.c:400-406,585-590` (`MultiSession()` invokes `0x8D` and rejects any disc with `statbuff[1] & 0x80` as a multisession Trojan).
  - `src/dipir/cdipir.c:1910,1980-1983` (tests `dipir1 == 0 && dipir2 == 0` for Uncle DIPIR, and pulses `WR_POL = XBUS_POLL_RESET` then `0` on DIPIR abort recovery).
- **Pinned Opera (`ad9d717a44076282f059830ddf52f716bbd844d2`) and MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`):**
  - Both initialize `ARMCTL = 1` (`opera_clio.c:961`, `3do_clio.cpp:94`), clear `DMAREQEN[20]` and restore `ARMCTL = 1` / raise `DEXINT` (Opera clears `DMAREQEN[20]` synchronously at handler start before its copy loops at `opera_clio.c:402` and restores `ARMCTL` / raises `DEXINT` at `423,443,447`; MAME at `3do_madam.cpp:576-578`, `3do_clio.cpp:225-240`), clear non-active `DIPIR1`/`DIPIR2` latches to `0` on `SOFTRES | CLRDIP` (`opera_clio.c:971-1003`, `3do_clio.cpp:315-316`), return `0x00` in byte 1 of `0x8D` for single-session discs (`opera_cdrom.c:1715-1716,4010`, `cr560b.cpp:985`), and return `ManuRevNum = 0x0000` on `0x83` (`opera_cdrom.c:98,136`, `cr560b.cpp:776-777`).
  - Opera sets `poll = POLRE` (`0x80`) unconditionally at init/reset, models `WR_POL` bit 3 local reset (`opera_cdrom.c:2685,2736-2753,4309-4355`), preserves CD-DA transfers only for `0x09` page 3 (`opera_cdrom.c:898-906,3411-3425`), and pairs poll bit 6 (`0x40`) with interrupt-enable bit 2 (`0x04`) in its FIQ predicate (`opera_cdrom.h:104,108`, `opera_cdrom.c:57,4303-4306`). MAME pulses media-change at reset only when a disc is present (`cr560b.cpp:151-155`) and masks `SetExpCtl`/`ClrExpCtl` with `0xCA80` (latching `DMARST`, `3do_clio.cpp:571-574`).

## How it could be settled

Blocked on real hardware. Capture `SetExpCtl` readback across `WR_SEL` during an active XBUS DMA beat, `SetExpCtl` bit-7 direct writes on Green silicon, and exact cold-boot `POLL`/`DIPIR1` transitions on an unmodified FZ-1 board using a logic analyzer.

## Current implementation choice

Settled Stage 2 contracts are recorded in `crates/top-clio/src/lib.rs` §4 notes 12–15, `crates/top-machine-tdo/src/drive.rs` notes 1, 2, 3, 5, 9, and `crates/top-machine-tdo/src/board.rs` notes 4, 8:
1. `WR_SEL` grants `ARMCTL = 1` and clears `ARMCTLRQ = 0` immediately at the atomic beat boundary (whether DMA is idle or active), pausing any armed XBUS DMA cleanly without disarming or losing descriptor/`XFRCNT` progress until `ClrExpCtl` clears `ARMCTL = 0`.
2. `SetExpCtl` bit 7 sets `ARMCTL = 1` / clears `ARMCTLRQ = 0`; `EXPRST` (bit 15) is level-latched (latching drive `MDAFF = 1` on `1 -> 0` release); `DMARST` (bit 14) pulses DMA flush while preserving `DMAWR` and reads back `EXPRST`; `DMAACT` (bit 10) is read-only and reads `1` whenever `DMAON == 1` or a DMA cycle is running (clearing once `DMAON == 0` and no cycle is active, held `0` during `EXPRST`/reset); DMA beats execute only when `ARMCTL == 0 && EXPRST == 0 && DMAON == 1 && DMAREQEN[20] == 1 && dipir_allows_dma`.
3. `SOFTRES | CLRDIP` shifts `DPR == 1` latches to `0x4000 | dev`, clears `DPR == 0` latches to `0x0000` (erasing stale `OLDDPR`), and per official §3.22.1 resets CLIO's XBUS host registers including `DMAREQEN[20] = 0`.
4. MEI drive latches `MDAFF = 1` at power-on and on `EXPRST`/`WR_POL` bit 3 release regardless of disc presence, implements level-held `WR_POL` bit 3 local reset without clearing `MDAFF`, keeps `POLL` bit 6 (`XBUS_POLL_WRIT_VALID`) at `0`, returns `[0x8D, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, S]` for single-session discs, uses `ManuRevNum = 0x0000` on `0x83` with status bit 3 clear, and cancels active transfers on `0x09` Mode Set except page 3 during CD-DA.

## Historical SPORT abort after the Electronic Arts splash

The stock BIOS and *Road Rash* images identified above advanced through DIPIR and displayed the Electronic Arts splash. The first disc-head advance was visible at the end of field 78 (tick `344323980000`). At the end of field 900, the splash rendered with `VID2=4aa74bee0feaf83b` and the drive was reading disc frame 191333. The 300-field boot smoke matched uninterrupted, split, and File-restored execution. This is a TopEmu trace on the stock NTSC `264600000000` Hz timebase.

The first SPORT fault in a neutral-pad replay from field 900 was a privileged longword write of `0x0000_0000` to `0x0320_2000` (function 1, set 0, page 0) from ARM instruction PC `0x0002_3820`. The write strobe fell at tick `4141111832424` (15.650460 s), on zero-based field 938, raster 23, dot 392.

| Exclusive cut | ARM pipeline PC | CPSR | MADAM `ABORT` (`0x0330_0020`) |
|---|---|---|---|
| `t-1` | `0x0002_382c` | `0x6000_0093` | `0x0000` |
| `t` | `0x0002_382c` | `0x6000_0093` | `0x0000` |
| `t+1` | `0x0000_0010` | `0x6000_0097` | `0x0100` (`SPORT_SERIAL`) |

Across those cuts `MCTL=0xffef_ffff`, `MSYSBits=0x29`, and the VDL head was `0x002f_de80`. CLIO reported serial clocks active. Firmware subsequently wrote `0x0b` to `WDOG` from PC `0x0001_95f0` and asserted `EXPRST` via a write of `0x8000` to `0x0340_0400` from PC `0x0001_95f8` at tick `4141526502960`. `ExpCtl` read `0xc080` until the watchdog reset vector entry at tick `4975049505048`. Afterward, ARM repeatedly read zero from `VCNT` at `0x0340_0034` around PC `0x0000_1944..=0x0000_194c`. Play/Pause and A inputs after the splash left the run in that loop through field 2100 (tick `9265854998400`). NVRAM remained unchanged.

## U-1039 Stage 2 verification

[U-1039] settles the per-function SPORT gate and watchdog preservation
contract. With behavior epoch 14, the write from PC `0x0002_3820` to
`0x0320_2000` still strobes at tick `4141111832424` (field 938, line 23, dot
392). Active serial clocks are visible at all three exclusive cuts from
`t-1` through `t+1`. The bus reports `CycleStatus::Ok`, the ARM pipeline PC
stays at `0x0002_382c` with `CPSR=0x6000_0093`, and `ABORT`, `PRIV`,
`BADBITS`, and `CSTATBITS` stay clear.

The Electronic Arts splash still produces `VID2=4aa74bee0feaf83b` after
900 fields. After 960 fields the opening movie produces `VID2=f70133f9ac81a60a`
and `AUD1=5e455d139b6d2c02` with 799 non-silent samples. The stock 300-field
boot checkpoint retains uninterrupted, split, and File-restored parity
(`File=d3774eccd9b31396`).

The title and credits follow the opening movie. [U-1079] records the epoch 14
channel 8 DMA rearm trace and the epoch 15 Milestone D pass through the
menus into a pad-controlled race.

[U-1039]: U-1039-madam-sport.md
[U-1079]: U-1079-tdo-roadrash-pbus-rearm.md
