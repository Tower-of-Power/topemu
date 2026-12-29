<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Mega Drive-Based Arcade Boards Hardware Research

- 2026-12-29 · Sega System C / C2 (System 14), Sega Mega-Tech, Sega Mega Play · Arcade driver proposals `segac`, `segac2`, `megatech`, `megaplay`
- [Implementation plan and crate reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md)
- Scope covers the three Sega arcade platforms built around the Mega Drive / Genesis `315-5313` VDP and Motorola MC68000 silicon, plus the standalone NEC µPD7759 ADPCM speech synthesizer used on System C2 and other Sega boards.

These three platforms share a common console core yet diverge sharply in board architecture. **System C / C2** strips out the Z80 sound CPU entirely, clocks the 68000 faster (`XL2 / 6`), routes YM3438 FM and (on C2) NEC µPD7759 ADPCM straight onto the 68000 bus, bypasses the VDP's internal 64-entry CRAM in favor of an external 2048-entry 15-bit color RAM driven through an Altera EPM5032 CPLD and Sega `315-5296` I/O chip, and adds per-game `317-xxxx` protection logic. **Mega-Tech** keeps a complete Mega Drive mainboard (including Master System `/M3` compatibility mode) and adds a separate Z80 BIOS/menu controller with two Sony `CXD1095` I/O expanders, up to eight cartridge slots, timed-credit play, and a second SMS VDP (`315-5124` / `315-5246`) driving an upper 9-inch instruction and timer monitor. **Mega Play** keeps the Mega Drive mainboard and Z80 BIOS/CXD1095 control layer across four arcade cartridge slots, drops SMS compatibility and timed play in favor of credit-and-lives arcade gameplay, shares RAM between all three CPUs, and mixes the secondary SMS VDP (`315-5246`) directly onto the single main monitor as a `YS`-keyed text/logo overlay.

## Evidence and limits

Confidence levels follow [docs/process/CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): `hw-measured`, `official`, `consensus`, `single-source`, and `unknown`.

