<!-- SPDX-License-Identifier: MPL-2.0 -->
# Midway Arcade Mortal Kombat (Y-Unit, T-Unit, Wolf Unit) Hardware Research

- Date: 2026-12-29
- Cabinet family: `arcade` ([ADR-0075](../../adr/0075-arcade-family.md))
- Target generations: **Midway Y-Unit** (*Mortal Kombat*, 1992 — `mkla4`..`mkla1`), **Midway T-Unit** (*Mortal Kombat* rev 5.0 `mk`, 1993; *Mortal Kombat II* `mk2`, 1993), and **Midway Wolf Unit** (*Mortal Kombat 3* `mk3` and *Ultimate Mortal Kombat 3* `umk3`, 1995)
- Proposed family crate: `crates/top-arcade-midway`
- Proposed shared chip crates: `crates/top-tms34010`, `crates/top-m6809`, `crates/top-adsp21xx`, `crates/top-dcs` (shared with [Killer Instinct](../killer-instinct/plan.md) and [Midway Zeus](../midway-zeus/plan.md)), `crates/top-pic16c5x`
- Existing shared chip crates reused: [`top-ym2151`](../../../crates/top-ym2151/src/lib.rs), [`top-msm6295`](../../../crates/top-msm6295/src/lib.rs)
- Reserved unknown range: `U-6450..U-6489` in [RANGES.md](../../unknowns/RANGES.md)
- Implementation roadmap: [plan.md](plan.md)

## 1. Scope, Confidence Policy, and Generation Overview

This document is a Phase 0 clean-room hardware specification written in our own words under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). No emulator source text, comments, or proprietary tables are copied here; reference code and silicon manuals are cited strictly as evidence of hardware behaviour.

### Confidence labels

