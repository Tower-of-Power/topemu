<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin: clock tree and video dot clocks (R-CLK)

- **Date:** 2026-12-25
- **Issue:** #2839 (`R-CLK`), paired with #2820 (`R-DOCS`)
- **Scope:** Exact rational frequencies for the Pippin board clocks, the
  `Athens Prime` (`343S1191`) pixel-clock generator, and the monitor, NTSC, and
  PAL video timings. Documents only; `crates/top-pippin/src/model.rs` is not
  changed by this note.
- **Time grid:** `DomainId::Pippin = 26` runs at **9,702,000,000 ticks/s**
  ([ADR-0058 §2](../../adr/0058-pippin-family.md),
  `crates/top-time/src/pippin.rs`).

## Confidence levels

Following [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and the
[research note](README.md):

- `official` — manufacturer manual, datasheet, or standard.
- `secondary` — encyclopedia, blog, wiki, or archived developer-note summary
  read in this session (not the original PDF).
- `reference` — emulator source listed in the baseline table (MAME `43299ee9`,
  DingusPPC `82aa59be`, ClassicMac `980eb68d`).
- `unknown` — no primary source settles the value; tracked under
  `docs/unknowns/`.

## 1. Board clock tree

Every rate is given as an exact rational in hertz and as exact ticks per edge
on the `9,702,000,000 Hz` grid (`9,702,000,000 / f`).

| Clock | Exact rate (Hz) | Relation / derivation | Ticks per edge | Confidence | Citation / Unknown |
|---|---|---|---|---|---|
| PowerPC 603 core (`CLK`) | `66,000,000` | Nominal rating; exact crystal not photographed | `147` | `secondary` | `[R1]`, `[R13]` part 5 (`clock-frequency`), `[R14]`; **U-5020** |
| Processor memory bus (`SYSCLK`) | `66,000,000` (1:1) **or** `33,000,000` (2:1) | Implied 66 MHz (1:1) by `timebase = 16.5 MHz` (`TB = SYSCLK / 4`); 33 MHz (2:1) also plausible | `147` (1:1) / `294` (2:1) | `unknown` | `[R2]` p. 2-6 (`TB = SYSCLK / 4`), `[R13]` part 5; **U-5020** |
| Time base & decrementer | `16,500,000` | `SYSCLK / 4` (with `SYSCLK = 66 MHz`) | `588` | `secondary` (value), `official` (divider) | `[R2]` p. 2-6, `[R13]` part 5 (`timebase-frequency`), `[R7]` `machinepippin.cpp:77`; **U-5020** |
| PCI expansion bus | `100,000,000 / 3` (reported `33,333,333`) | Standard PCI 33 MHz class; firmware reports `33,333,333` | `14,553 / 50` (291.06) | `secondary` | `[R13]` part 5, `[R16]` (PCI Local Bus 2.0/2.1, 33 MHz); **U-5020** |
| Host sample grid | `48,000` | TopEmu output rate (not a board crystal) | `202,125` | — | [ADR-0058 §2](../../adr/0058-pippin-family.md) |
| AWACS crystal (candidate) | `45,158,400` | `2 × 22,579,200` (`1,024 × 44,100`) | `6,875 / 32` | `secondary` | Grand Central / Power Mac audio lineage `[R18]`; **U-5050** |
| AWACS master clock (`MCLK`) | `22,579,200` | `512 × 44,100` | `6,875 / 16` | `reference` | `crates/top-awacs/src/lib.rs` (`CLOCK_HZ`), Linux `sound/ppc/awacs.c`, MAME `awacs_macrisc.cpp`; **U-5050** |
| CD-ROM drive internal clock | `16,934,400` | `384 × 44,100` | `6,875 / 12` | `reference` | `crates/top-scsi-cdrom/src/lib.rs:119` |
| CD audio sample / 1× sector / 4× sector | `44,100` / `75` / `300` | Red Book / Yellow Book CD-ROM standards | `220,000` / `129,360,000` / `32,340,000` | `official` | Red Book, Yellow Book (ISO/IEC 10149), `[R1]` (4× drive) |
| Mac legacy clock (`C16M` × 2) | `31,334,400` | `2 × 15,667,200`; candidate Athens Prime pass-through | `336,875 / 1,088` | `reference` (use on Pippin `unknown`) | MAME `athensprime.cpp` `[R8]`, Mac logic-board standard `[R18]`; **U-5040** |
| Mac legacy clock (`C16M`) | `15,667,200` | `31,334,400 / 2` | `336,875 / 544` | `secondary` | Mac logic-board standard `[R18]` |
| VIA1 timer (`E` / phase-2) | `783,360` | `15,667,200 / 20` = `31,334,400 / 40` | `1,684,375 / 136` | `secondary` (Mac lineage) | `crates/top-time/src/pippin.rs:39`, classic Mac VIA clock `[R18]`; **U-5028** |
| Cuda RTC crystal (watch) | `32,768` | Standard MC68HC05/RTC crystal (`Y1` on Mac boards) | `296,081 + 17/32` (`9,702,000,000 / 32,768`) | `secondary` | Mac Cuda/Egret lineage `[R19]` |
| Cuda MCU clock | `2,097,152` | `64 × 32,768` (`2^21`) | `75,796,875 / 16,384` | `reference` | `crates/top-cuda/src/lib.rs:19,150` |
| MESH SCSI controller | `50,000,000` | Chip clock | `4,851 / 25` (194.04) | `reference` | `crates/top-mesh/src/lib.rs:124`, `crates/top-time/src/pippin.rs:42` |
| SCC (`ESCC`) `RTxC` | `3,686,400` | Standard serial baud crystal (`29,491,200 / 8`) | `336,875 / 128` | `reference` | `crates/top-machine-pippin/src/serial.rs:39`, MAME `heathrow.cpp`; **U-5032** |
| SCC (`ESCC`) `PCLK` | `3,672,000` | Classic Apple `C3.7M` (`14,688,000 / 4`); `RTxC / PCLK = 256 / 255` | `134,750 / 51` | `reference` | `crates/top-machine-pippin/src/serial.rs:44`, MAME `heathrow.cpp` comment; **U-5032** |
| Athens Prime reference crystal | `20,000,000` | Programmable PLL reference (I2C address `0x29`) | `4,851 / 10` (485.1) | `reference` (`unknown` on PCB) | `crates/top-pippin/src/clock.rs:47`, `[R7]` `taos.cpp:41`, `[R8]` `athensprime.cpp`; **U-5020**, **U-5040** |

### Note on the CPU-to-bus ratio (`U-5020`)

The MPC603/603e supports selectable `PLL_CFG` core-to-bus ratios including
`1:1`, `2:1`, `3:1`, and `4:1` (`[R2]`, MPC603e User's Manual / datasheet), and
steps both the 64-bit time base and the 32-bit decrementer once every **four**
bus clock cycles (`[R2]` p. 2-6).

The Open Firmware device tree printed from a Pippin console (`[R13]` part 5)
reports:

- Processor `clock-frequency`: `66,000,000` Hz
- `timebase-frequency`: `16,500,000` Hz
- Expansion bus (PCI) frequency: `33,333,333` Hz

`16,500,000 × 4 = 66,000,000 Hz`, which implies a `1:1` core-to-memory-bus
ratio, while `33,333,333 Hz` is clearly a rounded `100 / 3 MHz` PCI value and
not half of `66,000,000 Hz`. Both `66 MHz` (`147` ticks) and `33 MHz` (`294`
ticks) lie exactly on `DomainId::Pippin`. Because no Pippin board photograph
with crystal markings or schematic has been inspected, **U-5020** remains open.

### AWACS sample rates (exact on `DomainId::Pippin`)

`MCLK = 22,579,200 Hz` divided by the eight documented codec divisors
(`crates/top-awacs/src/lib.rs`, `reference` from Linux `sound/ppc/awacs.{h,c}`,
MAME `awacs_macrisc.cpp`, and DingusPPC `awacs.cpp`):

| Divisor | Sample rate (Hz) | Ticks per sample |
|---:|---:|---:|
| `512` | `44,100` | `220,000` |
| `768` | `29,400` | `330,000` |
| `1024` | `22,050` | `440,000` |
| `1280` | `17,640` | `550,000` |
| `1536` | `14,700` | `660,000` |
| `2048` | `11,025` | `880,000` |
| `2560` | `8,820` | `1,100,000` |
| `3072` | `7,350` | `1,320,000` |

## 2. Video clock generator: Athens Prime (`343S1191`)

From `crates/top-pippin/src/clock.rs` (`reference`: MAME `athensprime.cpp`
`[R8]` and DingusPPC `athens.cpp` `[R7]`). On the I2C bus behind Cuda at address
`0x29`:

- **Source 0:** `f_xtal × N2 / (D2 × P2)`
- **Source 1:** `f_xtal × N1 / (D1 × P1 × P2)`
- **Source 2 (pass-through):** `f_straight / P2`
- **Factors:** `N, D ∈ [1, 63]` (6-bit fields in MAME; full byte in DingusPPC),
  `P ∈ {8, 4, 2, 1}` (encoded `0, 1, 2, 3`).

Ticks per pixel on `DomainId::Pippin` (`9,702,000,000 Hz`):

- With `f_xtal = 20,000,000 Hz`: `4,851 × D × P / (10 × N)` ticks per pixel.
- With `f_straight = 31,334,400 Hz` (MAME `[R8]`): `336,875 × P / 1,088` ticks
  per pixel.
- With `f_straight = 20,000,000 Hz` (DingusPPC `[R7]`): `4,851 × P / 10` ticks
  per pixel.

The disagreement over `f_straight` (`31.3344 MHz` vs `20 MHz`), bit 7 of `P2`,
and the power-on default stays open in **U-5040**.

## 3. Video dot clocks, line totals, and frame totals

The Pippin uses the **Taos** video controller (`343S0153`) feeding RGB (VGA)
and a **Brooktree Bt856** (or Bt857) digital video encoder at I2C address `0x44`
for composite and S-Video NTSC/PAL output (`[R7]`, `[R8]`, `[R20]`).

Because no register dump from a Pippin console has been recorded for the exact
`HPIX`, `VHLINE`, `HAL`, `HFP`, `VAL`, `VFP`, and Athens Prime `(N, D, P)`
values written by the ROM, the table below lists the **exact rational timings**
defined by the applicable monitor and Bt856/broadcast standards, and checks
whether the `20 MHz` Athens Prime PLL can synthesize each clock exactly.

### Television standards (exact broadcast constants)

| Standard | Field rate (Hz) | Frame rate (Hz) | Lines / frame | Line rate `f_H` (Hz) | Colour subcarrier `f_sc` (Hz) | `f_sc / f_H` | Confidence |
|---|---:|---:|---:|---:|---:|---:|---|
| NTSC (SMPTE 170M / RS-170A) | `60,000 / 1,001` | `30,000 / 1,001` | `525` | `2,250,000 / 143` (≈ 15,734.266) | `39,375,000 / 11` (= `315/88 × 10^6`) | `455 / 2` | `official` |
| PAL-B/D/G/H/I/N (ITU-R BT.470) | `50` | `25` | `625` | `15,625` | `17,734,475 / 4` (= `4.43361875 × 10^6`) | `709,379 / 2,500` | `official` |

### Candidate output timings (exact rationals)

| Mode | Active (per field for TV) | Total (`H × V`) | Dot clock (Hz) | Derived field / frame rate (Hz) | Ticks / pixel (on `9.702 GHz`) | Exact on Athens 20 MHz? | Confidence | Citation |
|---|---:|---:|---:|---:|---:|---|---|---|
| VGA 640×480 (VESA/IBM) | `640 × 480` prog. | `800 × 525` | `25,175,000` | `5,035 / 84` (≈ 59.9405) | `388,080 / 1,007` | No; closest `N=34, D=27, P=1` → `680,000,000/27` (+404.6 ppm) | `official` (standard); Pippin use `unknown` | VESA DMT; **U-5040** |
| VGA 640×480 (exact 60 Hz) | `640 × 480` prog. | `800 × 525` | `25,200,000` | `60` exact | `385` exact | Yes: `N=63, D=50, P=1` (or `N=63, D=25, P=2`) | `unknown` (candidate) | Derived; **U-5040** |
| Mac 13" RGB 640×480 | `640 × 480` prog. | `864 × 525` | `30,240,000` | `200 / 3` (≈ 66.6667) | `1,925 / 6` | No; closest `N=62, D=41, P=1` → `1,240,000,000/41` (+129.1 ppm) | `official` (Mac standard); Pippin use `unknown` | Apple monitor standard; **U-5040** |
| Bt856 NTSC square-pixel (1×) | `640 × 240` / field (`640 × 480` int.) | `780 × 525` | `135,000,000 / 11` (≈ 12.272727 MHz) | `60,000 / 1,001` field / `30,000 / 1,001` frame | `11,858 / 15` | Yes: `N=27, D=44, P=1` (or `N=27, D=11, P=4`) | `official` (Bt856 datasheet); Pippin register choice `unknown` | `[R20]`; **U-5040** |
| Bt856 NTSC square-pixel (2×) | `640 × 240` / field | `780 × 525` (2× CLK) | `270,000,000 / 11` (≈ 24.545455 MHz) | `60,000 / 1,001` field | `5,929 / 15` | Yes: `N=27, D=22, P=1` (or `N=27, D=11, P=2`) | `official` (Bt856); Pippin choice `unknown` | `[R20]`; **U-5040** |
| Bt856 NTSC CCIR 601 (1×) | `720 × 240` / field | `858 × 525` | `13,500,000` | `60,000 / 1,001` field | `2,156 / 3` | Yes: `N=27, D=40, P=1` (or `N=27, D=5, P=8`) | `official` (Bt856 / Rec.601); Pippin choice `unknown` | `[R20]`; **U-5040** |
| Bt856 PAL square-pixel (1×) | `768 × 288` / field (`768 × 576` int.) | `944 × 625` | `14,750,000` | `50` field / `25` frame | `38,808 / 59` | Yes: `N=59, D=40, P=2` (or `N=59, D=10, P=8`) | `official` (Bt856 datasheet); Pippin choice `unknown` | `[R20]`; **U-5040** |
| Bt856 PAL square-pixel (2×) | `768 × 288` / field | `944 × 625` (2× CLK) | `29,500,000` | `50` field | `19,404 / 59` | Yes: `N=59, D=40, P=1` (or `N=59, D=5, P=8`) | `official` (Bt856); Pippin choice `unknown` | `[R20]`; **U-5040** |
| Bt856 PAL CCIR 601 (1×) | `720 × 288` / field | `864 × 625` | `13,500,000` | `50` field | `2,156 / 3` | Yes: `N=27, D=40, P=1` (or `N=27, D=5, P=8`) | `official` (Bt856 / Rec.601); Pippin choice `unknown` | `[R20]`; **U-5040** |
| Rec.601 (2×) | — | 2× CLK of above | `27,000,000` | matches standard | `1,078 / 3` | Yes: `N=27, D=20, P=1` (or `N=27, D=5, P=4`) | `official` (Rec.601 / Bt856) | `[R20]` |

### Observations

1. Every Bt856 television pixel clock — NTSC square-pixel (`135/11 MHz`), PAL
   square-pixel (`14.75 MHz`), and CCIR 601 (`13.5 MHz`), at both `1×` and `2×`
   — is synthesized **exactly** (`0.00 ppm` error) by Athens Prime from a
   `20 MHz` crystal with 6-bit `N, D ∈ [1, 63]` and `P ∈ {1, 2, 4, 8}`.
2. For NTSC square-pixel, `f_dot / f_sc = (135/11) / (315/88) = 24 / 7`, and
   `780 × (525 / 2) × (60,000 / 1,001) = 135,000,000 / 11 Hz` exactly.
3. Neither VESA VGA `25.175 MHz` (`1007 / 800 × 20 MHz`, where `1007 = 19 × 53`)
   nor Macintosh `30.24 MHz` (`189 / 125 × 20 MHz`) is exactly reachable from a
   `20 MHz` crystal with single-stage 6-bit `N, D` and `P ∈ {1, 2, 4, 8}`;
   however `25.2 MHz` (`800 × 525 × 60 Hz` exactly) *is* exact (`N=63, D=50, P=1`).
4. Note that `31.3344 MHz / P` cannot produce any of the standard VGA, Mac, or
   Bt856 clocks above.

## 4. Follow-up for `crates/top-pippin/src/model.rs`

`crates/top-pippin/src/model.rs` already carries `TvStandard::lines_per_frame`
(`525`, `625`) and `TvStandard::field_rate` (`(60_000, 1_001)`, `(50, 1)`).
Because this task is documents-only, no code was edited. A future code PR
settling `R-CLK` constants in `model.rs` can record only the `official`
rationals above (`f_sc`, `f_H`, and the Bt856 standard tables) without baking in
unverified Pippin register presets until **U-5040** is settled by a console
register dump.

## References

Numbered citations match [README.md](README.md) (`[R1]`..`[R14]`, `[R15]`..`[R20]`):

- `[R1]` "Apple Pippin", Wikipedia, <https://en.wikipedia.org/wiki/Apple_Pippin>.
- `[R2]` Motorola / IBM, *MPC603e & EC603e RISC Microprocessors User's Manual* (and `MPC603` datasheet `PLL_CFG` pins): p. 2-6 (time base and decrementer clock).
- `[R7]` DingusPPC `82aa59be4a51fd1c891925433d8afe2f6477fb49`: `machines/machinepippin.cpp:77`, `devices/video/taos.cpp:41`, `devices/common/clockgen/athens.cpp:43-167`.
- `[R8]` MAME `43299ee947b34307404b8c726a19cefd1357d1ad`: `src/mame/apple/athensprime.cpp:22-115`, `src/mame/apple/awacs_macrisc.cpp`, `src/mame/apple/heathrow.cpp`.
- `[R13]` K. Kaisershot, "Exploring the Pippin ROM(s)", part 5 (Open Firmware), <https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>.
- `[R14]` "Apple Pippin", Higher Intellect Vintage Wiki, <https://wiki.preterhuman.net/Apple_Pippin>.
- `[R16]` Apple Computer, *Macintosh Developer Note Number 12* (Power Macintosh 9500, `R0651LL/A`) and *Macintosh Developer Note Number 13* (Power Macintosh 7200, 7500, and 8500), 1995 (search extracts only; original PDFs not retrieved in full).
- `[R18]` Classic Macintosh & Power Macintosh logic-board clock documentation (`31.3344 MHz`, `15.6672 MHz`, `783.36 kHz` VIA, `3.672 MHz` SCC, `45.1584 MHz` audio), archived notes via MacDat / Pepas / MacTech (search extracts, read 2026-12-25).
- `[R19]` Classic Macintosh Cuda / Egret `MC68HC05` 32.768 kHz RTC crystal (`Y1`) documentation (search extracts, read 2026-12-25).
- `[R20]` Brooktree Corporation, *Bt856/Bt857 Digital Video Encoder Datasheet* — Table of operating modes, active/total resolutions, and `CLK` frequencies (`13.5 MHz` CCIR 601, `12.2727 MHz` NTSC square-pixel, `14.75 MHz` PAL square-pixel) (search extract via datasheet index, read 2026-12-25).