- **T** refers to TopEmu's own audited hardware specifications and crates at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`, which carry the per-claim confidence levels already established for the retail Mega Drive (`315-5313`, MC68000, Z80, YM2612/YM3438, PSG, PBC) and Master System (`315-5124` / `315-5246`). Applying a retail console rule to an arcade board is an **inference** until confirmed on arcade hardware.
- **M** (`MC2`, `MMT`, `MMP`, `MUPD`, `M296`, `MCXD`, `MVDP`, `MMD`) refers to pinned MAME `7713cf7196a5f412c206117ce2c0d01320e5379f`, rated `single-source` unless corroborated by an independent source.
- **F** (`FC2`, `FUPD`) refers to pinned FBNeo `c6e0c6995e71524e90757740645c857257cefd44`. Both FBNeo files explicitly credit MAME's drivers as their base, so agreement between **M** and **F** is **one voice** (`single-source`), never independent `consensus`.
- **N** refers to NEC's µPD7759 datasheet (`official` for pin functions, clock rating, 9-bit DAC, and ROM capacity).
- **S** refers to Sega's operator manuals and period technical documentation where cited (`official` for cabinet/operator-visible contracts).
- **Choice** marks a proposed implementation policy; **unknown** links a ledger entry in [§7](#7-known-unknowns). Addresses, offsets, and bitmasks are hexadecimal. No board, firmware, ROM, or reference emulator was run for this study.

---

## 1. Architectural Delta vs Retail Mega Drive

**T1–T6, MC2, MMT, MMP, MMD (`single-source` for arcade deltas; `consensus`/`hw-measured` where inherited from retail Mega Drive).**

| Subsystem | Retail Mega Drive (NTSC) | System C / C2 (System 14) | Mega-Tech | Mega Play |
|---|---|---|---|---|
| Master crystal | `53.693175 MHz` | `53.693175 MHz` (`XL2`); Print Club `52.867 MHz` | `53.693175 MHz` (NTSC) | `53.693175 MHz` (export NTSC) |
| Main CPU | MC68000 @ `MCLK/7` (`7.670454 MHz`) | MC68000 @ `XL2/6` (`8.9488625 MHz`; Print Club `8.811167 MHz`) | MC68000 @ `MCLK/7` (`7.670454 MHz`) | MC68000 @ `MCLK/7` (`7.670454 MHz`) |
| Sound / Sub CPUs | 1× Z80 @ `MCLK/15` (`3.579545 MHz`) | **None** (68000 drives all sound chips directly) | 2× Z80: MD sound/SMS Z80 + BIOS/menu Z80 (`mtbios`, ~`MCLK/15`) | 2× Z80: MD sound Z80 + BIOS/overlay Z80 (`mtbios`, ~`MCLK/15`) |
| Main VDP | `315-5313` (internal 64×9-bit CRAM) | `315-5313` (internal CRAM bypassed; external 2048×15-bit CRAM via EPM5032 + `315-5242` DAC) | `315-5313` (Mode 5 for MD carts, Mode 4 compatibility for SMS carts) | `315-5313` (Mode 5 only; `YS`-keyed overlay composited over output) |
| Secondary VDP | None | None | `315-5124` / `315-5246` driving **separate 9" menu/timer monitor** | `315-5246` driving **single-screen overlay** (256→1280 vs 320→1280) |
| FM audio | YM2612 (MD1) or integrated YM3438 (MD2) @ `MCLK/7`, stereo | Discrete **YM3438** @ `XL2/7` (`7.670454 MHz`), **left channel only** → mono; IRQ wired to 68000 IPL2 | YM2612 @ `MCLK/7`, stereo | YM2612 / YM3438 @ `MCLK/7`, stereo |
| PSG audio | 1× SN76489-compatible inside `315-5313` | 1× inside `315-5313` (mono mix) | 1× inside `315-5313` + 1× inside secondary SMS VDP | 1× inside `315-5313` + 1× inside secondary SMS VDP |
| ADPCM speech | None | System C: None; **System C2: NEC µPD7759** @ `640 kHz` (`XL1`), 128 KiB banks via `315-5296` Port H | None | None |
| Main RAM / NVRAM | 64 KiB volatile Work RAM, 8 KiB Z80 RAM | 64 KiB **battery-backed** Work RAM (`$E00000–$E0FFFF`) | 64 KiB MD Work RAM, 8 KiB MD/SMS Z80 RAM, 8×4 KiB banked BIOS RAM + 8 KiB BIOS RAM | 64 KiB MD Work RAM, 8 KiB MD Z80 RAM, **shared IC36 RAM at `$A02000–$A03FFF`**, IC3/IC37 BIOS RAM |
| I/O & cabinet | MD 3-port I/O (`$A10001–$A1001F`), 2× DE-9 pads | **Sega `315-5296`** (8 ports A–H), JAMMA edge, 2× 8-bit DIP banks (`SW1`, `SW2`), `$880100` counter/timer | MD 3-port I/O (3-button sticks) + **2× Sony `CXD1095`** (`$6400`, `$6800`), 2× DIP banks, coin/door/alarm/lockout | MD 3-port I/O (P1/P2 Start via BIOS, EXP port handshake) + **2× Sony `CXD1095`** (`$6200`, `$6400`), JAMMA, 3 DIP banks (`SW1–SW3`) |
| Media & slots | Single cartridge slot (up to 4 MiB linear) | Fixed PCB EPROM/Mask ROM (up to 2 MiB 68K + up to 512 KiB µPD7759) | **Up to 8 cartridge slots** (MD or SMS per-cart `/M3` pin + 32 KiB instruction ROM at `$300000`) + 32 KiB BIOS | **Up to 4 cartridge slots** (arcade-modified MD ROM + 32 KiB instruction ROM at `$300000`) + 128 KiB BIOS |
| Protection / PLDs | Optional TMSS (`$A14000`) on later boards | Per-game `317-xxxx` / EPM5032 protection + palette mapper; `315-5393/5394/5395` PALs | None (cart ID in instruction ROM) | 6 board PLDs (`315-5661`, `315-5653`, `315-5651`, `315-5349A`, `315-5654`, `315-5655`) |
| Credit model | Home console | Standard arcade credit/lives | **Timed-credit play** (PlayChoice-10 style countdown; BIOS resets slot on timeout) | Standard arcade credit/lives with per-stage arcade timers |

---

## 2. Sega System C and System C2 (System 14)

### 2.1 Board revisions and clocks

**MC2 7–95, 179–185, 1944–2030 (`single-source`).** Contemporary manuals for *Columns* and *Bloxeed* (USA) refer to the hardware as **System 14**; Sega's internal board numbers include `171-5880B` (System C, e.g., *Bloxeed* USA, *Columns*) and `171-5992A` (System C2, e.g., *Puyo Puyo*). The primary structural distinction between System C and System C2 is the population of the **NEC µPD7759** speech chip, its `640 kHz` oscillator (`XL1`), and its external sample ROM (`IC4`) on System C2.

| Signal / Chip | Standard System C / C2 | Print Club (Atlus C2 variant) | Confidence |
|---|---|---|---|
| Master oscillator `XL2` | `53,693,175 Hz` | `52,867,000 Hz` (camera genlock) | `single-source` (MC2 179–183, 66–95) |
| MC68000 main CPU | `XL2 / 6` = `8,948,862.5 Hz` | `XL2 / 6` = `8,811,166.7 Hz` | `single-source` (MC2 1947, 2029; U-6080) |
| `315-5313` VDP | `XL2` (`53,693,175 Hz`), NTSC 262 lines | `XL2` (`52,867,000 Hz`) | `single-source` (MC2 1963–1982; U-6080) |
| VDP internal SN76489 PSG | `XL2 / 15` = `3,579,545 Hz` | `XL2 / 15` = `3,524,466.7 Hz` | `inference` from `315-5313` (T4) |
| Yamaha YM3438 (OPN2C) | `XL2 / 7` = `7,670,453.6 Hz` | `XL2 / 7` = `7,552,428.6 Hz` | `single-source` (MC2 1989; U-6080) |
| Sega `315-5296` I/O | `XL2 / 6` (divider unconfirmed) | `XL2 / 6` (unconfirmed) | `single-source` (MC2 1953; U-6080) |
| NEC µPD7759 (C2 only) | `XL1` = `640,000 Hz` | `XL1` = `640,000 Hz` | `single-source` (MC2 179, 2003) / `official` nominal (N) |

Print Club PCBs also mount the `315-5242` DAC on a riser (`837-7694` with two `74LS273` latches), rotate `CN4` 180° for a `TC82C55AM` I/O daughterboard (`839-0805`), and add an RGB camera multiplexer/encoder board (`837-10507-01`) (MC2 66–95, `single-source`).

### 2.2 68000 memory map and interrupts

**MC2 766–784, 1882–1932 (`single-source`).** All 8-bit peripheral registers sit on the lower data lane (`D7–D0`, odd byte addresses).

| 68000 range | Mirror mask | Lane / Access | Function |
|---|---|---|---|
| `$000000–$1FFFFF` | — | 16-bit R | Program / data ROM (up to 2 MiB across `IC31–IC34`, byte-interleaved high=even/low=odd) |
| `$800000–$800001` | `$13FDFE` | Low byte R/W | Protection chip (`317-xxxx` / EPM5032): read 4-bit response (`D7–D4 = 1`); write selects BG/SP palette bases and steps protection FIFO (§2.5) |
| `$800200–$800201` | `$13FDFE` | Low byte W | Board control latch (`D3–D0`): bit 0 = display blank (`0` enabled, `1` disabled); bit 1 = protection reset (active low); bit 2 = alternate palette swizzle (active low) |
| `$840000–$84001F` | `$13FEE0` | Low byte R/W | Sega `315-5296` I/O controller (§2.6) |
| `$840100–$840107` | `$13FEF8` | Low byte R/W | Yamaha YM3438 FM synthesizer (offsets 0–3: Part I addr/data, Part II addr/data) |
| `$880000–$880001` | `$13FEFE` | Low byte W | **System C2 only:** NEC µPD7759 sample trigger (latches data byte and pulses `/ST` low→high) |
| `$880100–$880101` | `$13FEFE` | Low byte W | Counter / game-timer I/O (`$00..$1E` command nibble + bit 0 value); on *Puyo Puyo 2* CN4 link daughterboard also maps `$880101–$880131` (MC2 100–145, 703–740) |
| `$8C0000–$8C0FFF` | `$13F000` | 16-bit R/W | External 2048-entry 15-bit palette RAM (512-word window per active bank selected by `315-5296` Port H bits 1:0; §2.3) |
| `$C00000–$C0001F` | `$18FF00` | 16-bit R/W | `315-5313` VDP data/control/HV counter and internal SN76489 PSG (`$C00011`) |
| `$E00000–$E0FFFF` | `$1F0000` | 16-bit R/W | 64 KiB battery-backed Work RAM (`nvram`; *Borench* `borencha` expects `$FF` cold fill, MC2 1951; U-6083) |

**Interrupt routing (MC2 1882–1932, `single-source`, U-6080).** All interrupts use 68000 autovectors (`/VPA`):

- **Level 6 (Vector 30):** Driven by the VDP's **Z80-INT** line (the one-scanline vertical-blank pulse that feeds the Z80 on a retail Mega Drive), NOT the standard 68000 V-INT output. The normal V-INT callback is disconnected in MAME (`MC2 1889–1900`), and IACK vector 30 does not clear the VDP's 68K V-INT latch (`MC2 1922–1926`).
- **Level 4 (Vector 28):** Driven by VDP H-INT as on a retail Mega Drive, with IACK vector 28 acknowledging the VDP interrupt (`MC2 1902–1918`).
- **Level 2 (Vector 26):** Driven by the **YM3438** timer `/IRQ` output (`MC2 1882–1886, 1990`). External VDP `IE2` / `IPL0` wiring remains unverified (`MC2 1911`, U-6080).

### 2.3 External palette RAM and video pipeline

**MC2 440–577, 1810–1875; MVDP 2159–2225; FC2 4–11 (`single-source`, U-6081).** Unlike a retail Mega Drive, System C / C2 does **not** use the `315-5313`'s internal 64×9-bit CRAM or on-die RGB DAC. Instead, the board taps the VDP's digital pixel-bus output pins (`COLOR[5:0]`, `SPA/B` sprite-vs-background indicator, and shadow/highlight mode) and feeds them through an **Altera EPM5032** CPLD into a **2048 × 16-bit** external static palette RAM and a **Sega `315-5242`** 15-bit video DAC.

**Color word format (MC2 448–485):** Each 16-bit entry in `$8C0000–$8C0FFF` stores 15-bit RGB555 in Sega System 16 / System 18 LSB-in-high-bits layout:

```text
Bit:  15   14   13   12 | 11 10  9  8 |  7  6  5  4 |  3  2  1  0
      --   B0   G0   R0 | B4 B3 B2 B1 | G4 G3 G2 G1 | R4 R3 R2 R1
```

- Red 5-bit = `((word << 1) & 0x1E) | ((word >> 12) & 1)`
- Green 5-bit = `((word >> 3) & 0x1E) | ((word >> 13) & 1)`
- Blue 5-bit = `((word >> 7) & 0x1E) | ((word >> 14) & 1)`

**11-bit palette index formation (MC2 520–577):** The 2048 entries are divided into four 512-entry banks (`palbank` = `315-5296` Port H bits 1:0). In normal mode (`$800200` bit 2 = `1`):

```text
Bits 10–9 : 315-5296 Port H bits 1:0  (A10–A9 of palette RAM; also banks CPU window at $8C0000)
Bit  8    : SPA/B from 315-5313       (0 = background/backdrop, 1 = sprite)
Bits 7–6  : BG or SP palette base     (from $800000 write: D1–D0 for BG, D3–D2 for SP)
Bits 5–4  : VDP palette line          (2-bit palette select from nametable/sprite word)
Bits 3–0  : VDP color index           (4-bit pixel nibble from VDP)
```

**Alternate palette swizzle mode (MC2 459–475, 558–576, 636–639):** Clearing bit 2 of `$800200` activates an EPM5032 address permutation used by *Ribbit!* and *Twin Squash*. Both CPU palette RAM reads/writes at `$8C0000` (512-word offset `o`) and the EPM5032 display lookup swizzle bits 8–5 (inverting bit 6 on CPU/BG access and bits 8 and 6 on sprite lookup). Exact gate equations of the EPM5032 and whether shadow/highlight affects sprites differently from backgrounds remain `single-source` (U-6081).

**Shadow/highlight on `315-5242` (MC2 487–498, 1830–1871):** MAME models shadow as `c >> 1` and highlight as `(c >> 1) | 0x10` (note its explicit comment asking how C2 actually computes highlight, `MC2 493`). Unlike the Mega Drive's 17-tap non-linear on-die DAC (`T2`), the `315-5242` is a separate discrete/hybrid DAC whose exact shadow/highlight analog resistor-network transfer curve is unmeasured (U-6081).

**Display blanking & sprite-masking note:** Bit 0 of `$800200` blanks the external video output when set to `1` (used by *Bloxeed* during tile updates, `MC2 622–632`). FBNeo (`FC2 4–11`) also notes a divergence regarding `X == 0` sprite masking on *Ribbit!*, highlighting why accurate `315-5313` digital bus capture must be tested against real C2 hardware (U-6081).

### 2.4 Sound subsystem

**MC2 415–437, 583–619, 1985–2005 (`single-source`).** System C / C2 outputs **mono** audio to the JAMMA speaker amplifier (`TDA1518BQ`):

1. **Yamaha YM3438 (OPN2C)** at `$840100–$840107` (odd bytes), clocked at `XL2 / 7` (`7.670454 MHz`). Only the **left** channel (`output 0`) is wired to the mono mixer; the right channel is unconnected (`MC2 1991–1992`). Timer IRQ drives 68000 IPL2.
2. **SN76489-compatible PSG** integrated inside the `315-5313` VDP at `$C00011`, clocked at `XL2 / 15` (`3.579545 MHz`), routed to mono.
3. **NEC µPD7759** (System C2 only), clocked at `XL1 = 640 kHz`, running in **standalone (master) mode** (`MD = 1`). Writing a byte to `$880000` loads the sample number and pulses `/ST` low→high (`MC2 430–435`). `315-5296` Port H bits 3:2 drive sample ROM `A18:A17` (supporting 128 KiB, 256 KiB, or 512 KiB ROMs in `IC4`, up to four 128 KiB banks); `315-5296` `CNT1` drives `/RESET`; `315-5296` Port C bit 6 reads `/BUSY` (high when idle, low when playing) (`MC2 585–619, 2000`).
4. `315-5296` Port D bit 6 drives the `MUTE` pin of the `TDA1518BQ` amplifier (`MC2 595`; exact analog balance and mute transient are U-6084).

### 2.5 Protection and security interface

**MC2 17–64, 646–700 (`single-source`, U-6082).** Nearly every System C / C2 title except Japanese *Bloxeed* (and bootlegs) includes a custom protection EPLD/ASIC (`317-0140`, `317-0149`, `317-0160`, `317-0172`, `317-0173`, `317-0178`, `317-0193`, `317-0203`, `317-0211`, `317-0218`, `317-0219`, `317-0221`, `317-0223`, `317-0224`, `317-0228`, `317-5030`, packaged as Altera EPM5032 / EPM4032DC at `IC27`).

Observable bus protocol at `$800000` (low byte):

- **Write (`data`):**
  1. Updates `bg_palbase = data & 0x03` and `sp_palbase = (data >> 2) & 0x03` immediately.
  2. Computes an 8-bit query index `(prev_write_nibble << 4) | prev_read_nibble`, latches `prev_write_nibble = data & 0x0F`, and evaluates the per-chip 4-bit response `prev_read_nibble = f(index)`.
- **Read:** Returns `0xF0 | prev_read_nibble`.
- **Reset:** Clearing bit 1 of `$800200` resets both `prev_write_nibble` and `prev_read_nibble` to `0`.

Per `docs/process/CLEAN-ROOM.md`, this spec defines the observable hardware interface only and omits proprietary per-game response tables. For *Poto Poto* (`317-0218`) and *Puyo Puyo 2* (`317-0228`), MAME notes that the 256×4-bit model required special workarounds (`MC2 50–53`, U-6082).

### 2.6 Sega `315-5296` I/O controller, JAMMA inputs, and DIP switches

**M296 1–169, MC2 580–619, 800–855, 1953–1961 (`single-source`).** The Sega `315-5296` is a 100-pin QFP I/O controller also used on System 18, System 24, and Model 1/2. Mapped at `$840000–$84001F` (odd byte offsets `$00–$0F`, with `$10–$1F` unused and `$20–$3F` asserting `/FMCS` externally):

| Offset | R/W | Function on `315-5296` | System C / C2 Board Wiring |
|---|---|---|---|
| `$00` | R/W | Port A | **P1 JAMMA controls** (active-low): bit 0–2 = B1–B3, bit 4 = Down, bit 5 = Up, bit 6 = Right, bit 7 = Left (or dial/wheel on *Twin Squash* / *Waku Waku*) |
| `$01` | R/W | Port B | **P2 JAMMA controls** (same bit layout as Port A) |
| `$02` | R/W | Port C | Input: bit 7 = `MB3773P` `/RESET` pin 1; **bit 6 = µPD7759 `/BUSY`** (`1` = idle on C2, tied high on C) |
| `$03` | R/W | Port D | Output: bit 7 = JP15 watchdog clock control; bit 6 = `TDA1518BQ` amp MUTE; bits 5–4 = CN2 pins 10–11; bits 3–2 = Coin Lockout 2/1 (CN1 K/9); bits 1–0 = Coin Meter 2/1 (CN1 J/8) |
| `$04` | R/W | Port E | **Service / Coin / Start** (active-low): bit 0 = Coin 1, bit 1 = Coin 2, bit 2 = Test, bit 3 = Service 1, bit 4 = P1 Start, bit 5 = P2 Start, bits 6–7 = aux (*Twin Squash* P1/P2 B1) |
| `$05` | R/W | Port F | **DIP Switch Bank 1 (`SW1`)** — standard Sega coinage (active-low) |
| `$06` | R/W | Port G | **DIP Switch Bank 2 (`SW2`)** — game options (active-low: cabinet, demo sound, difficulty, lives, Megalo 50 seat) |
| `$07` | R/W | Port H | Output: bits 7–6 = CN4 A19/B19; **bits 3–2 = µPD7759 ROM A18/A17**; **bits 1–0 = Palette RAM A10/A9** |
| `$08–$0B` | R | Security ID | Fixed ASCII bytes `'S'`, `'E'`, `'G'`, `'A'` (`$53, $45, $47, $41`) |
| `$0C`, `$0E` | R / W(`$0E`) | `CNT` register | Bits 2–0 = `CNT0–2` outputs (`CNT1` → µPD7759 `/RESET` on C2); bit 3 = `CNT2` clock mode; bits 5–4 = `CNT2` divider; bits 7–6 = `CKOT` divider (not fully verified, U-6083) |
| `$0D`, `$0F` | R / W(`$0F`) | Port Direction (`DDR`) | 1 bit per port A–H (`0` = input, `1` = output; reset to `0`). Writing an output port latches data; reading an output port returns its latch. *Thunder Force AC* JP prototype (`tfrceacjpb`) writes `$58` erroneously and relies on a hardware direction override (`MC2 2009`, U-6083). |

### 2.7 Representative System C / C2 titles

**MC2 17–48, 2040–2620 (`single-source`).**

| Title | Set(s) | Board | Protection IC | 68K ROM | µPD7759 ROM | Notable Hardware / Test Value |
|---|---|---|---|---:|---:|---|
| *Bloxeed* | `bloxeedc` / `bloxeedu` | System C | None (JP) / `317-0140` (US) | 512 KiB | None | **Cleanest bring-up target**: `bloxeedc` needs zero protection and zero µPD7759; exercises `$800200` display-blank bit |
| *Columns* | `columns`, `columnsu`, `columnsj` | System C | `317-0149` | 256 KiB | None | First protected System C title; 1-button JAMMA, cocktail DIP |
| *Borench* | `borench`, `borencha`, `borenchj` | System C2 | `317-0173` | 512 KiB | 128 KiB | Early System C2; `borencha` exposes cold `$FF` Work RAM / NVRAM assumption |
| *Thunder Force AC* | `tfrceac`, `tfrceacj` | System C2 | `317-0172` | 1 MiB (split `$000000` + `$100000`) | 256 KiB (2 banks) | 3-button shooter; exercises 2-bank µPD7759 Port H banking, YM3438 FM, heavy H-INT/scroll/sprites |
| *Puyo Puyo* | `puyo` (plus *Puyo Puyo 2* `puyopuy2`) | System C2 | `317-0203` / `317-0228` | 512 KiB / 1 MiB | 256 KiB / 512 KiB (4 banks) | *Puyo Puyo* tests memory check & Megalo 50 DIP; *Puyo Puyo 2* exercises 4-bank µPD7759 and probes CN4 `PUYO2Z80` link at `$880101–$880131` |
| *Ichidant-R* | `ichir`, `ichirj`, `ichirk` | System C2 | `317-0224` | 2 MiB | 512 KiB (4 banks) | Full 2 MiB 68K + 512 KiB 4-bank µPD7759 stress test; also tests `counter_timer_w` |
| *Ribbit!* / *Twin Squash* | `ribbit`, `twinsqua` | System C2 | `317-0178` / `317-0193` | 512 KiB–1 MiB | 128–512 KiB | Exercises `$800200` bit 2 alternate palette swizzle; *Ribbit!* checks µPD7759 sample `#A` timing; *Twin Squash* uses dual rotary dials |

---

## 3. NEC µPD7759 ADPCM Speech Synthesizer (Standalone Shared Chip Assessment)

**N (datasheet, `official`); MUPD 1–730 (`single-source`, corroborated structurally by FUPD which shares MAME lineage).**

### 3.1 Chip architecture and pins

The NEC µPD7759 is a 40-pin CMOS speech synthesis LSI containing a clock divider, an external 17-bit ROM reader (128 KiB address space, up to 256 phrases), a command parser, a 16-state 4-bit ADPCM decoder, and an internal **9-bit current-sink DAC** with a pop-noise suppression circuit (`N`, `official`).

| Pin / Signal | Direction | Function |
|---|---|---|
| `X1`, `X2` | Input | Master ceramic resonator / clock input, nominal **`640 kHz`** (`N`, `official`) |
| `D7–D0` | Input | 8-bit sample-index input (standalone mode) or ADPCM command/data byte input (slave mode) |
| `/ST` | Input | Active-low start strobe (standalone mode: falling edge latches `D7–D0` and begins playback) |
| `/RESET` | Input | Active-low reset (aborts playback, clears state machine, required on external ROM bank switch) |
| `MD` | Input | Mode select: `1` = **Standalone (master)** mode (reads external ROM); `0` = **Slave** mode (host streams bytes on `/DRQ`) |
| `/BUSY` | Output | Active-low busy indicator (`1` = idle, `0` = playing/fetching) |
| `/DRQ` | Output | Data request output (used in slave mode to pace host CPU writes) |
| `A16–A0`, `RD7–RD0`, `/OE` | I/O | 128 KiB external phrase ROM bus (standalone mode only) |
| `DAOUT` | Analog Out | 9-bit signed DAC current-sink output |

### 3.2 Clocking, ROM format, and command stream

**MUPD 24–125, 317–560 (`single-source`, U-6090–U-6092).**

- **Base clock:** `640 kHz` divided by 4 gives a `160 kHz` internal stream rate (`MUPD 31, 211`). Each ADPCM sample holds for `sample_rate × 4` master clocks, where `sample_rate = (ffffff) + 1` (nominal datasheet range `9..=32` → `17.78 kHz` down to `5.00 kHz`; typical speech uses 5, 6, or 8 kHz, `N`).
- **Standalone ROM header (`0x00000`):** Byte 0 = `last_sample` (index of highest valid phrase; requesting `req_sample > last_sample` returns immediately to idle); bytes 1–4 = signature `5A A5 69 55`; bytes `5 + 2*n` and `6 + 2*n` = 16-bit big-endian start address divided by 2 (shifted left by 1 on µPD7759 to form a 17-bit byte address; the first byte at the target offset is skipped as a dummy byte before the first block header, `MUPD 438–475`).
- **Command stream (8-bit aligned):**
  - `0000_0000`: End of phrase (returns to idle once at least one non-zero header has been seen; otherwise treated as a 1-unit silence, `MUPD 495–498`).
  - `00dd_dddd` (`d != 0`): Silence of `1024 × (d + 1)` master clocks (`~1.6 ms` per unit at 640 kHz; resets `sample = 0` and `adpcm_state = 0`; exact hardware base duration is U-6090).
  - `01ff_ffff`: Play 256 nibbles (128 bytes) at divider `(f + 1) × 4` master clocks per nibble.
  - `10ff_ffff nnnn_nnnn`: Play `n + 1` nibbles at divider `(f + 1) × 4` master clocks per nibble (if `n + 1` is odd, the low nibble of the last byte is discarded).
  - `11xx_xrrr`: Repeat the immediately following block `(r + 1)` times (`MUPD 510–516`).
- **Slave mode (`MD = 0`):** Host CPU feeds the exact same header/directory/block byte stream through `D7–D0` in response to `/DRQ` pulses (typically preceded by dummy/table bytes and `0xFF` framing in Sega System 16B / Pico drivers; exact internal FIFO depth and clock pacing are U-6091).

### 3.3 ADPCM decoder and distinction from existing TopEmu codecs

**MUPD 284–318 (`single-source`); compared against `docs/research/shared-audio-decoders.md`.**

The µPD7759 maintains a 4-bit `adpcm_state` (`0..=15`) and a signed 9-bit `sample` accumulator (high nibble first within each byte):

- On each 4-bit signed nibble `c` (`0..=7` positive, `8..=15` negative mirror), `sample` adds `STEP[adpcm_state][c]` from a 16×16 hardware-measured step matrix (maximum magnitude 214 at state 15, nibble 7) and `adpcm_state` adjusts by `[-1, -1, 0, 0, 1, 2, 2, 3]` (for magnitude `0..=7`), clamped to `0..=15`.
- **Distinct from every existing TopEmu ADPCM decoder:** OKI MSM6295 (`top-msm6295`), OKI MSM5205 (`top-pce`), YM2610 ADPCM-A/B (`top-opnb`), IMA/DVI (`top-ima-adpcm`), AICA (`top-aica`), and XA/SPU/BRR all use 49-step or 89-step Dialogic/Yamaha/linear-prediction algorithms. The NEC µPD7759's 16-state matrix + block-command parser + standalone/slave state machine is completely unique and **must not** be merged with any existing codec.

### 3.4 Standalone shared crate verdict: `crates/top-upd7759`

**Recommendation: YES — create a standalone `chip` crate `crates/top-upd7759`** (`layer = "chip"`, `#![no_std]`, `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]`), following the exact architecture of `crates/top-msm6295` (`T8`) and `crates/top-sp0256`.

1. **Broad cross-family reuse:** Beyond Sega System C2, the µPD7759 is used in **Sega System 16B**, **Sega System 18**, **Sega System 24**, **Sega Pico** (a Mega Drive-derived console), plus Konami, Data East, SNK, and Jaleco arcade boards.
2. **Clean hardware contract:** Expose a `Rom` trait (`fn read(&mut self, addr: u32) -> u8`) for standalone mode, `port_w` / `start_w` / `reset_w` / `md_w` / `busy_r` / `drq_r` pin methods, a `Pod` state struct (`schemas/shared.lock`), and deterministic clock-step output emitting signed 9-bit (scaled to `i16`) samples without floating point.

---

## 4. Sega Mega-Tech

### 4.1 Dual-architecture mainboard and SMS compatibility

**MMT 1–65, 320–530, 620–710 (`single-source`).** Released in 1988–1989, Mega-Tech is a multi-cartridge, time-based arcade cabinet built from a standard NTSC Mega Drive mainboard (`MC68000` @ `7.670454 MHz`, `Z80` @ `3.579545 MHz`, `315-5313` VDP, `YM2612` FM, VDP PSG, 3-button I/O) paired with a dedicated Z80 BIOS/menu board and an **8-slot** cartridge backplane.

- **Mega Drive cartridges:** Run natively on the 68000 (`$000000–$2FFFFF` game ROM; `$300000` reserved for the cartridge's 32 KiB instruction ROM read by the BIOS). The MD Z80 acts as the normal Mega Drive sound CPU (`$0000–$1FFF` RAM, `$4000–$4003` YM2612, `$6000` bank, `$7F00–$7FFF` VDP, `$8000–$FFFF` 68K window).
- **Master System cartridges:** Cartridges assert the `/M3` (SMS-mode) connector pin (modeled as `sms_pin` in MAME, `MMT 835–950`; e.g., *Great Golf*, *Out Run*, *Alien Syndrome*, *Shinobi*, *Fantasy Zone*, *After Burner*, *Astro Warrior*, *Great Football*, *Parlour Games*). When an SMS slot is selected, the board holds the 68000 in reset, switches the MD Z80 into Master System compatibility mode (`$0000–$BFFF` Sega standard 16 KiB banked ROM with `$FFFC–$FFFF` mapper writes, `$C000–$DFFF` mirrored to `$E000–$FFFF` 8 KiB RAM, I/O `$40–$7F` HV/PSG, `$80–$BF` VDP Mode 4, `$DC–$DD` pads), and runs the `315-5313` in Mode 4 (matching the retail Power Base Converter contract in `T5`, `crates/top-md/src/pbc.rs`; exact slot-switch reset sequencing is U-6096).
- **Cartridge PCBs (`MMT 27–64`):** Six known board revisions (`171-5782`, `171-5783`, `171-5784` with `315-5235` Sega SMS mapper, `171-5834`, `171-5869A`, `171-6215A`), each carrying 1–2 game ROMs plus a 32 KiB (`27256` / `27C256`) instruction ROM (`EPR-12368-xx`) containing the title banner, control diagram, and instructions displayed on the top monitor.

### 4.2 BIOS / menu Z80 subsystem and secondary monitor

**MMT 500–710 (`single-source`, U-6095–U-6097).** A second Z80 (`mtbios`, nominally `MCLK/15` = `3.579545 MHz`, exact divider unconfirmed, U-6095) drives the cabinet menu, coin-to-time accounting, countdown timer, and the **secondary 9-inch CRT monitor** through a dedicated SMS VDP (`315-5124` in header/field type vs `SEGA315_5246` in MAME machine config at `MMT 700` — hardware revision unconfirmed, U-6095).

**BIOS Z80 memory map (`MMT 542–554`):**

| Z80 Address | Access | Function |
|---|---|---|
| `$0000–$2FFF` | R | BIOS ROM (`epr-12664.20` Ver. 1 / `epr-12263a/b.20` / `epr-12604a.20`, 32 KiB total) |
| `$3000–$3FFF` | R/W | Banked BIOS RAM (8 × 4 KiB banks indexed by active slot `m_mt_cart_select_reg & 7`; stores per-slot instruction metadata copied at boot) |
| `$4000–$5FFF` | R/W | 8 KiB BIOS Work RAM |
| `$6000` | W | 9-bit serial bank shift register: `bank_addr = ((bank_addr >> 1) | (data << 23)) & 0xFF8000` (same shift direction as MD Z80 `$6000`) |
| `$6400–$6407` | R/W | Sony `CXD1095` #1 (`io1`): Port A = `SW1` (Coin slots 2–4), Port B = `SW2` (Coin slot 1 + Time per credit `0:30..7:30` / Free Play), Port E out = **cartridge slot select** (bits 2–0 → slots 0–7) |
| `$6800–$6807` | R/W | Sony `CXD1095` #2 (`io2`): Port A = `BIOS_IN0` (Select, Doors 1–2, Test), Port B = `BIOS_IN1` (Coins 1–4, Service Coin, Enter, P1/P2 Start), Port C = `0` (unresolved), Port D out = bit 7 alarm sound + bit 2 MD/SMS input inhibit (`m_bios_ctrl_inputs`), Port E out = bit 1 flash screen |
| `$7000–$77FF` | R | Upper BIOS ROM slice (`$7800–$7FFF` unverified) |
| `$8000–$9FFF` | R/W | 8 KiB banked window into the 68000 address space at `bank_addr + offset` (reads cartridge instruction ROM at `$300000` and accesses Z80-cart bank reset; bus arbitration with live 68000 is U-6096) |

**BIOS Z80 I/O port map (`MMT 580–596`, 8-bit decoded):**

| Port | Read | Write |
|---|---|---|
| `$3F` | — | Joypad test-mode control (`0x55` selects A buttons on `$DC`/`$DD`) |
| `$40–$7F` (even/odd) | Secondary SMS VDP live V / latched H counter | `$7F`: secondary PSG write (unconnected / stubbed in MAME `MMT 573`, routed via SMS VDP PSG on `MMT 704`; U-6097) |
| `$80–$BF` (even/odd) | Secondary SMS VDP data / status | Secondary SMS VDP data / control (VDP `/INT` drives `mtbios` `/INT`) |
| `$DC–$DD` | Player 1/2 sticks & buttons (read by BIOS test mode) | — |

### 4.3 Timed-credit operation, slot switching, and coin lockout

**MMT 12–25, 195–265, 420–495 (`single-source`, U-6096–U-6097).** Coins buy play time configured by `SW2` bits 7:4 (`Free Play`, or `0:30` to `7:30` in 30-second increments). While time remains, the player may press `Select` to switch between any of the up to 8 populated cartridges at any time; `CXD1095` #1 Port E selects the slot, resets the 68000, MD Z80, YM2612, and main `315-5313`, switches the MD Z80 between MD and SMS maps according to the target cartridge's `/M3` pin, and releases the active CPU from reset (`MMT 420–465`). When play time expires, the BIOS asserts Port D bit 2 (`m_bios_ctrl_inputs`) to inhibit player controls on the mainboard, triggers the warning alarm / screen flash, and returns to the attract loop. Coin lockout solenoids and physical coin meters on the `CXD1095` ports are not yet fully mapped (U-6097).

---

## 5. Sega Mega Play

### 5.1 Hardware architecture and single-screen overlay

**MMP 1–40, 610–715 (`single-source`).** Introduced around 1993 for export markets, Mega Play pairs an export NTSC Mega Drive mainboard (`MC68000` @ `7.670454 MHz`, `Z80` @ `3.579545 MHz`, `315-5313` VDP, `YM2612` / `YM3438` FM, VDP PSG) with a **Z80 BIOS/overlay controller** (`mtbios`, ~`MCLK/15`), two **Sony `CXD1095`** expanders, a **4-slot** arcade cartridge backplane, and a secondary **SMS2 VDP (`315-5246`)**.

Unlike Mega-Tech's separate top monitor, Mega Play **composites the `315-5246` output directly over the `315-5313` game video on a single JAMMA RGB monitor** (`MMP 17–23, 620–650, 700–712`):

- The `315-5246` renders a 256-pixel-wide overlay (Mega Play logo, attract instructions, `"INSERT COIN"`, credit count, game selector).
- Pixels where the SMS VDP's foreground/non-transparent output (`YS` / `Y1`) is active replace the underlying Mega Drive pixel; transparent pixels reveal the `315-5313` game layer.
- Because the MD VDP in H40 outputs 320 active pixels while the SMS VDP outputs 256 active pixels across the same horizontal active time, their pixel rates stand in a **5:4 ratio** (LCM horizontal width = **1280 pixels**: 4× per MD H40 pixel, 5× per SMS overlay pixel; `MMP 626–648, 700–706`). Hardware genlock and exact analog/digital RGB keying circuitry remain unverified (U-6102).
- The `315-5246`'s integrated SN76489 PSG (written at BIOS Z80 port `$7F`) mixes into the stereo speaker output alongside the MD VDP PSG and FM chip (`MMP 711–712`).

### 5.2 Multi-CPU memory maps, shared RAM, and inter-CPU communication

**MMP 400–618, 935–975 (`single-source`, U-6103–U-6104).** Mega Play's three CPUs (68000, MD Z80, and BIOS Z80) communicate through shared RAM and the Mega Drive's EXP I/O port (`$A10006–$A10007`), replacing standard Mega Drive mirroring in `$A02000–$A03FFF`:

- **68000 & MD Z80 delta (`MMP 957–973`):**
  - Instead of mirroring the 8 KiB MD Z80 RAM across `$A02000–$A03FFF` (and `$2000–$3FFF` on the MD Z80), Mega Play maps **shared `IC36` RAM** into both `$A02000–$A03FFF` (68000; word writes transfer only the upper byte MSB to `IC36`, byte writes hit the addressed lane, `MMP 917–936`) and `$2000–$3FFF` (MD Z80).
  - The 68000 EXP I/O port (`$A10006–$A10007`, `m_ioports[2]`) exchanges low bits `2–0` (68000 → BIOS) and upper bits `7–3` (BIOS → 68000) with `CXD1095` #1 Port E and #2 Port C; `TH` (bit 6) is configured as output for an unresolved strobe (`MMP 424–433, 490–515`, U-6103).
  - P1 Start and P2 Start on the MD controller ports (`PAD1`/`PAD2` bit 7) are **not** connected directly to the cabinet buttons; the BIOS Z80 reads cabinet Start switches on `CXD1095` #2 Port B bits 6–7 and forwards virtual Start lines to the 68000 via `CXD1095` #1 Port D bits 4–5 once sufficient credits are present (`MMP 147–152, 396–417`).
  - Cartridge instruction ROM (`ic2`/`ic3`, 32 KiB `EPR-15175-xx`) is readable at `$300000` in 68000 space (both odd and even bytes returning the byte, capping game ROM at 3 MiB, `MMP 744–748, 941–950`).

**BIOS Z80 memory map (`MMP 566–577`):**

| Z80 Address | Access | Function |
|---|---|---|
| `$0000–$3FFF` | R | Lower 16 KiB of 128 KiB BIOS ROM (`ep15294.ic2` Ver. 1; `epr-a15294.ic2` Ver. 2 currently fails to boot in MAME, `MMP 727–732`, U-6103) |
| `$4000–$4FFF` | R/W | 4 KiB BIOS RAM |
| `$5000–$5FFF` | R/W | 4 KiB BIOS RAM |
| `$6000` | W | 9-bit serial bank shift register selecting 32 KiB window in 68000 space (`$000000–$FFFFFF`, switches `m_bios_mode` to `MP_GAME` after 9 bits) |
| `$6200–$6207` | R/W | Sony `CXD1095` #1 (`io1`): Port A = `DSW0` (`SW1` Coin 1 + `SW2` Coin 2), Port B = `DSW1` (`SW3` per-game settings), Port D out = `bios_banksel` (bits 7–6 BIOS ROM 32 KiB bank 0–3, bits 5–4 P2/P1 Start to 68K, bits 1–0 game slot select 0–3), Port E = `bios_width` / EXP data |
| `$6400–$6407` | R/W | Sony `CXD1095` #2 (`io2`): Port A = `TEST` (Select, Test, unresolved bits), Port B = `COIN` (Coin 1/2, Service 1, P1/P2 Start), Port C = EXP port bits 6–4, Port D out = `bios_gamesel` (bit 4 selects `MP_ROM` vs `MP_GAME`), Port E = 68000 `/RESET` pulse (bits 3–2 rising `00→11` resets 68000) & status readback |
| `$6600` | R/W | Slot presence / multi-slot control register (`MMP 534–547`, U-6104) |
| `$6800–$77FF` | R/W | 4 KiB `IC3` RAM |
| `$8000–$FFFF` | R/W | Multi-mode 32 KiB window: `MP_ROM` reads BIOS ROM banks 0–3; `MP_GAME` with `bios_width & 0x08` accesses `IC37` (4 × 8 KiB per-slot RAM at `$8000–$9FFF`) and `IC36` (shared RAM at `$A000–$FFFF`); otherwise accesses 68000 cartridge ROM or `$A10000–$A1001F` I/O |

**BIOS Z80 I/O port map (`MMP 588–596`):** `$40–$7F` read = `315-5246` V/H counters; `$7F` write = `315-5246` PSG; `$80–$BF` R/W = `315-5246` data/control (VDP `/INT` drives `mtbios` `/INT`).

### 5.3 Cartridges, PLDs, and JAMMA / DIP switches

**MMP 125–390, 718–915, 978–1032 (`single-source`).** Eleven arcade-adapted Mega Drive titles were released on PCB `171-5834` (2× 256 KiB game EPROMs + 32 KiB instruction ROM) or `171-6215A` (1–2 MiB mask ROM + 32 KiB instruction ROM): *Sonic the Hedgehog*, *Golden Axe II*, *Grand Slam*, *Tecmo World Cup*, *Streets of Rage II*, *Bio-Hazard Battle*, *Sonic the Hedgehog 2*, *Shinobi III*, *Gunstar Heroes*, *Mazin Wars*, and *Columns III*. Unlike Mega-Tech, Mega Play games are re-engineered for arcade credits/lives with strict stage timers and stripped home modes. Six PLDs populate the motherboard (`315-5661`, `315-5653`, `315-5651`, `315-5349A`, `315-5654` [undumped], `315-5655`, `MMP 718–725`, U-6104). Known MAME issues include BIOS Ver. 2 failing to boot and mid-game softlocks in *Bio-Hazard Battle* and *Shinobi III* (`MMP 1018, 1022`, U-6103).

---

## 6. Behaviour and Quirks

1. **System C/C2 VDP interrupt wiring is non-standard.** 68000 IPL6 is driven by the VDP's Z80-INT line rather than its normal 68000 V-INT pin, while YM3438 drives IPL2 and VDP H-INT drives IPL4 (`MC2 1882–1932`, `single-source`, U-6080).
2. **System C/C2 internal VDP CRAM is unused.** Palette RAM at `$8C0000` is 2048 × 15-bit in Sega `xBGRBBBB GGGGRRRR` layout; bit 2 of `$800200` enables the EPM5032 address swizzle required by *Ribbit!* and *Twin Squash* (`MC2 440–577`, `single-source`, U-6081).
3. **System C2 µPD7759 startup timing is checked by software.** *Ribbit!* measures playback duration of sample `#A` and resets to round 1 if it completes too fast; MAME injects a 250-clock start delay (`MC2 2012–2019`, `MUPD 373–385`, `single-source`, U-6090).
4. **System C2 Work RAM cold fill.** *Borench* (`borencha`) lacks full sound initialization on zero-filled RAM and expects `$FF`-initialized battery-backed Work RAM (`MC2 1951`, `single-source`, U-6083).
5. **System C2 `315-5296` direction quirk.** `tfrceacjpb` writes `$58` to the `315-5296` DDR register and relies on input direction override for ports A–D (`MC2 2006–2010`, `single-source`, U-6083).
6. **Mega-Tech switches CPU & VDP modes at runtime.** Selecting an SMS-pinned cartridge slot puts the MD mainboard into `/M3` compatibility mode (68000 held in reset, MD Z80 runs SMS ROM/mapper, `315-5313` runs Mode 4); selecting a Genesis slot restores 68000 + Mode 5 (`MMT 420–465`, `single-source`, U-6096).
7. **Mega-Tech instruction ROMs live at `$300000`.** Both Mega-Tech and Mega Play map each cartridge's 32 KiB instruction ROM at `$300000` in 68000 space (accessible through the BIOS Z80's 9-bit serial bank window at `$6000`), capping game ROM at 3 MiB (`MMT 9–11, 504–531`; `MMP 744–748`).
8. **Mega Play breaks retail MD Z80 RAM mirroring.** `$A02000–$A03FFF` (68000) and `$2000–$3FFF` (MD Z80) map shared `IC36` RAM visible to the BIOS Z80 rather than mirroring the 8 KiB MD Z80 RAM (`MMP 957–973`, `single-source`, U-6103).
9. **Mega Play stretches a 256-pixel SMS overlay over a 320-pixel MD raster.** Exact compositing requires a 5:4 horizontal ratio (1280 common columns) keyed by the `315-5246` `YS` foreground signal (`MMP 620–649, 700–706`, `single-source`, U-6102).

---

## 7. Known Unknowns

Board-specific unknowns are reserved in `U-6080..U-6109` ([RANGES.md](../../unknowns/RANGES.md)). Shared retail Mega Drive / SMS chip uncertainties remain in their existing ledgers (`U-0001..U-0505`).

- [U-6080](../../unknowns/U-6080-segac2-clocks-and-vdp-irq.md) — System C/C2 clock dividers and VDP/YM3438 interrupt wiring.
- [U-6081](../../unknowns/U-6081-segac2-external-palette-and-sh.md) — System C/C2 external palette RAM timing, EPM5032 swizzle, and `315-5242` shadow/highlight.
- [U-6082](../../unknowns/U-6082-segac2-protection-and-cn4.md) — System C/C2 `317-xxxx` protection internals, `$880100` counter/timer, and CN4 `PUYO2Z80` link.
- [U-6083](../../unknowns/U-6083-segac2-nvram-and-io-quirks.md) — System C/C2 battery Work RAM domain, `315-5296` CNT dividers, and unmapped reads.
- [U-6084](../../unknowns/U-6084-segac2-audio-mixing-and-mute.md) — System C/C2 mono mixing ratios, `TDA1518BQ` mute pin, and watchdog control.
- [U-6090](../../unknowns/U-6090-upd7759-start-and-silence-timing.md) — NEC µPD7759 startup delay, `/DRQ` pulse width, and silence base period.
- [U-6091](../../unknowns/U-6091-upd7759-slave-mode-and-bank-reset.md) — NEC µPD7759 slave-mode FIFO pacing, mid-play `/MD` switching, and ROM-bank header caching.
- [U-6092](../../unknowns/U-6092-upd7759-dac-and-standby.md) — NEC µPD7759 9-bit DAC curve, pop-noise circuit, and 3-second standby timeout.
- [U-6095](../../unknowns/U-6095-megatech-bios-vdp-and-clocks.md) — Mega-Tech secondary SMS VDP revision (`315-5124` vs `315-5246`), sync phase, and BIOS Z80 clock.
- [U-6096](../../unknowns/U-6096-megatech-slot-bus-and-banked-ram.md) — Mega-Tech BIOS Z80 68K-window arbitration, banked RAM, and `/M3` slot-switch reset sequencing.
- [U-6097](../../unknowns/U-6097-megatech-timer-lockout-and-io.md) — Mega-Tech dual `CXD1095` wiring, `$3F`/`$7F` ports, coin lockout, and undocumented jumpers.
- [U-6102](../../unknowns/U-6102-megaplay-overlay-mix-and-sync.md) — Mega Play dual-VDP genlock and `315-5246` `YS` overlay mixing circuit.
- [U-6103](../../unknowns/U-6103-megaplay-shared-ram-and-cpu-sync.md) — Mega Play IC3/IC36/IC37 shared RAM arbitration, EXP port handshake, BIOS Ver. 2 boot, and softlocks.
- [U-6104](../../unknowns/U-6104-megaplay-multislot-and-plds.md) — Mega Play 4-slot multiplexing (`$6600`) and undumped `315-5654` PAL16L8 equations.

---

## 8. References

Pinned revisions and line ranges below document evidence only; no code or proprietary lookup table is imported.

- **M** — MAME contributors, [7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f) (`single-source` unless corroborated independently):
  - **MC2**: `src/mame/sega/segac2.cpp:1–2035, 2040–2620` (System C / C2 / Print Club hardware survey, memory maps, palette/EPM5032, protection interface, `315-5296` wiring, IRQs, clocks, ROM layouts).
  - **MMT**: `src/mame/sega/megatech.cpp:1–1150` (Mega-Tech Guru PCB survey, dual-VDP config, Z80 BIOS map, SMS `/M3` compatibility, 8-slot selection, DIPs, BIOS/cart hashes).
  - **MMP**: `src/mame/sega/megaplay.cpp:1–1032` (Mega Play hardware notes, 3-CPU shared RAM IC3/IC36/IC37, EXP port, 4-slot backplane, `315-5246` `YS` overlay, PLDs, BIOS/cart hashes).
  - **MUPD**: `src/devices/sound/upd7759.cpp:1–730` and `upd7759.h:1–162` (NEC µPD7759 standalone/slave state machine, header, commands, ADPCM tables).
  - **M296**: `src/mame/sega/315_5296.cpp:1–169` (Sega `315-5296` 8-port I/O controller, `"SEGA"` security bytes, `CNT`/`DDR` registers).
  - **MCXD**: `src/devices/machine/cxd1095.cpp:1–140` (Sony `CXD1095` CMOS I/O port expander).
  - **MVDP**: `src/devices/video/315_5313.cpp:165–235, 465–475, 2127–2225` (MD VDP external raw pixel bus and LCM scaling).
  - **MMD**: `src/mame/sega/megadriv.cpp:850–895` (base NTSC/PAL Mega Drive machine configuration inherited by Mega-Tech and Mega Play).
- **F** — FBNeo contributors, [c6e0c6995e71524e90757740645c857257cefd44](https://github.com/finalburnneo/FBNeo/tree/c6e0c6995e71524e90757740645c857257cefd44) (MAME-derived lineage; not independent `consensus` with **M**):
  - **FC2**: `src/burn/drv/sega/d_segac2.cpp:1–150` (System C/C2 notes including *Ribbit!* sprite-masking divergence note).
  - **FUPD**: `src/burn/snd/upd7759.cpp:1–150` (µPD7759 MAME-derived implementation).
- **N** — NEC Corporation, *µPD7759 9-Bit ADPCM Speech Synthesis LSI* datasheet (`official` for 640 kHz nominal clock, 5/6/8 kHz ADPCM rates, 9-bit current-sink DAC, 1 Mbit ROM capacity, standalone/slave modes, pop-noise suppression).
- **S** — Sega Enterprises, *System 14 (Columns / Bloxeed)*, *Mega-Tech*, and *Mega Play (420-6059-01-92)* operator manuals (`official` for cabinet wiring, JAMMA/DIP assignments, and timed-play / credit rules as cited via MC2/MMT/MMP).
- **T** — TopEmu audited baseline at [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d/crates):
  - **T1**: `top-m68000/src/lib.rs:1–120` (MC68000 bus-cycle core, `/VPA` autovectoring, TAS behavior).
  - **T2**: `top-vdp/src/lib.rs:1–250, 1811–1850`, `top-vdp/src/ports/render.rs:1–160, 1668–1685, 2940–3000` (`315-5313` VDP, 17-tap DAC, `z80_vint_edge`/`z80_vint_end`, `palette_attribution`).
  - **T3**: `top-opn2/src/lib.rs:1–250, 495–650` (YM2612 and YM3438 OPN2C silicon profiles, `Config::YM3438`, `Opn2::irq`).
  - **T4**: `top-psg/src/lib.rs:1–200, 843–968, 1310–1334` (Sega VDP-integrated SN76489 PSG).
  - **T5**: `top-md/src/lib.rs:1–30`, `top-md/src/decode.rs:1–120`, `top-md/src/pbc.rs:1–160`, `top-core/src/md/mod.rs:1–45` (Mega Drive decode, board straps, and Power Base Converter SMS compatibility).
  - **T6**: `top-vdp/src/sms/mod.rs:1–180, 265–470`, `top-vdp/src/sms/render.rs:88–165`, `top-sms/src/lib.rs:1–36` (`315-5124` / `315-5246` SMS VDP and SMS family hardware).
  - **T7**: `top-z80/src/lib.rs:1–120` (Z80 cycle-exact CPU core).
  - **T8**: `top-msm6295/src/lib.rs:1–250` (standalone shared ADPCM chip crate pattern) and `top-arcade-system32/src/audio.rs:150–180` (YM3438 in Arcade).