- **`official`**: Stated in manufacturer silicon documentation (TI TMS34010 User's Guide, Motorola MC6809 datasheet, Analog Devices ADSP-2100 Family User's Manual, Microchip PIC16C5x datasheet, Yamaha YM2151 / OKI MSM6295 datasheets, or Midway operator manuals).
- **`hw-measured`**: Directly measured on physical PCB pins or hardware captures (e.g., physical sync rates or PCB surveys where reported).
- **`consensus`**: Independently corroborated across silicon documentation and emulator models or multiple independent implementations.
- **`single-source (MAME)`**: Behaviour observed in the pinned MAME reference (`7713cf7196a5f412c206117ce2c0d01320e5379f`) without independent hardware verification.
- **`unknown`**: Unsettled detail tracked in the [initial unknowns list](#9-initial-unknowns-list-u-6450u-6489) (`U-6450..U-6489`).

Unless stated otherwise, hexadecimal values carry a `0x` prefix; bit indices, sizes with units, clock rates, and counts are decimal. Because the TMS34010 is **bit-addressed**, main CPU address maps use **32-bit bit addresses** (`0x0000_0000..0xFFFF_FFFF`), where adjacent 16-bit words sit `0x10` apart.

### Hardware evolution across the 2D Mortal Kombat series

**Single-source (MAME)** [Y1 184–215, 1368–1396, 3901–3907], [T1 38–78, 597–664, 1812–1827], [W1 30–125, 623–674, 1762–1771]. Notably, *Mortal Kombat* (1992) spans **two** board generations: early production revisions (`mkla1`..`mkla4`, prototypes `mkprot4/8/9`) shipped on **Y-Unit**, while later production (`mkr4`, and the parent MAME set `mk` rev 5.0 03/19/93) migrated to **T-Unit** while retaining the Williams ADPCM sound board.

| Generation | MK Titles (MAME sets) | Main CPU Clock | VRAM / Palette | Blitter / DMA | Sound Subsystem | Protection / Security |
|---|---|---|---|---|---|---|
| **Y-Unit** | *Mortal Kombat* rev 1.0–4.0 (`mkla1`..`mkla4`), protos (`mkprot*`) | TMS34010 @ 48 MHz (50 MHz on protos) | 512 KiB VRAM, 4,096 × xRGB555 (6-bpp pen map), hardware auto-erase | DMA v1 (unscaled, 10 regs) | Williams ADPCM (`MC6809E` 2 MHz + `YM2151` + `MSM6295` + `AD7524` DAC) | Intel `P5C090` shift PAL (`0x01C0_0060`) + 43 B hidden 6809 RAM |
| **T-Unit (ADPCM)** | *Mortal Kombat* rev 5.0 (`mk`), rev 4.0 (`mkr4`) | TMS34010 @ 50 MHz | 1 MiB VRAM, 32,768 × xRGB555 (15-bit direct index) | DMA2 (fractional X/Y scaling, clip window, 1–8 bpp, RLE skip, 16 regs) | Williams ADPCM (same sound ROMs as Y-Unit) | T-Unit 6-bit sequence PAL (`0x01B0_0000`) + 43 B hidden 6809 RAM |
| **T-Unit (DCS)** | *Mortal Kombat II* (`mk2` rL3.1 and clones) | TMS34010 @ 50 MHz | 1 MiB VRAM, 32,768 × xRGB555 | DMA2 (large GFX ROM banking enabled) | Midway DCS 2K (`ADSP-2105` 10 MHz, 2K shared SRAM, 6 × 512 KiB ROMs `U2..U7`, mono `AD1851` DAC) | Sparse T-Unit security PAL (latch/shift/const reads — **no PIC16C57**) |
| **Wolf Unit** | *Mortal Kombat 3* (`mk3` r2.1), *Ultimate Mortal Kombat 3* (`umk3` r1.2) | TMS34010 @ 50 MHz | 1 MiB VRAM, 32,768 × xRGB555 | DMA2 (large GFX ROM 4-bank mode, up to 32 MiB) | Midway DCS 8K (`ADSP-2105` 10 MHz, 2K private DM + 6K shared SRAM, 4 × 1 MiB ROMs `U2..U5`, mono `AD1851`) | **Microchip `PIC16C57` @ 4 MHz (`U64`)** serial challenge-response |

---

## 2. Shared Main CPU — TI TMS34010 (`crates/top-tms34010`)

**Official** [TI §§2–12] unless marked otherwise. The Texas Instruments TMS34010 is a 32-bit bit-addressable Graphics System Processor (GSP) with a 16-bit external multiplexed address/data bus. Its external input clock (`INCLK` = 48 MHz or 50 MHz on Midway boards) is divided internally by **8** to produce the local machine state clock (`LOCALCLK` = 6.0 MHz or 6.25 MHz; one machine state = 166.7 ns at 48 MHz, 160.0 ns at 50 MHz).

### 2.1 Bit-addressed memory space and register files

**Official** [TI §§3.1–3.4], [TS 34–40, 121–186].

- **Address space**: Full 32-bit bit address (`0x0000_0000..0xFFFF_FFFF`), spanning $2^{32}$ bits = **512 MiB** (256M × 16-bit words). Bits `31:4` address a 16-bit little-endian word; bits `3:0` select the starting bit within that word (LSB = bit 0). Instruction fetches and stack accesses are word-aligned (`bits 3:0 = 0`, advancing `PC` by `0x10` per 16-bit word).
- **Register files**:
  - **File A** (`A0..A14`): fifteen 32-bit general-purpose registers.
  - **File B** (`B0..B14`): fifteen 32-bit general-purpose registers that also serve as implied operands for 2D graphics instructions (`B0 = SADDR`, `B1 = SPTCH`, `B2 = DADDR`, `B3 = DPTCH`, `B4 = OFFSET`, `B5 = WSTART`, `B6 = WEND`, `B7 = DYDX`, `B8 = COLOR0`, `B9 = COLOR1`, `B10 = COUNT`, `B11 = INC1`, `B12 = INC2`, `B13 = PATTRN`, `B14 = TEMP`). Each register may be viewed as a 32-bit linear value or a packed `Y:X` coordinate pair (`bits 31:16 = signed/unsigned Y`, `bits 15:0 = X`).
  - **Shared Stack Pointer** (`SP`, encoded as register 15 in both A and B files): grows downward in bit addresses (pushing a 32-bit value decrements `SP` by `0x20`).
- **Program Counter (`PC`)**: 32-bit bit address (low 4 bits always zero).

### 2.2 Status Register (`ST`)

**Official** [TI §3.3], [TS 124–134, 210–213]. Reset initializes `ST = 0x0000_0010` (field 0 = 16-bit unsigned, interrupts disabled).

| Bits | Name | Meaning |
|---|---|---|
| 31 | `N` | Sign / Negative flag |
| 30 | `C` | Carry / Borrow flag |
| 29 | `Z` | Zero flag |
| 28 | `V` | Signed overflow flag |
| 27..26 | — | Reserved (read 0) |
| 25 | `PB` | PixBlt interruptible / in-progress flag (allows `PIXBLT` / `FILL` / `LINE` to be interrupted and resumed cleanly via `RETI`) |
| 24..22 | — | Reserved (read 0) |
| 21 | `IE` | Global interrupt enable (`1` = enabled) |
| 20..12 | — | Reserved (read 0) |
| 11 | `FE1` | Field 1 sign-extension enable (`1` = sign-extend reads, `0` = zero-extend) |
| 10..6 | `FS1` | Field 1 width in bits (`1..31`; `0` encodes 32 bits) |
| 5 | `FE0` | Field 0 sign-extension enable |
| 4..0 | `FS0` | Field 0 width in bits (`1..31`; `0` encodes 32 bits) |

### 2.3 On-chip I/O register map (`0xC000_0000..0xC000_01FF`)

**Official** [TI §6], [TH 58–94], [TS 1320–1455]. All 28 defined registers are 16-bit wide at `0x10`-bit-address increments:

| Bit Address | Index | Register | Access | Function |
|---|---:|---|---|---|
| `0xC000_0000` | 0 | `HESYNC` | R/W | Horizontal end sync (in `VCLK` units) |
| `0xC000_0010` | 1 | `HEBLNK` | R/W | Horizontal end blank (start of active scanline) |
| `0xC000_0020` | 2 | `HSBLNK` | R/W | Horizontal start blank (end of active scanline) |
| `0xC000_0030` | 3 | `HTOTAL` | R/W | Horizontal total (`HTOTAL + 1` video clocks per line) |
| `0xC000_0040` | 4 | `VESYNC` | R/W | Vertical end sync (in scanlines) |
| `0xC000_0050` | 5 | `VEBLNK` | R/W | Vertical end blank (first visible scanline) |
| `0xC000_0060` | 6 | `VSBLNK` | R/W | Vertical start blank (first blanked scanline after active) |
| `0xC000_0070` | 7 | `VTOTAL` | R/W | Vertical total (`VTOTAL + 1` scanlines per frame) |
| `0xC000_0080` | 8 | `DPYCTL` | R/W | Display control: bit 15 `ENV` (video enable), 14 `NIL` (non-interlace), 13 `DXV` (disable external video), 12 `SRE` (screen refresh enable), 11 `SRT` (shift-register transfer enable), 10 `ORG` (screen origin: `0` = upper-left, `1` = lower-left), 9..2 `DUDATE` (display update stride), 1 reserved, 0 `HSD` (horizontal sync direction) |
| `0xC000_0090` | 9 | `DPYSTRT` | R/W | Display start address loaded into `DPYADR` at vertical blank |
| `0xC000_00A0` | 10 | `DPYINT` | R/W | Display interrupt scanline compare (`VCOUNT == DPYINT` sets `DIP`) |
| `0xC000_00B0` | 11 | `CONTROL` | R/W | Bit 15 `CD` (instruction cache disable), 14..10 `PPOP` (5-bit pixel processing ROP), 9..8 `PBH`/`PBV` (PixBlt H/V direction), 7..6 `W` (window checking mode 0..3), 5 `T` (transparency enable), 4 `RR` (refresh rate), 3..2 `RM` (refresh mode) |
| `0xC000_00C0` | 12 | `HSTDATA` | R/W | Host interface 16-bit data port |
| `0xC000_00D0` | 13 | `HSTADRL` | R/W | Host interface address low 16 bits (`bits 15:4` word offset) |
| `0xC000_00E0` | 14 | `HSTADRH` | R/W | Host interface address high 16 bits |
| `0xC000_00F0` | 15 | `HSTCTLL` | R/W | Host control low: bit 7 `INTOUT`, 6..4 `MSGOUT`, 3 `INTIN`, 2..0 `MSGIN` (asymmetric CPU vs host write masks) |
| `0xC000_0100` | 16 | `HSTCTLH` | R/W | Host control high: bit 15 `HLT` (halt CPU), 14 `CF` (cache flush), 13 `LBL`, 12 `INCR` (post-inc on host read), 11 `INCW` (post-inc on host write), 9 `NMIM` (NMI mode), 8 `NMI` (trigger NMI) |
| `0xC000_0110` | 17 | `INTENB` | R/W | Interrupt enable mask: bit 11 `WVE`, 10 `DIE`, 9 `HIE`, 2 `X2E`, 1 `X1E` |
| `0xC000_0120` | 18 | `INTPEND` | R/W | Interrupt pending: `X1P` (bit 1), `X2P` (bit 2), `HIP` (bit 9) are level/read-only; `DIP` (bit 10) and `WVP` (bit 11) are cleared by writing `0` (writing `1` leaves unchanged) |
| `0xC000_0130` | 19 | `CONVSP` | R/W | Source XY-to-linear pitch factor (`pitch = 1 << (~CONVSP & 0x1F)`) |
| `0xC000_0140` | 20 | `CONVDP` | R/W | Destination XY-to-linear pitch factor (`pitch = 1 << (~CONVDP & 0x1F)`) |
| `0xC000_0150` | 21 | `PSIZE` | R/W | Pixel size in bits: legal values `1`, `2`, `4`, `8`, `16` (`shift = log2(PSIZE)`) |
| `0xC000_0160` | 22 | `PMASK` | R/W | Plane mask: bits set to `1` inhibit writing the corresponding bit plane in pixel ops |
| `0xC000_0170..0xC000_01A0` | 23..26 | Reserved | — | Unimplemented on TMS34010 |
| `0xC000_01B0` | 27 | `DPYTAP` | R/W | Display VRAM shift-register tap point (horizontal pan) |
| `0xC000_01C0` | 28 | `HCOUNT` | R/W | Current horizontal video clock counter |
| `0xC000_01D0` | 29 | `VCOUNT` | R/W | Current scanline counter |
| `0xC000_01E0` | 30 | `DPYADR` | R/W | Current VRAM display refresh address (row + column counters) |
| `0xC000_01F0` | 31 | `REFCNT` | R/W | DRAM refresh address counter (bits 15:2 increment per refresh cycle) |

### 2.4 Instruction cache, SRT, pixel pipeline, and interrupts

- **256-byte instruction cache** (**official** [TI §4]): Organized as **4 segments × 8 subsegments × 4 words** (128 × 16-bit words = 256 bytes). Each segment holds a 21-bit Segment Start Address (`SSA`, bits `31:11` of the bit address) and 8 per-subsegment `P` (present) bits. Replacement uses a 4-way LRU stack. Setting `CONTROL` bit 15 (`CD`) disables cache lookups; writing `1` to `HSTCTLH` bit 14 (`CF`) flushes all present bits.
  - **Midway hardware significance** (**single-source (MAME)** [W3 173–195]): *Ultimate Mortal Kombat 3* queues pending palette updates in a 17-entry circular buffer flushed on `DPYINT`. Without instruction-cache miss penalties, an overly optimistic TMS34010 executes too quickly between display interrupts and overflows that circular buffer, forcing MAME to attach a per-title cycle-penalty hack (`umk3_palette_hack_w`). Modelling the real 256-byte cache and local memory wait states in `crates/top-tms34010` eliminates the need for any per-title hack (see `U-6450`).
- **Shift-Register Transfers (`SRT`)** (**official** [TI §8.5, p. 111], [YV 152–163], [TV 297–309]): When `DPYCTL` bit 11 (`SRT`) is set, ordinary instruction fetches and non-pixel data accesses remain normal memory cycles, while **pixel accesses** to VRAM trigger dual-port VRAM memory-to-shift-register (read) or shift-register-to-memory (write) bulk row transfers of a full VRAM row (512 × 16-bit words = 1,024 bytes on Midway boards). Y/T/Wolf Unit games use `SRT` for fast screen clears and page copies.
- **Field extraction/insertion** (**official** [TI §5]): `MOVE` with field selector `0` or `1` reads or writes `FS0`/`FS1` (1..32) bits starting at any arbitrary bit address across 16-bit word boundaries, applying `FE0`/`FE1` sign extension on reads and preserving surrounding bits on read-modify-write stores.
- **Graphics operations (`PIXBLT`, `FILL`, `LINE`, `PIXT`, `DRAV`, `CPW`, `CVXYL`)** (**official** [TI §§7, 11, p. 170], [TS 570–595]):
  - Support `L` (linear) and `XY` addressing modes, bit-expansion (`B` mode expanding 1-bpp monochrome bitmaps using `COLOR0`/`COLOR1`), and `PBH`/`PBV` horizontal/vertical stepping directions.
  - **Window clipping** (`CONTROL` bits 7:6): `0` = disabled; `1` = request a window-violation interrupt (`WV`) on a write **inside** `[WSTART, WEND]` and inhibit all pixel writes (pick/hit-detection mode); `2` = inhibit drawing of any `PIXBLT` or `FILL` that extends **outside** `[WSTART, WEND]` and request `WV`; `3` = clip silently to `[WSTART, WEND]`.
  - **Transparency** (`CONTROL` bit 5): tests the **processed pixel** (after colour expansion for `PIXBLT B`, plane masking, and `PPOP`) for zero and inhibits the destination write when zero (`PPOP = 00000` replace is the special case where the source pixel alone decides zero).
  - **Pixel Processing (`PPOP`, `CONTROL` bits 14:10)**: 16 Boolean ROPs (`00000`–`01111`: `S`, `S & D`, `S & ~D`, `0`, `S | ~D`, `~(S ^ D)`, `~D`, `~(S | D)`, `S | D`, `D` [NOP], `S ^ D`, `~S & D`, `1`, `~S | D`, `~(S & D)` [NAND], `~S`) plus 6 arithmetic pixel ops (`10000`–`10101`: `ADD` [`S + D`], `ADDS` [unsigned saturating add], `SUB` [`D - S`], `SUBS` [unsigned saturating subtract], `MAX(S, D)`, `MIN(S, D)`).
  - **Interruptibility**: Long `PIXBLT`/`FILL` instructions check pending interrupts at pixel/word boundaries, saving progress in `B`-file registers and setting `ST.PB` so `RETI` resumes cleanly.
- **Interrupt vectors** (**official** [TI §9.1]): 32-bit vector pointers sit at the top of memory (`0xFFFF_FC00..0xFFFF_FFFF`):
  - Reset: `0xFFFF_FFE0`
  - External `INT1` (wired to Midway DMA completion IRQ): `0xFFFF_FFC0`
  - External `INT2`: `0xFFFF_FFA0`
  - `NMI` (via `HSTCTLH` bit 8): `0xFFFF_FEE0`
  - Host Interrupt (`HI`): `0xFFFF_FEC0`
  - Display Interrupt (`DI`, scanline match `VCOUNT == DPYINT`): `0xFFFF_FEA0`
  - Window Violation (`WV`): `0xFFFF_FE80`
  - Illegal Opcode (`ILLOP`): `0xFFFF_FC20`
  - Software `TRAP 0..31`: `0xFFFF_FFE0 - 0x20 * n`
- **Midway display timing** (**consensus** [Y1 1277–1306], [T1 597–631], [W1 84–85, 623–655]):
  - Effective dot clock is **8,000,000 Hz** across all three boards (Y-Unit: 24 MHz / 6 = 4 MHz `VCLK` × 2 px/clk; T-Unit: 8 MHz / 2 = 4 MHz `VCLK` × 2 px/clk; Wolf Unit: 8 MHz `VCLK` × 1 px/clk).
  - Programmed raster totals: **506 dots × 289 lines = 146,234 dots/frame**.
  - Nominal horizontal frequency: $8{,}000{,}000 / 506 \approx 15.810277\text{ kHz}$ (Wolf Unit PCB pin 30 measured `15.81 kHz` **hw-measured** [W1 85]).
  - Nominal vertical refresh: $8{,}000{,}000 / 146{,}234 = 4{,}000{,}000 / 73{,}117 \approx \mathbf{54.70684\text{ Hz}}$ (Wolf Unit pin 31 measured `54.5 Hz` **hw-measured** [W1 84]; see `U-6460`).
  - Active visible picture for MK1/MK2/MK3/UMK3: **400 × 254** (T-Unit `x = 100..499, y = 20..273`; Wolf Unit `x = 101..500, y = 20..273`).

---

## 3. Midway Y-Unit (`mkla1`..`mkla4` — *Mortal Kombat*, 1992)

### 3.1 TMS34010 bit-address memory map

**Single-source (MAME)** [Y1 184–215], [YM 34–108, 608–680], [YV 106–234].

| Bit Address Range | Size (bytes) | Access | Device / Function |
|---|---:|---|---|
| `0x0000_0000..0x001F_FFFF` | 256 KiB window | R/W | Dual-banked VRAM (512 KiB physical: 512 × 512 × 16-bit split into low pixel byte vs high palette byte by `control` bit 5; pixel writes latch `DMA_PALETTE` into the high byte) |
| `0x0100_0000..0x010F_FFFF` | 128 KiB | R/W | Main scratchpad DRAM |
| `0x0140_0000..0x0140_FFFF` | 8 KiB window | R/W | Battery-backed CMOS SRAM (32 KiB total across 4 × 8 KiB pages selected by `control` bits 7:6) |
| `0x0180_0000..0x0181_FFFF` | 16 KiB (8K words) | R/W | Palette RAM (xRGB555; MK1 Y-Unit 6-bpp mode masks index with `0x0FFF` for 4,096 active pens) |
| `0x01A0_0000..0x01A0_009F` | 20 B (10 words) | R/W | Y-Unit DMA v1 registers (mirrored at `0x01A8_0000..0x01A8_009F`) |
| `0x01C0_0000..0x01C0_005F` | 6 × 16-bit ports | R | Cabinet inputs (`+00`: `IN0`, `+10`: `IN1`, `+20`: `IN2`, `+30`: `DSW`, `+40/+50`: unused) |
| `0x01C0_0060..0x01C0_007F` | 16-bit | R / W | Read: `P5C090` protection data; Write: bit 9 active-low CMOS write enable + bits 11:8 protection shift/clock |
| `0x01E0_0000..0x01E0_001F` | 16-bit | W | Williams ADPCM sound latch (`offset 0`, full 16-bit write: bit 8 active-low sound reset, bit 9 active-low IRQ strobe, bits 7:0 command byte) |
| `0x01F0_0000..0x01F0_001F` | 16-bit | W | Y-Unit system control register (low byte only; high byte open bus) |
| `0x0200_0000..0x05FF_FFFF` | 8 MiB aperture | R | Unpacked GFX ROM readback (6 MiB populated on MK1 Y-Unit) |
| `0xFF80_0000..0xFFFF_FFFF` | 1 MiB | R | Main TMS34010 program ROM (`U105` even bytes, `U89` odd bytes) |

### 3.2 Y-Unit system control, VRAM banking, 6-bpp graphics, and auto-erase

**Single-source (MAME)** [YM 240–284], [YV 72–86, 118–234, 526–560].

- **System control register (`0x01F0_0000`, low byte)**:
  - Bits `7:6`: CMOS page select (`0..3` → `page * 0x2000` bytes).
  - Bit `5`: VRAM bank select (`1` = pixel byte access, writing also copies `DMA_PALETTE` low/high bytes into the upper VRAM byte; `0` = direct upper palette-byte access).
  - Bit `4`: `/AUTOERASE` (`0` = enabled, `1` = disabled).
  - Bit `3`: External / N/C; Bit `2`: `/LED`; Bits `1:0`: Watchdog data/clock (`WD.DAT`/`WD.CLK` via `U12` EP800 PLD; exact watchdog timing is `U-6481`).
- **6-bpp GFX ROM unpacking**: MK1 Y-Unit stores 6-bpp sprites across three 2 MiB ROM banks (`U111..U114`, `U95..U98`, `U106..U109`). Each bank contributes 2 bits per pixel (`d1`, `d2`, `d3` from four 2-bit pixels packed LSB-first per byte), yielding 6-bit pixel values `0..63`.
- **6-bpp pen mapping**: Each 16-bit VRAM word `{pal_byte, pixel_byte}` maps to a 12-bit palette index via `((word & 0xC000) >> 8) | (word & 0x0F3F)` (mask `0x0FFF`, 4,096 xRGB555 colours: bits `14:10` R, `9:5` G, `4:0` B).
- **Hardware auto-erase**: When enabled (`control` bit 4 = `0`), after scanning out row `r`, the board copies template VRAM row `510 + (r & 1)` over row `r` (for `0 <= r < 510`), clearing the previous frame's scanline without CPU overhead (exact latch/copy edge relative to active scanout is `U-6461`).

### 3.3 Y-Unit DMA v1

**Single-source (MAME)** [YV 21–33, 240–520]. Ten 16-bit registers at `0x01A0_0000` (word offsets `0..9`, bit offsets `+0x00..+0x90`, mirrored at `0x01A8_0000`):

| Reg | Bit Offset | Name | Fields / Semantics |
|---:|---|---|---|
| 0 | `+0x00` | `DMA_COMMAND` | Writing triggers blit if bit 15 = `1` and clears DMA IRQ (`INT1`). Bit 15 stays `1` while busy and clears on completion. Bit 5: flip Y; Bit 4: flip X; Bits 3..0: pixel write mode (see below). |
| 1 | `+0x10` | `DMA_ROWBYTES` | Signed 16-bit row stride adjustment |
| 2 | `+0x20` | `DMA_OFFSETLO` | Source bit-address low 16 bits |
| 3 | `+0x30` | `DMA_OFFSETHI` | Source bit-address high 16 bits (relative to `0x0200_0000` GFX ROM base) |
| 4 | `+0x40` | `DMA_XSTART` | Signed 16-bit destination X |
| 5 | `+0x50` | `DMA_YSTART` | Signed 16-bit destination Y (wraps modulo 512) |
| 6 | `+0x60` | `DMA_WIDTH` | Image width in pixels |
| 7 | `+0x70` | `DMA_HEIGHT` | Image height in rows |
| 8 | `+0x80` | `DMA_PALETTE` | Palette high byte (`palette << 8` combined with pixel/color byte) |
| 9 | `+0x90` | `DMA_COLOR` | Constant fill colour (low 8 bits) |

- **Blit operation modes (`DMA_COMMAND` bits `3:0`)**:
  - Bit 0 (`0x1`): write source pixel when `pixel == 0`
  - Bit 1 (`0x2`): write source pixel when `pixel != 0`
  - Bit 2 (`0x4`): write constant `color` when `pixel == 0` (overrides bit 0)
  - Bit 3 (`0x8`): write constant `color` when `pixel != 0` (overrides bit 1)
  - Mode `0x0` draws nothing; `0x2` is standard transparent sprite draw; `0xC..0xF` fills solid constant colour without reading GFX ROM.
- **X-flip & stride padding**: When `flip X` (bit 4) is clear, `rowbytes = (rowbytes + width + 3) & ~3` and X steps `+1`. When `flip X` is set, source bit offset subtracts `(width - 1) * 8`, `rowbytes = (rowbytes - width + 3) & ~3`, destination X starts at `xpos + width - 1`, and X steps `-1`.
- **Clipping & completion**: Clips to `[0, 512)` in both X and Y. Completion clears `DMA_COMMAND` bit 15 and asserts TMS34010 `INT1`. Provisional duration in MAME is `41 ns × width × height` (actual wait states and bus contention with TMS34010 are `U-6462`).

### 3.4 Y-Unit protection & MK1 cabinet I/O

- **Protection (`P5C090` PAL)** (**single-source (MAME)** [YM 56–116, 437–458]): Writing `0x01C0_0060` pushes `data & 0x0F00` into a 3-entry FIFO. Matching the MK1 reset sequence (`0x0D00, 0x0C00, 0x0900`) resets the output index to 0; a falling edge on bit 11 (`0x0800 → 0x0000`) clocks out the next 16-bit response word readable at `0x01C0_0060` (23-word response sequence on MK1). Exact gate equations of the `P5C090` silicon are `U-6482`.
- **Cabinet inputs (`mkla4`, active-low)** (**single-source (MAME)** [Y1 855–965]):
  - `IN0` (`0x01C0_0000`): P1 low byte / P2 high byte — bits `0..3` Up/Down/Left/Right, `4` High Punch, `5` Block, `6` High Kick (`7` unused).
  - `IN1` (`0x01C0_0010`): `0..1` Coin 1/2, `2` P1 Start, `3` Slam Tilt, `4` Test, `5` P2 Start, `6` Service 1, `7` Bill, `8` Coin 3, `9..11` P2 Low Punch / Low Kick / Block 2 (extra harness), `12..13` P1 Low Punch / Low Kick, `14` ADPCM sound IRQ state (active-low), `15` P1 Block 2.
  - `DSW` (`0x01C0_0030`): `DS1` in low byte (bits `7..3`: Violence, Blood, Low Blows, Attract Sound, Comic Book Offer); `DS2` in high byte (bit `15` Coinage Source, `14..10` Coinage, `9` Counters, `8` Test Switch).

### 3.5 Williams/Midway ADPCM Sound Board (used by MK1 on both Y-Unit and T-Unit)

**Official** [M6809], [YM], [OKI], **single-source (MAME)** [WS 55–57, 650–860], [YM 232–237, 456], [TM 398–404].

> **Important board distinction**: Earlier Midway Y-Unit games (*Trog*, *Smash TV*, *Strike Force*) used the **Williams CVSD sound board** (`MC6809E` + `YM2151` + `MC6821` PIA + `MC1408` DAC + Harris `HC55516`/`HC55536` CVSD speech). **Mortal Kombat 1 (both Y-Unit and T-Unit rev 5.0)** uses the successor **Williams ADPCM sound board**, which replaces the `HC55516` and `MC6821` with an **OKI MSM6295** ADPCM chip and an `AD7524` 8-bit DAC (no `HC55516` is fitted on MK1's sound PCB).

- **Clocks**: Master crystal `8.000 MHz` → **`MC6809E` @ 2.000 MHz** (`8 MHz / 4`), **`OKI MSM6295` @ 1.000 MHz** (`8 MHz / 8`, pin 7 high → `÷132` ≈ `7,575.76 Hz` sample rate; exact clock divider/pin 7 is `U-6470`). FM crystal → **`YM2151` @ 3.579545 MHz** (`55,930.39 Hz` frame rate).
- **Shared chip reuse**: Directly reuses existing [`crates/top-ym2151`](../../../crates/top-ym2151/src/lib.rs) and [`crates/top-msm6295`](../../../crates/top-msm6295/src/lib.rs) alongside the new `crates/top-m6809`.
- **MC6809E memory map**:

| 6809 Address | Access | Mirror | Device |
|---|---|---|---|
| `0x0000..0x1FFF` | R/W | — | 8 KiB SRAM |
| `0x2000` | W | `0x03FF` | 6809 program ROM bank select (bits `2:0`, selects 8 × 32 KiB banks in `U3`) |
| `0x2400..0x2401` | R/W | `0x03FE` | `YM2151` (`+0` address latch, `+1` data write / status read) |
| `0x2800` | W | `0x03FF` | `AD7524` 8-bit unsigned PCM DAC |
| `0x2C00` | R/W | `0x03FF` | `OKI MSM6295` command write / channel busy read |
| `0x3000` | R | `0x03FF` | Host command latch read (clears 6809 `IRQ`; releases host-visible sound IRQ status after ~10 µs hold for self-test) |
| `0x3400` | W | `0x03FF` | `OKI MSM6295` sample ROM bank select (bits `2:0`) |
| `0x3C00` | W | `0x03FF` | Talkback latch write (8-bit) |
| `0x4000..0xBFFF` | R | — | 32 KiB banked sound ROM (`U3`, 8 banks of 32 KiB = 256 KiB total) |
| `0xC000..0xFFFF` | R | — | Fixed upper 16 KiB of sound ROM (top half of bank 7; carries 6809 vectors) |
| `0xFB9C..0xFBC6` | R/W | — | 43 bytes of hidden protection RAM overlaid inside upper ROM on MK1 (`U-6471`) |

- **OKI MSM6295 256 KiB address space** (`U12` + `U13`, each 256 KiB mirrored into 512 KiB):
  - `0x00000..0x1FFFF` (128 KiB banked): bank `0..7` maps to ROM offsets `[0x40000, 0x40000, 0x20000, 0x00000, 0xE0000, 0xC0000, 0xA0000, 0x80000]` (selecting 128 KiB halves of `U12` and `U13`).
  - `0x20000..0x3FFFF` (128 KiB fixed): always mapped to `0x60000` (upper half of `U12` mirror).
- **Interrupts & host handshake**:
  - `YM2151` `/IRQ` drives 6809 **`FIRQ`**.
  - Host write to `0x01E0_0000` (Y-Unit) or `0x01D0_1020` (T-Unit) latches bits `7:0`, drives 6809 `/RESET` from bit 8 (`0` = reset asserted), and when bit 9 is `0` asserts 6809 **`IRQ`** and raises the host-visible sound IRQ flag (read on Y-Unit `IN1` bit 14; T-Unit `0x01D0_0000` status readback timing is `U-6472`). `NMI` is unused on the ADPCM board.

---

## 4. Midway T-Unit (`mk` rev 5.0 & `mk2` — *Mortal Kombat II*, 1993)

### 4.1 TMS34010 bit-address memory map & differences from Y-Unit

**Single-source (MAME)** [T1 38–78], [TM 68–95, 398–599], [TV 235–350].

| Bit Address Range | Size (bytes) | Access | Device / Differences vs Y-Unit |
|---|---:|---|---|
| `0x0000_0000..0x003F_FFFF` | 512 KiB window | R/W | Dual-banked VRAM (1 MiB physical — **2× Y-Unit**: 512 × 1,024 × 16-bit; bank select via T-Unit control bit 5; **no hardware auto-erase**) |
| `0x0100_0000..0x013F_FFFF` | 512 KiB | R/W | Main DRAM (**4× Y-Unit**) |
| `0x0140_0000..0x0141_FFFF` | 16 KiB | R/W | Battery-backed CMOS SRAM (linear, unpaged; one-shot write-enable arm at `0x0148_0000`) |
| `0x0148_0000..0x014F_FFFF` | — | W | CMOS write-enable arm (arms next CMOS write; exact lockout behaviour on unarmed write is `U-6483`) |
| `0x0160_0000..0x0160_003F` | 4 × 16-bit ports | R | Cabinet inputs (`+00`: `IN0`, `+10`: `IN1`, `+20`: `IN2`, `+30`: `DSW`) |
| `0x0180_0000..0x0187_FFFF` | 64 KiB (32K words) | R/W | Palette RAM (**32,768** × xRGB555 entries — direct 15-bit lookup `vram_word & 0x7FFF`) |
| `0x01A8_0000..0x01A8_00FF` | 32 B (16 words) | R/W | **T-Unit DMA2** controller registers |
| `0x01B0_0000..0x01B0_001F` | 16-bit | W | T-Unit control register (mirrored at `0x01F0_0000..0x01F0_001F`): bit 7 large GFX ROM upper 8 MiB bank (`mk2` only), bit 5 VRAM bank select, bit 2 periodic toggle (`U-6463`) |
| `0x01D0_0000..0x01D0_001F` | 16-bit | R | Sound status (`mk`: ADPCM busy/IRQ; `mk2`: `DCS control_r() >> 4`) |
| `0x01D0_1020..0x01D0_103F` | 16-bit | R/W | Sound data/control (`offset 1` write: bits `7:0` command byte, bit `8` reset line; read: `mk2` DCS reply low byte) |
| `0x01D8_1060..0x01D8_107F` | 16-bit | W | Watchdog timer reset (`U-6481`) |
| `0x0200_0000..0x07FF_FFFF` | 12 MiB aperture | R | Banked 4-way byte-interleaved GFX ROM (8 MiB bank 0 + 4 MiB bank 1; `mk2` enables `gfx_rom_large` so control bit 7 switches bank 0 between `0x000000` and `0x800000`) |
| `0x1F80_0000..0x1FFF_FFFF` | 1 MiB | R | Mirror of main program ROM (accessed by MK1 T-Unit) |
| `0xFF80_0000..0xFFFF_FFFF` | 1 MiB | R | Main TMS34010 program ROM (`UJ12` even bytes, `UG12` odd bytes) |

### 4.2 T-Unit & Wolf Unit DMA2 blitter

**Single-source (MAME)** [TV 430–810]. Sixteen 16-bit registers at `0x01A8_0000` (word offsets `0..15`, bit offsets `+0x00..+0xF0`). Reading register `0` returns register `1` (`DMA_COMMAND` busy status). Writing `DMA_CONFIG` bit 5 switches offsets `12..13` between **Left/Right Clip** (`bit 5 = 0`) and **Top/Bottom Clip** (`bit 5 = 1`), giving 18 internal storage registers:

| Reg | Name | Bit Fields & Semantics |
|---:|---|---|
| 0 | `DMA_LRSKIP` | Row edge pixels to drop: when `DMA_COMMAND` bit 6 = `1`, low byte = `startskip`, high byte = `endskip`; when bit 6 = `0`, `startskip = 0` and full 16-bit word = `endskip` |
| 1 | `DMA_COMMAND` | Bit 15: trigger / busy flag (clears IRQ on write, asserts `INT1` on done); Bits `14:12`: source bpp (`1..7`, `0 = 8` bpp); Bits `11:10`: post-skip shift (`1 << n`); Bits `9:8`: pre-skip shift (`1 << n`); Bit 7: pre/post compressed-row skip enable; Bit 6: LRSKIP split / clipping mode; Bit 5: flip Y; Bit 4: flip X; Bits `3:0`: zero/non-zero draw/color op (same 4-bit truth table as Y-Unit) |
| 2 | `DMA_OFFSETLO` | Source bit address low 16 bits |
| 3 | `DMA_OFFSETHI` | Source bit address high 16 bits (adjusted for `0x0200_0000` / `0xF800_0000` bases; mode `0x0C` solid fill ignores source) |
| 4 | `DMA_XSTART` | Destination X (low 9 bits masked, signed/wrapped per `XPOSMASK`) |
| 5 | `DMA_YSTART` | Destination Y (low 9 bits masked) |
| 6 | `DMA_WIDTH` | Source image width (10-bit: `0..1023`) |
| 7 | `DMA_HEIGHT` | Source image height (10-bit: `0..1023`) |
| 8 | `DMA_PALETTE` | Palette bits (`data & 0x7F00` OR'd with 8-bit pixel/color → 15-bit palette index) |
| 9 | `DMA_COLOR` | Constant colour low 8 bits |
| 10 | `DMA_SCALE_X` | 16-bit unsigned 8.8 fixed-point horizontal step (`0x0100` = 1:1; `0x0000` treated as `0x0100`; `< 0x0100` enlarges, `> 0x0100` shrinks) |
| 11 | `DMA_SCALE_Y` | 16-bit unsigned 8.8 fixed-point vertical step (`0x0000` treated as `0x0100`) |
| 12 | `DMA_LEFTCLIP` / `DMA_TOPCLIP` | Banked by `DMA_CONFIG` bit 5 (`0`: 10-bit left clip; `1`: 9-bit top clip) |
| 13 | `DMA_RIGHTCLIP` / `DMA_BOTCLIP` | Banked by `DMA_CONFIG` bit 5 (`0`: 10-bit right clip; `1`: 9-bit bottom clip) |
| 14 | `DMA_TEST` | Diagnostic / test register (preserved across readback; exact function `U-6464`) |
| 15 | `DMA_CONFIG` | Bits `15:8` zero-detect byte; Bit 7 extra page; Bit 6 destination size; Bit 5 clip-register bank select (`0` = L/R, `1` = T/B) |

- **Compressed row pre/post skipping**: When `DMA_COMMAND` bit 7 is set, each source row begins with an 8-bit header byte: low nibble `<< preskip` gives leading transparent pixels omitted from ROM; high nibble `<< postskip` gives trailing transparent pixels omitted from ROM. Only the middle `width - pre - post` pixels are bit-packed at `bpp` bits per pixel (1..8 bpp, extracted LSB-first across byte boundaries).
- **Fractional scaling & timing**: `xstep`/`ystep` accumulate in 8.8 fixed point (`0x100` per source pixel). Provisional duration is `41 ns × output_pixels` (`((width << 8) / xstep) * ((height << 8) / ystep)` when scaled; actual silicon throughput and DMA-vs-CPU bus arbitration are `U-6462` / `U-6465`).

### 4.3 T-Unit security PALs and MK2 cabinet inputs

- **MK1 T-Unit (`mk`, `mkr4`) security PAL** (**single-source (MAME)** [TM 97–156, 398–404]): Mapped at `0x01B0_0000..0x01B6_FFFF`. A high-byte write aligns an internal index to the matching 6-bit value `(data >> 9) & 0x3F` inside a 56-step sequence; subsequent reads return `seq[idx++] << 9` (the 6809 sound board also maps 43 bytes of hidden RAM at `0xFB9C..0xFBC6`).
- **MK2 T-Unit (`mk2`) security PAL** (**single-source (MAME)** [TM 165–185, 456–467]): **MK2 does not use a PIC16C57.** Its PAL decodes seven sparse TMS34010 windows: writes to `0x00F2_0C60..7F` or `0x00F4_2820..3F` store a 16-bit latch; reads at `0x01A1_90E0..FF` and `0x01A3_D0C0..FF` return the latch; reads at `0x01A1_91C0..DF` return `latch >> 1`; reads at `0x01D9_D1E0..FF` and `0x01DE_F920..3F` return constant `0x0002` (`U-6482`).
- **MK2 cabinet inputs** (**single-source (MAME)** [T1 182–255]): `IN0` matches MK1 (8-way stick + HP/Block/HK per player); `IN1` moves Volume Down/Up to bits `11..12` and removes extra attack buttons; `IN2` (`0x0160_0020`) holds the 6-button extra harness (`0..2`: P1 LP/LK/Block 2; `4..6`: P2 LP/LK/Block 2).

### 4.4 Midway DCS Sound Board (`crates/top-adsp21xx` + `crates/top-dcs`)

**Official** [ADSP §§1–8], **single-source (MAME)** [D 267–330, 476–599, 755–939, 1456–2094]. Detailed DCS specifications are also shared with the [Killer Instinct](../killer-instinct/README.md#5-dcs-sound-computer) and [Midway Zeus](../midway-zeus/README.md#6-dcs-and-dcs2) research documents so all Midway arcade boards share one ADSP-21xx core and DCS glue contract.

- **DSP Core (`ADSP-2105` @ 10.000 MHz)**: 16-bit fixed-point Harvard DSP executing one 24-bit instruction per 100 ns cycle (10 MIPS). Contains:
  - Computational units: 16-bit ALU (`AX0/1`, `AY0/1`, `AR`, `AF`), 16×16→40-bit MAC (`MX0/1`, `MY0/1`, `MR2/1/0`, `MF`), 32-bit Barrel Shifter (`SI`, `SE`, `SR1/0`, `SB`), each with primary and secondary (background) register sets.
  - Two Data Address Generators (`DAG1`: `I0..I3`, `M0..M3`, `L0..L3`, supporting modulo circular buffers and bit-reverse; `DAG2`: `I4..I7`, `M4..M7`, `L4..L7`, accessing PM).
  - Program Sequencer: 14-bit `PC`, 16-level PC stack, 4-level loop/counter stacks (`CNTR`) for zero-overhead `DO ... UNTIL` loops, 4-level status stack (`ASTAT`, `MSTAT`, `IMASK`, `ICNTL`, `IFC`).
  - On-chip peripherals at DM `0x3FE0..0x3FFF`: **SPORT1** (serial port + autobuffer DMA at `0x3FEF..0x3FF2`), programmable **Timer** (`TCOUNT`/`TPERIOD`/`TSCALE` at `0x3FFB..0x3FFD`), wait-state control (`0x3FFE`), and System Control (`0x3FFF`: bit 11 SPORT1 enable, bit 9 software boot force).
- **DCS 2K (MK2 T-Unit) vs DCS 8K (MK3/UMK3 Wolf Unit) memory maps**:

| Space & Word Range | DCS 2K (MK2 T-Unit) | DCS 8K (MK3 / UMK3 Wolf Unit) |
|---|---|---|
| PM `0x0000..0x03FF` | 1,024 × 24-bit internal Program RAM (boot destination) | Same (1,024 × 24-bit internal PM) |
| PM `0x0800..0x1FFF` | 2,048 × 24-bit external SRAM mirrored 3× (`0x0800`, `0x1000`, `0x1800`) | 6,144 × 24-bit external SRAM (linear, unmirrored) |
| PM `0x3000..0x3003` | Unmapped | Secondary host latch read/write (`U-6473`) |
| DM `0x0000..0x07FF` | Shared with external PM SRAM bits `23:8` (mirrored across `0x0000..0x1FFF`) | **2,048 × 16-bit private DM SRAM** (separate from PM) |
| DM `0x0800..0x1FFF` | Mirror of 2K shared external SRAM | Shared with external PM SRAM bits `23:8` (stores preserve PM bits `7:0`) |
| DM `0x2000..0x2FFF` | 4,096-word banked sound ROM aperture (`U2..U7`, low byte of each word) | 4,096-word banked sound ROM aperture (`U2..U5`, low byte of each word) |
| DM `0x3000..0x33FF` | Write ROM bank selector (bits `10:0`) | Narrower decode at `0x3000` only |
| DM `0x3400..0x37FF` | Read host command (auto-clears `IRQ2`) / Write host reply | Narrower decode at `0x3400..0x3403` |
| DM `0x3800..0x39FF` | 512 × 16-bit internal Data RAM | Same (512 × 16-bit internal DM) |
| DM `0x3FE0..0x3FFF` | On-chip ADSP-2105 control registers | Same |

- **Bootloader & ROM paging**: Reset selects ROM page 0, clears latches/IRQs, and boots internal PM from low bytes of successive ROM words in 4-byte groups: bytes 0..2 form one big-endian 24-bit PM instruction; byte 3 of the first group gives `(8-word_group_count - 1)`. Software reboot via `SYSCTL` bit 9 boots from the currently selected bank.
- **SPORT1 autobuffer DMA → AD1851 mono DAC**: With `SYSCTL` bit 11 and SPORT1 transmit autobuffer (`0x3FEF` bit 1) enabled, SPORT1 fetches signed 16-bit mono samples from DM using the selected DAG index/modify/length registers, wraps circularly, and raises `IRQ1` on buffer wrap. Internal serial clock divider `SCLKDIV` (`0x3FF1`) yields $f_{\text{sample}} = 10\text{ MHz} / (32 \times (\text{SCLKDIV} + 1))$; divider `9` gives **31,250 Hz** mono output to the `AD1851` DAC (exact wrap/DAC phase is `U-6474`, shared with `U-6331`).
- **Host handshake**: Writing a command byte sets the input-full flag and asserts ADSP `IRQ2` (vector `PM 0x0004`). DSP reading the latch auto-acknowledges and clears `IRQ2`. DSP writing the reply latch sets output-full. Host polls status (`0x01D0_0000` shifted `>> 4` on T-Unit; I/O port 4 low bits on Wolf Unit).

---

## 5. Midway Wolf Unit (`mk3` & `umk3` — *Mortal Kombat 3* / *UMK3*, 1995)

### 5.1 TMS34010 bit-address memory map & differences from T-Unit

**Single-source (MAME)** [W1 106–125], [W3 20–140, 310–394], [TV 331–354].

| Bit Address Range | Size (bytes) | Access | Device / Differences vs T-Unit |
|---|---:|---|---|
| `0x0000_0000..0x003F_FFFF` | 512 KiB window | R/W | Dual-banked VRAM (1 MiB physical; bank select moved to Wolf control **bit 11**) |
| `0x0100_0000..0x013F_FFFF` | 512 KiB | R/W | Main DRAM |
| `0x0140_0000..0x0145_FFFF` | **48 KiB** | R/W | Battery-backed CMOS SRAM (**3× T-Unit**; strictly requires one-shot write-enable arm) |
| `0x0148_0000..0x014F_FFFF` | — | W | CMOS write-enable arm |
| `0x0160_0000..0x0160_001F` | 16-bit | R/W | **`PIC16C57` (`U64`) security port** (read: `PORTB` 8-bit data; write at offset 0 low byte: bits `3:0` → `PORTA`, bit `4` → `PORTC.7` clock) |
| `0x0168_0000..0x0168_001F` | 16-bit | R/W | **DCS 8K sound data port** (read: DCS reply low byte; write at offset 0 low byte: command byte — reset moved to I/O reg 1 bit 4) |
| `0x0180_0000..0x0187_FFFF` | 8 × 16-bit slots | R/W | **General I/O ASIC / FPGA block** (supports 16-entry shuffle table; identity mapping on MK3/UMK3): Read `0..3` = `IN0`, `IN1`, `DSW`, `IN2`; Read `4` = `(pic_status << 12) \| dcs_status`. Write `1`: bit `4` active-high DCS reset (`~bit4` to active-low DCS reset), bit `5` active-low PIC reset; Write `3`: watchdog kick (`U-6481`). |
| `0x0188_0000..0x018F_FFFF` | 64 KiB (32K words) | R/W | Palette RAM (32,768 × xRGB555 — moved from `0x0180_0000` to make room for I/O block) |
| `0x01A0_0000..0x01A0_00FF` | 32 B (16 words) | R/W | **DMA2** registers (mirrored at `0x01A8_0000..0x01A8_00FF`; `gfx_rom_large = true`) |
| `0x01B0_0000..0x01B0_001F` | 16-bit | R/W | **Wolf Unit control register** (readable unlike T-Unit): bits `9:8` select 4 × 8 MiB GFX ROM banks (`bank * 0x800000`), bit `11` selects VRAM bank (`U-6463`), bit `2` periodic toggle |
| `0x0200_0000..0x06FF_FFFF` | 10 MiB aperture | R | Banked 4-way byte-interleaved GFX ROM (32 MiB total space: 18 MiB populated on `mk3`, 20 MiB with `U114..U117` gap on `umk3`) |
| `0xFF80_0000..0xFFFF_FFFF` | 1 MiB | R | Main TMS34010 program ROM (`U54` even bytes, `U63` odd bytes) |

### 5.2 Wolf Unit cabinet inputs (`mk3`, `umk3`)

**Single-source (MAME)** [W1 131–228]. All switch closures are active-low:

- **`IN0`** (I/O slot 0): Identical to MK1/MK2 (P1 low byte, P2 high byte: Up, Down, Left, Right, High Punch, Block, High Kick).
- **`IN1`** (I/O slot 1): Extra 6-button harness — bits `0..2` P1 Low Punch, Low Kick, **Run**; bits `4..6` P2 Low Punch, Low Kick, **Run**.
- **`DSW`** (I/O slot 2): Low byte = Test Switch (`0`), Counters (`1`), Coinage (`6:2`), Coinage Source (`7`); High byte = Powerup Test (`9`), Bill Validator (`10`), Attract Sound (`12`), Blood (`14`), Violence (`15`).
- **`IN2`** (I/O slot 3): Coin 1/2 (`0..1`), Start 1 (`2`), Slam Tilt (`3`), momentary Test (`4`), Start 2 (`5`), Service 1 (`6`), Coin 3/4 (`7..8`), Volume Down/Up (`11..12`), Coin Door (`13`), Bill Validator (`15`).

### 5.3 Microchip PIC16C57 Security Chip (`crates/top-pic16c5x`)

**Official** [PIC §§2–9], **single-source (MAME)** [W1 72–82, 667–673, 876–880], [IC 224–335], [P5 110–215].

Wolf Unit cabinets fit a **Microchip PIC16C57** microcontroller at socket **`U64`** (clocked at **4.000 MHz** = 8 MHz / 2 → **1.000 MIPS**, 4 oscillator clocks per instruction cycle; branch/call/skip instructions take 2 cycles).

- **Architecture**:
  - **Program memory**: 12-bit instruction words, `2,048 × 12` on PIC16C57 (`0x000..0x7FF`, four 512-word pages selected by `STATUS` bits `6:5` `PA1:PA0` on `CALL`/`GOTO`; smaller family members PIC16C54/55 have `512 × 12`, PIC16C56 `1,024 × 12`). Reset vector is `0x7FF` (top of program memory).
  - **Hardware stack**: 2-level 11-bit call stack (push on `CALL`, pop on `RETLW`; no interrupts on baseline 12-bit PIC16C5x).
  - **Data memory (File Registers)**: `72 × 8`-bit general-purpose RAM across four 32-byte banks (`FSR` bits `6:5` select bank): `0x00` `INDF` (indirect via `FSR`), `0x01` `TMR0`/`RTCC`, `0x02` `PCL`, `0x03` `STATUS` (`PA1:PA0`, `/TO`, `/PD`, `Z`, `DC`, `C`), `0x04` `FSR`, `0x05` `PORTA` (4-bit `RA3:RA0`), `0x06` `PORTB` (8-bit `RB7:RB0`), `0x07` `PORTC` (8-bit `RC7:RC0`), `0x08..0x0F` shared global RAM across all 4 banks, `0x10..0x1F` / `0x30..0x3F` / `0x50..0x5F` / `0x70..0x7F` banked RAM (4 × 16 = 64 bytes + 8 shared = 72 bytes).
  - **Special write-only control registers**: `OPTION` (via `OPTION` instruction: `T0CS`, `T0SE`, `PSA`, `PS2:PS0` prescaler assigned to either `TMR0` or `WDT`) and `TRISA`/`TRISB`/`TRISC` (via `TRIS 5/6/7` instructions; `1` = input/high-Z, `0` = output).
  - **33-instruction baseline 12-bit ISA**: Byte-oriented (`ADDWF`, `ANDWF`, `CLRF`, `CLRW`, `COMF`, `DECF`, `DECFSZ`, `INCF`, `INCFSZ`, `IORWF`, `MOVF`, `MOVWF`, `NOP`, `RLF`, `RRF`, `SUBWF`, `SWAPF`, `XORWF`), bit-oriented (`BCF`, `BSF`, `BTFSC`, `BTFSS`), and literal/control (`ANDLW`, `CALL`, `CLRWDT`, `GOTO`, `IORLW`, `MOVLW`, `OPTION`, `RETLW`, `SLEEP`, `TRIS`, `XORLW`).
- **Midway Wolf Unit `U64` electrical wiring**:
  - `PORTA` (`RA3:RA0`, input): 4-bit host command nibble written to TMS34010 `0x0160_0000` bits `3:0` (command `0` clocks out the 16-byte serial-number/game-ID stream; non-zero commands echo/test).
  - `PORTB` (`RB7:RB0`, output): 8-bit response byte read by TMS34010 at `0x0160_0000`.
  - `PORTC` bit 7 (`RC7`, input): host strobe/clock written via TMS34010 `0x0160_0000` bit 4.
  - `PORTC` bit 6 (`RC6`, output): status/ready output surfaced on Wolf Unit I/O port 4 bit 12 (`status << 12`).
  - `PORTC` bits 2:1: optional `MK41T56N` I²C RTC data/clock lines (not fitted on MK3/UMK3).
  - `/MCLR` (reset): driven by Wolf Unit I/O control register 1 bit 5 (active low; PIC stays halted while `0` and boots from `0x7FF` on `0 → 1` rising edge, `U-6484`).
- **Zero-bypass policy & dump status**:
  - **`umk3`** (`umk3`, `umk3r11`, `umk3r10`): Dumped `U64` PIC16C57 image **`463_mk3_ultimate.u64`** (4,105 bytes / `0x1009`, CRC32 `4F425218`, SHA-1 `7f26045ed2c9ca94fadcb673ce10f28208aa720e`) executes directly on `crates/top-pic16c5x` with zero bypasses. (Note: the 4,105-byte raw dump carries 2,048 × 16-bit little-endian masked 12-bit instruction words plus 9 trailing programmer/config bytes; exact handling of the trailing 9 bytes is `U-6485`.)
  - **`mk3`** (`mk3`, `mk3r20`, `mk3r10`, `mk3p40`): At pinned MAME commit `7713cf71`, the original `mk3` `U64` PIC16C57 ROM remains undumped; MAME substitutes a serial-number simulation (`midway_serial_pic`, development prefix `528` / game prefix `439`). Under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and [HACKS.md](../../process/HACKS.md), Exact mode executes only verified PIC firmware; `mk3` without a dumped `U64` image is tracked in `U-6480` and refuses Exact boot unless a verified `U64` dump is supplied (any optional non-Exact substitute would require a separate registered hack entry and distinct identity).

---

## 6. Scope Note — *Mortal Kombat 4* (Midway Zeus 3D)

*Mortal Kombat 4* (1997, `mk4`) does **not** belong to the TMS34010 Y/T/Wolf Unit architecture. It runs on **Midway Zeus 1** (assembly `A-21113`): a **TI TMS320C32** 32-bit floating-point DSP main CPU, a custom **Midway Zeus 1** 3D geometry/rasterizer ASIC with 8 MiB wave store and 2 MiB colour/depth buffer, a **Midway I/O ASIC**, and **stereo ROM-based DCS2** on an **ADSP-2104 @ 16 MHz**.

MK4 is already specified under its own dedicated arcade research track:
- Hardware specification: [docs/research/midway-zeus/README.md](../midway-zeus/README.md)
- Implementation plan: [docs/research/midway-zeus/plan.md](../midway-zeus/plan.md)
- Reserved unknown range: `U-6340..U-6389`

The sole silicon reuse bridge between `midway-mk` and `midway-zeus` (plus `killer-instinct`) is the shared **ADSP-21xx / DCS** sound family (`ADSP-2105` mono 2K/8K here vs `ADSP-2104` stereo DCS2 on Zeus) and the **PIC16C57** microcontroller core (`crates/top-pic16c5x`).

---

## 7. Behaviour and Quirks

1. **MK1 spans two boards** (§1, §§3–4): `mkla4` (rev 4.0) is **Y-Unit** (48 MHz, 6-bpp planar-unpacked ROMs, DMA v1, hardware auto-erase, `P5C090` PAL), while `mk` (rev 5.0) is **T-Unit** (50 MHz, 4-way byte-interleaved ROMs, DMA2, no auto-erase, T-Unit sequence PAL), yet both share identical Williams ADPCM sound ROMs (`U3`, `U12`, `U13`).
2. **VRAM dual-bank split** (§§3.2, 4.1, 5.1): CPU writes to VRAM with the video bank select bit high store pixel data into the low byte and implicitly copy `DMA_PALETTE` into the high byte; writes with the bank bit low modify only the upper palette byte. The control bit lives at bit 5 on Y/T-Unit and moves to **bit 11** on Wolf Unit.
3. **DMA2 register 0 readback & clip banking** (§4.2): Reading DMA2 offset 0 returns `DMA_COMMAND` (register 1) rather than `DMA_LRSKIP`. Writing `DMA_CONFIG` bit 5 switches offsets 12 and 13 between left/right and top/bottom clip registers.
4. **UMK3 palette circular-buffer sensitivity** (§2.4): Accurate 256-byte TMS34010 instruction-cache miss timing is required so UMK3's 17-entry palette update ring does not overflow between `DPYINT` interrupts; no per-title cycle-penalty hack is permitted.
5. **No PIC16C57 on MK2; real PIC16C57 on Wolf Unit** (§§4.3, 5.3): MK2 uses a sparse T-Unit security PAL, whereas MK3/UMK3 wire a 4 MHz PIC16C57 at `U64`. Reading the PIC port never synthesizes serial digits when real firmware is loaded.
6. **DCS 2K vs 8K SRAM aliasing** (§4.4): On MK2 (DCS 2K), DM `0x0000..0x1FFF` aliases a single 2K external SRAM shared with PM `0x0800..0x1FFF`. On MK3/UMK3 (DCS 8K), DM `0x0000..0x07FF` is **private** DM SRAM while `0x0800..0x1FFF` is shared 6K SRAM. DM writes to shared SRAM must preserve PM bits `7:0`.

---

## 8. Target Media Summary (Pinned MAME `7713cf71`)

**Single-source (MAME)** [Y1 2918–2949], [T1 672–806], [W1 710–915]. Facts only (sizes, CRC32, SHA-1, region assembly) under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md#third-party-data-in-the-repository-owner-delegation-2026-12-17) and [ADR-0075 §3](../../adr/0075-arcade-family.md). Full member tables for all parent/clone sets will be generated into `crates/top-arcade/src/romset/midway/` during M1; flagship anchor sockets verified at `7713cf7196a5f412c206117ce2c0d01320e5379f` are listed below:

| Set (Board) | Parent | Region | Assembly & Verified Anchor Members (Size / CRC32 / SHA-1) |
|---|---|---|---|
| **`mkla4`** (Y-Unit, rev 4.0) | `mk` | `MainCpu` (1 MiB) | 16-bit LE byte-interleaved: `u-105` (512 KiB, `29af348f`, `9f8a57606647c5ea056d61aa4ab1232538539fd8`), `u-89` (512 KiB, `1ad76662`, `bee4ab5371f58df799365e73ec0cc02e903f240c`) |
| | | `Graphics` (8 MiB, 6 MiB pop.) | 12 × 512 KiB linear (`u-111..u-114`, `u-95..u-98`, `u-106..u-109`), unpacked as 3 × 2-bit planes → 6-bpp bytes |
| | | `AudioCpu` + `Samples` | `u3` (256 KiB @ `0x10000`, `c615844c`, `5732f9053a5f73b0cc3b0166d7dc4430829d5bc7`); `u12` (256 KiB, `258bd7f9`, `463890b23f17350fb9b8a85897b0777c45bc2d54`) + `u13` (256 KiB, `7b7ec3b6`, `6eec1b90d4a4855f34a7ebfbf93f3358d5627db4`), each reloaded once into 1 MiB |
| **`mk`** (T-Unit, rev 5.0) | none | `MainCpu` (1 MiB) | 16-bit LE byte-interleaved: `uj12` (512 KiB, `f4990bf2`, `796ec84d37c8d20ca36d6439c14dee626fb8481e`), `ug12` (512 KiB, `b06aeac1`, `f66655eeab67c8cf5e496ae42dbae54d6400586f`) |
| | | `Graphics` (12 MiB, 6 MiB pop.) | 12 × 512 KiB, 4-way byte-interleaved (`ug14/uj14/ug19/uj19`, `ug16/uj16/ug20/uj20`, `ug17/uj17/ug22/uj22`) |
| | | `AudioCpu` + `Samples` | Identical hashes to `mkla4` (`u3`, `u12`, `u13`) |
| **`mk2`** (T-Unit, rev L3.1) | none | `MainCpu` (1 MiB) | 16-bit LE byte-interleaved: `uj12` (512 KiB, `cf100a75`, `c5cf739fdb08e311f47794eb93a8d34d4bc11cde`), `ug12` (512 KiB, `582c7dfd`, `f32bd1213ce70f74caa97a2047815cf4baee56b5`) |
| | | `Graphics` (12 MiB) | 12 × 1 MiB, 4-way byte-interleaved (`ug14/uj14/ug19/uj19` .. `ug17/uj17/ug22/uj22`) |
| | | `AudioCpu` / DCS (12 MiB, `0xFF`-erased) | 6 × 512 KiB (`u2..u7`, `Byte16Low`, each reloaded once at `+0x100000` within 2 MiB stride; `u2`: `5f23d71d`, `54c2afef243759e0f3dbe2907edbc4302f5c8bad`) |
| **`mk3`** (Wolf Unit, rev 2.1) | none | `MainCpu` (1 MiB) | 16-bit LE byte-interleaved: `mk321u54.bin` (512 KiB, `9e344401`, `5760b355f0a5c27c9746f33abfdedf4302f1af38`), `mk321u63.bin` (512 KiB, `64d34776`, `d8f09e1e946dc13fec5e9f83fdaf61d4076ba9ea`) |
| | | `Graphics` (32 MiB, 18 MiB pop.) | 16 × 1 MiB (`u133..u118`) + 4 × 512 KiB (`u117..u114`), 4-way byte-interleaved |
| | | `AudioCpu` / DCS (8 MiB, `0xFF`-erased) | 4 × 1 MiB (`u2..u5`, `Byte16Low`, 2 MiB stride; `u2`: `5273436f`, `e1735842a0159eafe79d878d44e3828df9bfa5bb`). PIC `U64` undumped (`U-6480`). |
| **`umk3`** (Wolf Unit, rev 1.2) | none | `MainCpu` (1 MiB) | 16-bit LE byte-interleaved: `u54` (512 KiB, `712b4db6`, `7015a55f3d745c6aeb8630903e2d5cd9554b2766`), `u63` (512 KiB, `6d301faf`, `18a8e29cc3e8ce5cc0e10f8386d43e7f44fd7b75`) |
| | | `Graphics` (32 MiB, 20 MiB pop.) | 16 × 1 MiB (`u133..u118` at `0x0000_0000..0x00FF_FFFF`, `u117..u114` empty) + 4 × 1 MiB (`u113..u110` at `0x0140_0000..0x017F_FFFF`), 4-way byte-interleaved |
| | | `AudioCpu` / DCS + `PIC` | `u2` (1 MiB, `3838cfe5`, `e3d2901f3bae1362742fc6ee0aa31c9f63b4dfa3`) + `u3..u5` shared with `mk3`; `463_mk3_ultimate.u64` (4,105 B, `4f425218`, `7f26045ed2c9ca94fadcb673ce10f28208aa720e`) |

---

## 9. Initial Unknowns List (`U-6450..U-6489`)

Individual `docs/unknowns/U-NNNN-<slug>.md` files will be filed as implementation encounters each boundary; the reserved range in [RANGES.md](../../unknowns/RANGES.md) is partitioned as follows:

| Sub-range | Candidate ID | Component | Open Hardware Question |
|---|---|---|---|
| **TMS34010 CPU** (`U-6450..U-6459`) | `U-6450` | TMS34010 cache & waits | Exact local memory wait-state counts on Y/T/Wolf DRAM, VRAM, and ROM fetches relative to 256-byte cache fills (critical for UMK3's 17-entry palette ring) |
| | `U-6451` | TMS34010 `PIXBLT` / `PMASK` | Exact interrupt-resume granularity (`ST.PB`) and plane-mask interaction with arithmetic `PPOP` modes (`ADDS`/`SUBS`/`MIN`/`MAX`) |
| | `U-6452` | TMS34010 `HCOUNT` / `REFCNT` | Exact cycle-level phase of `HCOUNT`, `DPYINT` pending edge, and `REFCNT` refresh counter |
| **Video & DMA** (`U-6460..U-6469`) | `U-6460` | CRT sync / frame rate | Reconciliation between nominal 8 MHz / (506×289) = 54.7068 Hz and Wolf Unit pin-31 54.5 Hz measurement |
| | `U-6461` | Y-Unit auto-erase | Exact scanline/blanking edge at which Y-Unit hardware auto-erase overwrites the previous row |
| | `U-6462` | DMA v1 / DMA2 timing | Physical pixel-throughput rate, ROM wait cycles, and TMS34010 bus-hold arbitration during active DMA (vs MAME's 41 ns/pixel estimate) |
| | `U-6463` | T/Wolf control register | Undocumented bits of `0x01B0_0000` (notably periodic toggle bit 2 and Wolf VRAM bank bit 11 confirmation) |
| | `U-6464` | DMA2 `DMA_TEST` & `DMA_CONFIG` | Hardware effects of `DMA_TEST` (reg 14) and `DMA_CONFIG` bits 15:6 (zero-detect byte, extra page, destination size) |
| | `U-6465` | DMA2 scaling edge rounding | Exact subpixel rounding/clipping boundary when `SCALE_X`/`SCALE_Y` != `0x0100` with `LRSKIP` and `XFLIP`/`YFLIP` |
| **Sound Boards** (`U-6470..U-6479`) | `U-6470` | Williams ADPCM OKI clock | Physical crystal divider and pin-7 (`SS`) strapping of `OKI MSM6295` on the Williams ADPCM sound PCB |
| | `U-6471` | Williams ADPCM hidden RAM | Physical hardware mechanism behind the 43-byte writable RAM window inside 6809 upper ROM (`0xFB9C..0xFBC6`) |
| | `U-6472` | T-Unit ADPCM status port | Exact hardware signal returned at `0x01D0_0000` on MK1 T-Unit (vs MAME's 128-poll `m_fake_sound_state` counter) |
| | `U-6473` | DCS 8K PM latch `0x3000..0x3003` | Physical decode and purpose of the Wolf Unit DCS 8K program-space latch window |
| | `U-6474` | DCS SPORT1 & DAC phase | First-word latency, wrap IRQ edge, and `AD1851` serial phase (coordinates with `U-6331`) |
| **Security & I/O** (`U-6480..U-6489`) | `U-6480` | MK3 `U64` PIC16C57 dump | Original `mk3` (rev 1.0–2.1) `U64` PIC16C57 ROM remains undumped; needed for Exact execution |
| | `U-6481` | Watchdog timers | Exact watchdog timeout periods, clock sources (EP800 PLD on Y-Unit; `0x01D8_1060` on T-Unit; I/O reg 3 on Wolf Unit), and reset domains |
| | `U-6482` | Y-Unit & T-Unit security PALs | Exact fuse/boolean equations of the Y-Unit `P5C090` (`A-5346-40017`) and T-Unit MK1/MK2 security PALs |
| | `U-6483` | T-Unit CMOS write protection | Whether unarmed T-Unit CMOS writes are physically blocked (Wolf Unit enforces; MAME T-Unit comments out the check) |
| | `U-6484` | Wolf PIC `/MCLR` reset hold | Exact PIC16C57 halt/release timing across I/O reg 1 bit 5 transitions |
| | `U-6485` | PIC16C57 `.u64` config bytes | Exact decoding of the 9 trailing bytes in the 4,105-byte `463_mk3_ultimate.u64` image (configuration fuses / WDT enable / oscillator bits) |

---

## 10. References

### Official silicon & cabinet documentation (`official`)

- **[TI]** Texas Instruments, *TMS34010 User's Guide* (SPVU001A, August 1988), §§2–12 (architecture, status register, 256-byte instruction cache, field extraction, I/O registers `0xC000_0000..0xC000_01FF`, pixel operations & ROPs, shift-register transfers, host interface, interrupts, instruction set).
- **[M6809]** Motorola, *MC6809 / MC6809E 8-Bit Microprocessing Unit Datasheet* and *M6809 Programming Manual* (M6809PM/AD, 1981).
- **[YM]** Yamaha, *YM2151 FM Operator Type-M (OPM) Application Manual*; existing TopEmu chip spec in [`crates/top-ym2151/src/lib.rs`](../../../crates/top-ym2151/src/lib.rs).
- **[OKI]** OKI Semiconductor, *MSM6295 4-Channel Mixing ADPCM Voice Synthesis LSI Datasheet*; existing TopEmu chip spec in [`crates/top-msm6295/src/lib.rs`](../../../crates/top-msm6295/src/lib.rs).
- **[ADSP]** Analog Devices, *ADSP-2100 Family User's Manual* (3rd ed., 1995) and *ADSP-2105 Datasheet* (Harvard PM/DM, ALU/MAC/Shifter, DAG1/2, boot sequencer, SPORT1 autobuffering, timer).
- **[PIC]** Microchip Technology, *PIC16C5X EPROM/ROM-Based 8-Bit CMOS Microcontroller Series Data Sheet* (DS30453D, 1997), §§2–9 (12-bit ISA, PIC16C57 2048×12 ROM & 72×8 banked RAM, TRIS/Ports A/B/C, TMR0/WDT prescaler).
- **[MK-MAN]** Midway Manufacturing Co., *Mortal Kombat* (16-40009-101, 1992), *Mortal Kombat II* (16-40027-101, 1993), and *Mortal Kombat 3* (16-40051-101, 1995) Operations Manuals (JAMMA + extra 6-button/Run harnesses, DIP switch tables, service tests).

### Pinned MAME reference (`single-source (MAME)`)

All source files below are from MAME commit [`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src), paths relative to `src/`:

| Key | File & Cited Lines | Evidence Scope |
|---|---|---|
| **[TS]** | `devices/cpu/tms34010/tms34010.cpp:34–40,121–215,570–595,975–991,1320–1760` | TMS34010 internal map, `ST`, implied `B`-regs, `PPOP` table, I/O register read/write, host interface |
| **[TH]** | `devices/cpu/tms34010/tms34010.h:58–125` | TMS34010 I/O register enum, interrupt bits, SRT/scanline interface |
| **[Y1]** | `mame/williams/midyunit.cpp:35–116,184–235,855–965,1235–1405,2918–2960,3901–3907` | Y-Unit PCB layout, memory maps, clocks, MK1 Y-Unit inputs, `mkla4` ROMs |
| **[YM]** | `mame/williams/midyunit_m.cpp:34–116,232–290,437–465,608–680` | Y-Unit CMOS, `P5C090` protection, 6-bpp ROM unpacking, sound latch |
| **[YV]** | `mame/williams/midyunit_v.cpp:21–33,72–86,106–560` | Y-Unit VRAM banking, SRT, control reg, palette, DMA v1, auto-erase, scanout |
| **[T1]** | `mame/williams/midtunit.cpp:38–255,597–806,1812–1827` | T-Unit memory maps, MK1/MK2 inputs, clocks, `mk`/`mk2` ROMs & drivers |
| **[TM]** | `mame/williams/midtunit_m.cpp:68–185,398–599` | T-Unit CMOS, MK1/MK2 PAL protections, ADPCM & DCS host handlers |
| **[TV]** | `mame/williams/midtunit_v.cpp:235–354,430–810` | T-Unit/Wolf VRAM, control reg, DMA2 registers, scaling, clipping, RLE skip, scanout |
| **[W1]** | `mame/williams/midwunit.cpp:30–228,623–915,1762–1771` | Wolf Unit PCB survey & measured sync, memory map, MK3/UMK3 inputs, `mk3`/`umk3` ROMs |
| **[W3]** | `mame/williams/midwunit_m.cpp:20–215,310–394` | Wolf Unit CMOS, I/O shuffle, UMK3 palette-ring note, PIC & DCS host wiring |
| **[WS]** | `mame/shared/williamssound.cpp:50–60,650–860` | Williams ADPCM sound board (`MC6809E`, `YM2151`, `AD7524`, `OKI MSM6295`, banks, IRQ) |
| **[D]** | `mame/shared/dcs.cpp:267–330,476–599,755–939,1456–2094` | Midway DCS 2K and DCS 8K memory maps, boot loader, latches, SPORT1 autobuffer |
| **[IC]** | `mame/williams/midwayic.cpp:140–335` | Midway serial PIC16C57 wiring (`PORTA`/`B`/`C`) and serial protocol comparison |
| **[P5]** | `devices/cpu/pic16c5x/pic16c5x.cpp:1–215` | PIC16C57 memory maps (`rom_11`, `ram_7_3ports`), prescaler/WDT/RTCC notes |
