<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo SNES-based arcade hardware research (NSS & Super Famicom Box)

- 2026-12-29 · Arcade driver proposals `nss` and `sfcbox`
- [Implementation plan and crate reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md) · [SNES family contract](../../adr/0028-snes-family.md)
- Covers both Nintendo-manufactured SNES-derived commercial platforms:
  1. **Nintendo Super System (NSS, 1991–1993)** — 3-slot upright arcade cabinet (`NSS-01-CPU`) with Zilog `Z84C0006` supervisor, Mitsubishi `M50458-001SP` OSD, `M6M80011AP` serial EEPROM, Ricoh `RP5H01` per-cartridge security PROM, and `S-3520CF` RTC.
  2. **Super Famicom Box (1993–1994, Japan)** — 2-slot hotel/kiosk unit (`PSS-001` / `MAIN 0871-100A`) with Hitachi `HD64180RF6X` (Z180) supervisor, Fujitsu `MB90082-001` OSD, `SRM20257` battery-backed SRAM, `S-3520CF` RTC, and multi-game ROM/coprocessor cartridges (`PSS-61`..`PSS-64`).

## Evidence and limits

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):

- **M** — `mamedev/mame` pinned at [`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f): `single-source` per file (`M1` `nss.cpp`, `M2` `sfcbox.cpp`, `M3` `snes_m.cpp`/`snes.h`, `M4` `m50458.cpp`, `M5` `rp5h01.cpp`, `M6` `m6m80011ap.cpp`, `M7` `s3520cf.cpp`, `M8` `mb90082.cpp`).
- **K** — Martin Korth, *Fullsnes* (`fullsnes.htm`, snapshot inspected 2026-12-29): `single-source` hardware documentation with PCB surveys and test notes.
- Agreement between **M** and **K** is marked `consensus` only when **M**'s implementation does not derive directly from **K**'s note (note `M1:7` credits nocash info, so agreement on NSS register notes alone is treated cautiously as shared lineage where **M1** quotes **K**; independent PCB component lists and hardware tests carry higher weight).
- **T** — TopEmu pinned at [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d) for retail SNES baseline comparisons.
- **No media, BIOS images, character ROM dumps, PROM contents, or security keys** are included anywhere in this document. Firmware and cartridge members are identified by filename, size, CRC32, and SHA-1 only.
- No physical cabinet, firmware image, or reference emulator was executed for this study.

## 1. Delta vs retail SNES / Super Famicom

Both platforms embed the complete retail 3-chip NTSC SNES silicon (`5A22`, `5C77`, `5C78`, `S-WRAM`, `S-SMP`, `S-DSP`, 64 KiB ARAM, `µPD6376` DAC) and add an **8-bit supervisor subsystem** with its own CPU, firmware ROM, RTC, character-generator OSD overlay, persistent memory, and cartridge slot multiplexer.

| Subsystem | Retail NTSC SNES (`T` `top-snes/src/sys.rs`) | Nintendo Super System (`M1:34–140`, `K:23648–23780`) | Super Famicom Box (`M2:44–108`, `K:24954–25082`) |
|---|---|---|---|
| S-CPU / PPU1 / PPU2 | `5A22-02` / `5C77-01` / `5C78-03` (`ntsc-3chip-213`) or `5C78-01` (`ntsc-shvc-211`) | `5A22-02` / `5C77-01` / `5C78-01` (2/1/1; `S-CPU-A` vs `-B` open, [U-6193](../../unknowns/U-6193-nss-snes-cpu-stepping-and-dsw.md)) | `S-CPU B` (`5A22-02`) / `5C77-01` / `5C78-03` (2/1/3; matches `ntsc-3chip-213`) |
| S-WRAM / VRAM / ARAM | 128 KiB / 64 KiB / 64 KiB | `LH68120` 128 KiB / 2× `MB84256` 64 KiB / plug-in `SHVC-SOUND` on `CN6` (`2× TC51832`) | `S-WRAM A` 128 KiB / 2× `LH2A256N` 64 KiB / on-board `S-SMP` + `S-DSP A` + 2× `HM9453100FP` |
| Audio output | `µPD6376` -> RCA / RF | `µPD6376` -> `JRC2904` -> `AN5836` DC vol/tone -> `HA13001` dual 5.5 W amp; Z80 mute `$01.W.5` | `µPD6376` -> stereo RCA + modulator mono RCA / RF + `OMRON G5V-2-5VDC` relay |
| Main master clock | `945/44 MHz` (`21.477272… MHz`) | `21.4772 MHz` (VSync 60.0980 Hz, HSync 15.3844 kHz noted in `M1:83–84`) | `21.47727 MHz` (`X1` `D21M4` + trimmer `TC1`) |
| APU clock | `24.576 MHz` nominal (`32,000 Hz` DSP) | Plug-in `SHVC-SOUND` module (`CN6`), nominal `24.576 MHz` | On-board `X2` (nominal `24.576 MHz`) |
| Video encoder / OSD | `S-ENC` / `S-RGB` (no OSD) | Sharp `IR3P32A` + Mitsubishi `M50458-001SP` (`14.31818 MHz` crystal, `VC1` width pot) | `S-ENC A` + Fujitsu `MB90082-001` (`X4` `14.31818 MHz` `D143A4` + `TC3`) |
| Supervisor CPU | None | Zilog `Z84C0006FEC` (Z80), `4.000 MHz` | Hitachi `HD64180RF6X` (Z180), `9.216 MHz` / `PHI 4.608 MHz` (`K`) vs `12 MHz` (`M2`) ([U-6200](../../unknowns/U-6200-sfcbox-hd64180-clock.md)) |
| Supervisor BIOS | None | 32 KiB `27C256` EPROM (`IC14`), 3 known revisions | 64 KiB (`KROM 1`) or 128 KiB (`KROM 2.00`) on `PU 0871-101` |
| Supervisor RAM | None | `LH5168N-10L` 8 KiB SRAM (upper 4 KiB write-protected) | `SRM20257LM12` 32 KiB battery-backed SRAM on `PU 0871-101` (`MB3790`) |
| Non-volatile settings | Cart SRAM only | `M6M80011AP` 64×16-bit (128 B) serial EEPROM | `SRM20257` battery-backed SRAM + `S-3520CF` 15 B RTC RAM |
| Real-time clock | None on console | Seiko Epson `S-3520CF` (`32.768 kHz`, 5.5 V supercap, `MM1026BF` reset IC) | Seiko Epson `S-3520CF` (`X1` `32.768 kHz` + `TC1`, coin battery on `PU 0871-101`) |
| Cartridge slots | 1 slot, CIC lockout (`F411`/`F413`) | 3× 50-pin slots (`CN11`/`CN12`/`CN13`), no CIC; per-cart `RP5H01` + `INST-ROM` + `DIPSW8` | 2× 100-pin slots on `GD 0871-103` (`PSS-61` mandatory in slot 0; optional `PSS-62..64` in slot 1) |
| SNES A-bus / I/O delta | Standard 5A22 | `$4100.R` cart DIPs; `$4016.W.2` game-over flag; `$01.W.7` full joypad gate; `$01.W.0/1` reset/halt | `$4201`/`$4213` (`WRIO`/`RDIO`) serial link to `ATROM-4S-0`; `$C0`/`$C1` bank mapper; joypad bridge `$83–$87` |
| Coin / operator I/O | None | 2 coin inputs, Service, 2 coin counters, front-panel buttons & 4 LEDs, JAMMA edge | 6-position keyswitch, `GAME/TV` + `RESET` buttons & LEDs, `PSS-003` / `INT0` disputed ([U-6204](../../unknowns/U-6204-sfcbox-coin-box-and-int0.md)) |

---

## 2. Nintendo Super System (NSS)

### 2.1 PCB layout and clocks (`M1:35–140`)

`NSS-01-CPU` (Nintendo, 1991) houses the discrete 3-chip SNES core, the `SHVC-SOUND` daughterboard on 24-pin `CN6` (without it, the menu boots but the board resets entering attract mode, `M1:128–130`), a `Z84C0006FEC` Z80 supervisor, `M50458-001SP` OSD, `IR3P32A` RGB/video interface, `M6M80011AP` EEPROM, `S-3520CF` RTC (note PCB silkscreen typo `32.678kHz` in `M1:67` for the standard `32.768 kHz` watch crystal), `MM1026BF` battery-backup reset IC, 5.5 V supercap, and three 50-pin cartridge connectors (`CN11`–`CN13`).

- **Connectors:** `JAMMA` edge, `CN2` (10-pin), `CN3` (13-pin), `CN4` (8-pin, suspected alternate P2 controls, [U-6194](../../unknowns/U-6194-nss-cn4-cn5-and-sound-halt.md)), `CN5` (7-pin, suspected 5-bit external input on `$02.R[7:3]`, [U-6194](../../unknowns/U-6194-nss-cn4-cn5-and-sound-halt.md)), `CN6` (24-pin sound module).
- **Clocks:** SNES master `21.477272… MHz` (`945/44 MHz`); APU nominal `24.576 MHz`; Z80 `4.000 MHz`; `M50458` crystal `14.31818 MHz` (`4×315/88 MHz`, note `M1:772` passes `4 MHz` as a placeholder, [U-6196](../../unknowns/U-6196-nss-m50458-clock-and-regs.md)); RTC `32,768 Hz`.

### 2.2 Z80 memory map (`M1:444–531`, `K:22984–22998`)

```text
Z80 Addr       Access  Size     Device / behaviour
$0000–$7FFF    R       32 KiB   BIOS EPROM (IC14, 27C256)
$8000–$8FFF    R/W      4 KiB   Work RAM (LH5168 lower half; slot state at $8000/$8100/$8200)
$9000–$9FFF    R/W*     4 KiB   Write-protected RAM (LH5168 upper half; writable only when $00.W.2 = 1)
$A000          R        1 B     M6M80011AP EEPROM input: bit 7 = DO, bit 6 = RDY/BUSY
$C000–$DFFF    R        8 KiB   Selected cartridge INST-ROM (upper 8 KiB of 32 KiB 27C256; A13/A14 tied high)
$E000–$FFFF    R/W/EX   8 KiB   RP5H01 serial PROM (selected slot) & M6M80011AP EEPROM write output
```

> **Note (`M1:503–520`, `K:23217–23285`):** Reads/fetches from `$E000–$FFFF` return `0xE7` ORed with inverted `RP5H01` counter bit A5 (bit 4) and data out (bit 3) — forming a Z80 `RST` opcode (`0xE7`/`0xEF`/`0xF7`/`0xFF`). Writes to `$E000` (and mirrors in `$E000–$FFFF`) feed both `RP5H01` (bit 4 `TEST`, bit 3 `CLK`, bit 0 `/RESET` inverted) and `M6M80011AP` (bit 4 `/CLK`, bit 3 `DI`, bit 0 `/CS`).

### 2.3 Z80 I/O map (`M1:533–638`, `K:23000–23202`)

Decoded by `A2..A0` only (`global_mask(0x7)` in `M1:630`; upper address lines vary in BIOS calls such as `$80`, `$81`, `$82`, `$83`, `$84`, `$72`, `$EA`):

| Port | Dir | IC (`K`) | Bitfields & evidence |
|---|---|---|---|
| `$00` | R | `IC46` `74LS540` | `7`: SNES joypad watchdog (`0`=SNES read pads, `1`=not read); `6`: VSync flag (source/polarity open, [U-6190](../../unknowns/U-6190-nss-z80-nmi-and-vsync.md)); `5`: B, `4`: A, `3`: Down, `2`: Up, `1`: Left, `0`: Right |
| `$01` | R | `IC38` `74LS540` | `7`: Game Over flag from SNES `$4016.W.2` (`0`=Game Over, `1`=normal, [U-6192](../../unknowns/U-6192-nss-watchdog-and-joypad-gate.md)); `6`: Restart; `5`: Page Up; `4`: Page Down; `3`: Instructions; `2`: Game 3; `1`: Game 2; `0`: Game 1 |
| `$02` | R | `IC32` `74LS540` | `7–3`: `CN5` external 5-bit input (unconnected = 0); `2`: Service; `1`: Coin 2; `0`: Coin 1 |
| `$03` | R | `IC31` `74HC367` | `7–1`: unused (pulled high = `$7E`); `0`: `S-3520CF` RTC data in |
| `$04–$06` | R | — | Unused (`$FF`) |
| `$07` | R | `IC23` `74HC109` | Returns `$FF`; `K:23007` notes same ack side effect as `$07.W` ([U-6192](../../unknowns/U-6192-nss-watchdog-and-joypad-gate.md)) |
| `$00/$80` | W | `IC40` `74HC161` | `3`: suspected SNES reset; `2`: `$9000–$9FFF` RAM write enable; `1`: NMI/watchdog?; `0`: NMI enable ([U-6190](../../unknowns/U-6190-nss-z80-nmi-and-vsync.md), [U-6191](../../unknowns/U-6191-nss-control-latch-bits.md)) |
| `$01/$81` | W | `IC39` `74HC377` | `7`: SNES joypad enable (`0`=demo/disconnected, `1`=play); `5`: SNES sound mute (`1`=mute); `4`: P2 routing (`CN4` vs pad 2); `3–2`: cart slot `0..2` (`3`=none); `1`: SNES pause/`HALT` (`1`=run); `0`: SNES `/RESET` (`1`=run) ([U-6191](../../unknowns/U-6191-nss-control-latch-bits.md), [U-6194](../../unknowns/U-6194-nss-cn4-cn5-and-sound-halt.md)) |
| `$02/$82` | W | `IC45` `74HC377` | `7–6`: `M50458` OSD clock (`$72`/`$EA` toggle both); `5`: OSD data out; `4`: OSD `/CS` or control ([U-6196](../../unknowns/U-6196-nss-m50458-clock-and-regs.md)); `3`: RTC `/CLK`; `2`: RTC data out; `1`: RTC direction (`0`=write, `1`=read); `0`: RTC `/CS` (`M1:702` marks active-high vs `K:23197` active-low, [U-6199](../../unknowns/U-6199-s3520cf-rtc-protocol-and-nvram.md)) |
| `$03/$83` | W | `IC47` `74HC377` | `7`: SNES layer enable?; `6`: OSD layer enable?; `3`: Instructions LED; `2–0`: Game 3/2/1 LEDs ([U-6191](../../unknowns/U-6191-nss-control-latch-bits.md)) |
| `$84` | W | `IC25` `74HC161` | `1`: Coin Counter 2; `0`: Coin Counter 1 (pulse ~4 frames high, ≥3 frames low per `K:23168–23170`) |
| `$05–$06` | W | — | Unused (`$05.W` hit by BIOS `OUTD` bug, `K:23090–23092`) |
| `$07` | W | `IC23` `74HC109` | Acknowledge/reset SNES joypad watchdog flag back to `1` ([U-6192](../../unknowns/U-6192-nss-watchdog-and-joypad-gate.md)) |

### 2.4 SNES-side delta (`M3:418–426,490–491,952–953,1154`, `K:23026–23035`)

- **`$4100.R`:** Cartridge 8-bit `DIPSW8` switches (`ROM-A`/`B`/`C` PCBs). `nss_actr` reads `$4101` in 16-bit word units (`M3:426`, [U-6193](../../unknowns/U-6193-nss-snes-cpu-stepping-and-dsw.md)).
- **`$4016.W.0`:** Joypad strobe clears the joypad watchdog latch (`$00.R.7` → `0`, [U-6192](../../unknowns/U-6192-nss-watchdog-and-joypad-gate.md)).
- **`$4016.W.2`:** Game Over signal sent to Z80 `$01.R.7` (in skill-mode games).
- **Joypad disable (`$01.W.7 = 0`):** Disconnects the entire serial bitstream (affecting bit 17 as confirmed on hardware by `K:23117–23125`, unlike PlayChoice-10).
- **Mapping:** All documented NSS games run in LoROM (Mode 20, `M3:1154`).

### 2.5 Peripheral chips

- **Mitsubishi `M50458-001SP` OSD (`M4`, `K:23782–23951`):** 24×12 character grid (`$0000–$011F`, 12×18 px glyphs, 3-bit RGB foreground, blink, underline; bits 13–15 reused by NSS BIOS as hidden PROM-check flags) + 8 configuration registers (`$0120–$0127`: port control `YM/BLNK/R/G/B/CSYN`, H/V start & per-band zoom, vertical scroll, display mode, blink duty/cycle/border/OSCIN, raster & cursor colors, sync/output/RAM-erase control). Loaded serially LSB-first in 16-bit words (first word = address, subsequent words auto-increment). Output passes through Sharp `IR3P32A` for superimposition over SNES video. Font ROM dump in `M4:44–49` is `BAD_DUMP` (`0x1200` bytes). See [U-6196](../../unknowns/U-6196-nss-m50458-clock-and-regs.md), [U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md).
- **Ricoh `RP5H01` security PROM (`M5`, `K:23240–23285`):** 64×1-bit PROM plus 8 dummy bits repeated over addresses `64..127` in 7-bit test mode (mask `0x57`; stored in archives as 16-byte overdump). Critical hardware quirk: falling clock edge coinciding with reset release must **not** increment the address counter (`M5:103–115`, `K:23261–23266`). Polarity/bit-order and Type-A vs Type-B/C differences remain open ([U-6198](../../unknowns/U-6198-nss-rp5h01-polarity-and-glitch.md)). No PROM byte tables are recorded here.
- **Mitsubishi `M6M80011AP` serial EEPROM (`M6`, `K:23314–23344`):** 64×16-bit (128 bytes), LSB-first serial commands: `C5h` write enable, `05h` write disable, `25h` write word, `15h` read word, `95h` status output (busy / WE / ECC flags). NSS stores 15×4-byte game price/time entries (`00h–3Bh`), coinages/flags (`3Ch–3Dh`), checksum (`3Eh–3Fh`), and backup mirror (`40h–7Fh`). Note `M6:79–90` incorrectly reads/writes `0x100` bytes and stubs `RDY` and `95h` ([U-6195](../../unknowns/U-6195-nss-eeprom-m6m80011-protocol.md)).
- **Seiko Epson `S-3520CF` RTC (`M7`, `K:25086–25175`):** Shared with Super Famicom Box. 4-bit serial nibble protocol (LSB-first, 8-clock output delay), mode register `$F` selects RTC (`0`), reserved (`1`), or two 15×4-bit NVRAM pages (`2`/`3` = 15 bytes total). Status register `$E` holds `STA` (stable window ~3.9 ms) and `LOST` (battery fail). Control `$D` holds `TPS`, `30ADJ`, `CNTR`, `24/12`. See [U-6199](../../unknowns/U-6199-s3520cf-rtc-protocol-and-nvram.md).

### 2.6 NSS firmware and cartridge PCBs (`M1:142–296,803–1083`, `K:23592–23655`)

**BIOS revisions (`IC14`, 32 KiB, no media included):**

| Revision | Archive name | CRC32 | SHA-1 | Compatibility note (`M1:19,803–808`, `K:23594–23604`) |
|---|---|---|---|---|
| v02 (multi-cart) | `nss-c.ic14` | `a8e202b3` | `b7afcfe4f5cf15df53452dc04be81929ced1efb2` | Oldest; *F-Zero*, *Super Tennis*, *Super Mario World* only |
| v03a (single-cart) | `nss-ic14.02.ic14` | `e06cb58f` | `62f507e91a2797919a78d627af53f029c7d81477` | Full library |
| v03b (v3, hack?) | `nss-v3.ic14` | `ac385b53` | `e3942f9d508c3c8074c3c3941376c37ca68b8e54` | Flagged as possible hack in `M1:807` |

**Cartridge PCB families (13 dumped MAME sets):**

- **`NSS-01-ROM-A`:** 1× 512 KiB–1 MiB PRG (`LH534J` or `TC574000`), `INST-ROM` (`27C256`), `RP5H01` (`IC4`), no SRAM — *Super Mario World* (`nss_smw`), *Super Tennis* (`nss_sten`), *Super Soccer* (`nss_ssoc`).
- **`NSS-01-ROM-B`:** 1× 1 MiB PRG (`LH534J`), `LH5168` 8 KiB battery SRAM (`CR2032`), `INST-ROM`, `RP5H01` (`IC9`) — *F-Zero* (`nss_fzer`).
- **`NSS-01-ROM-C`:** 2× 512 KiB PRG (`TC574000`) or 2× 1 MiB (`HN62318`), `INST-ROM`, `RP5H01` (`IC10`), `DIPSW8`, unpopulated `6116` SRAM — *ActRaiser* (`nss_actr`), *Addams Family* (`nss_adam`), *Amazing Tennis* (`nss_aten`), *Irem Skins Game* (`nss_skin`), *Lethal Weapon* (`nss_lwep`), *NCAA Basketball* (`nss_ncaa`), *RoboCop 3* (`nss_rob3`), *Super Mario All-Stars* (`nss_smas`, `BAD_DUMP` PRG + `NO_DUMP` PROM).
- **`NSS-X1-ROM-C`:** `ROM-C` with populated `6116` 2 KiB battery SRAM (`CR2032`) — *Contra III* (`nss_con3`).

---

## 3. Super Famicom Box

### 3.1 Unit and PCB architecture (`M2:44–108`, `K:24954–25082`)

The `PSS-001` main unit stacks three core boards plus front-panel, controller, and keyswitch sub-boards:

1. **`MAIN 0871-100A`:** Retail NTSC 3-chip SNES core (`S-CPU B`, `S-PPU1`, `S-PPU2 C`, `S-WRAM A`, `S-SMP`, `S-DSP A`, `µPD6376`), `S-ENC A` video encoder, Fujitsu `MB90082-001` OSD (`IC72`), Hitachi `HD64180RF6X` (Z180) supervisor (`IC30`), `OMRON G5V-2-5VDC` dual relay, ~42 discrete logic ICs, `X1` (`21.47727 MHz`), `X2` (APU, nominal `24.576 MHz`), `X3` (`9.216 MHz` `D921B4` → `PHI = 4.608 MHz`, `K`; cf. `12 MHz` in `M2:477`, [U-6200](../../unknowns/U-6200-sfcbox-hd64180-clock.md)), `X4` (`14.31818 MHz` `D143A4` + `TC3` for OSD).
2. **`PU 0871-101` (BIOS board):** `KROM 1` (64 KiB `27C512`) or `KROM 2.00` (128 KiB), `SRM20257LM12` (32 KiB battery-backed SRAM), `MB3790` battery controller, `S-3520CF` RTC (`32.768 kHz` + `TC1`), unpopulated 8-pin `TM1`.
3. **`GD 0871-103` (passive riser):** Splits 100-pin `CN1` into two 100-pin cartridge slots (slot 0 requires `PSS-61`; slot 1 accepts `PSS-62`/`63`/`64` or empty).
4. **Sub-boards:** `CC 0871-104` (two standard 7-pin SNES pad jacks), `FR 0871-105` (front-panel `TV`/`GAME` LEDs, `GAME/TV` and `RESET` buttons), and 6-position mechanically keyed switch (`9, 0, 1, 2, 3, 4`).
5. **`PSS-003` Coin Box:** Listed in `M2:10–12,72` (100 yen / 5 min), whereas `K:24100–24105` found no external coin slot or network connector on its inspected chassis ([U-6204](../../unknowns/U-6204-sfcbox-coin-box-and-int0.md)).

### 3.2 HD64180 physical & virtual memory map (`M2:182–188`, `K:24140–24163`)

```text
Physical 19-bit addr   Size      Device
$00000–$0FFFF (1FFFF)  64/128 K  KROM 1 (64 KiB) or KROM 2.00 (128 KiB; banking open, U-6208)
$20000–$27FFF          32 KiB    SRM20257 SRAM ($20000–$23FFF battery-backed; $A0.W.7 protect, U-6206)
$40000–$47FFF          32 KiB    GROM slot 0 (PSS-61 GROM1-1)
$60000–$67FFF          32 KiB    GROM slot 1 (PSS-62..64 GROM2-1..4-1)
```

Using the HD64180 internal MMU (`CBR`, `BBR`, `CBAR` at internal ports `$38–$3A`), `KROM 1` arranges virtual space as `$0000–$7FFF` (first 32 KiB `KROM`), `$8000–$BFFF` (16 KiB banked `KROM`/`GROM`/backup SRAM), and `$C000–$FFFF` (16 KiB work SRAM).

### 3.3 HD64180 I/O map (`M2:277–296`, `K:24165–24340`)

Internal HD64180 peripherals occupy `$00–$3F` (16-bit I/O space with `A15..A8 != 0` does **not** mirror `$00–$3F`, `K:24188–24192`): `ASCI0` (`28.8 kbit/s` TX, unused), `CSI/O` (`230.4 kbit/s` TX → `MB90082` OSD, CS at `$81.W.7`), `Timer 0` (`4.608 MHz / 20 / 130 = 1772.3 Hz`), `Timer 1` (`4.608 MHz / 20 / 3840 = 60.0 Hz`), `INT/TRAP`, and `MMU`.

| Port | Dir | Function & evidence |
|---|---|---|
| `$80` | R | 6-position keyswitch (`5:0` active-low: Relay Off, Options, Self-Test, Play 2/1/0), `GAME/TV` (`6`), `RESET` (`7`) |
| `$80` | W | SNES `WRIO`/`RDIO` bit-bang TX (`2`: DATA→`WRIO.1`, `1`: CLK→`WRIO.5`, `0`: STAT→`WRIO.2`); bits `7,5,4` unresolved ([U-6202](../../unknowns/U-6202-sfcbox-wrio-link-and-port-80-81.md)) |
| `$81` | R | `7`: VBlank/toggle (100–200 Hz per `K`, SNES `vblank` in `M2`); `6`: `INT1` (joypad); `2`: DATA←`WRIO.4`; `1`: ACK←`WRIO.3`; `0`: `INT0` coin (44–80 ms low pulse) ([U-6202](../../unknowns/U-6202-sfcbox-wrio-link-and-port-80-81.md), [U-6204](../../unknowns/U-6204-sfcbox-coin-box-and-int0.md)) |
| `$81` | W | `7`: `MB90082` OSD CS; `6`: watchdog reload ([U-6207](../../unknowns/U-6207-sfcbox-watchdog-and-reset-lines.md)); `3`: `INT1` ack; `0`: SNES `/RESET` (`0`=reset, `1`=run); bits `5,4,2,1` unresolved |
| `$83` | R | Joypad status (`6,5`: raw Joy1/2 data inverted; `1,0`: Joy1/2 ready in auto mode) ([U-6203](../../unknowns/U-6203-sfcbox-joypad-bridge-83-87.md)) |
| `$83` | W | Joypad ctrl (`4`: swap Joy1/2; `3`: auto/manual; `2,1`: Joy1/2 manual clk; `0`: strobe) ([U-6203](../../unknowns/U-6203-sfcbox-joypad-bridge-83-87.md)) |
| `$84–$87` | R/W | Joy1 MSB/LSB (`$84–$85`), Joy2 MSB/LSB (`$86–$87`); active-low inverted vs SNES; also reused for fast `ATROM` bulk transfers ([U-6203](../../unknowns/U-6203-sfcbox-joypad-bridge-83-87.md)) |
| `$A0` | R/W | `S-3520CF` RTC (`R.0` DI; `W.0` CS, `W.1` DIR, `W.2` DO, `W.3` CLK); `W.7` lower-16 KiB SRAM unlock ([U-6206](../../unknowns/U-6206-sfcbox-sram-and-backup-protect.md)) |
| `$C0` | W | SNES Mapper 0: `1:0` ROM socket (`0=ROM5/ATROM`, `1=ROM1/7/12`, `2=ROM3/9`, `3=IC20`), `2` ROM slot, `3` SRAM en, `4` SRAM slot, `5` DSP en, `6` DSP slot, `7` LoROM/HiROM ([U-6201](../../unknowns/U-6201-sfcbox-mapper-regs-c0-c1.md)) |
| `$C1` | W | SNES Mapper 1: `1:0` mode (`0=Rsv`, `1=GSU`, `2=LoROM`, `3=HiROM`), `3:2` SRAM base (`×32 KiB`), `4` GSU slot, `7:6` SRAM size (`0=2K`, `1=8K`, `2=Rsv`, `3=32K`) ([U-6201](../../unknowns/U-6201-sfcbox-mapper-regs-c0-c1.md)) |

### 3.4 `MB90082-001` OSD & `WRIO`/`ATROM` quirk

- **Fujitsu `MB90082-001` (`M8`, `K:24466–24750`):** 24×12 character grid (12×18 px glyphs), 16 two-byte commands (`80h` preset addr/fill, `88h` color, `90h` write char, `98h–E8h` sprite/screen/line/offset/under-color) sent over `HD64180` `CSI/O` at `230.4 kbit/s` with CS at `$81.W.7`. `M8:39–43` carries a synthetic LLM-generated `BAD_DUMP` placeholder ROM; no genuine dump exists yet ([U-6205](../../unknowns/U-6205-sfcbox-mb90082-osd-and-font.md)).
- **`ATROM-4S-0` crash-recovery quirk (`K:24055–24070`):** Bugged `ATROM` routines execute runaway `BRK` storms during boot and `KROM` remaps `$C0`/`$C1` live without holding SNES `/RESET`. The host must keep the `5A22` executing until `KROM` asserts `$81.W.0` (`/RESET`) to recover ([U-6207](../../unknowns/U-6207-sfcbox-watchdog-and-reset-lines.md)).

### 3.5 Firmware and cartridge catalogue (`M2:516–582`, `K:23991–24052`)

**Firmware (no media included):**

| File | Size | CRC32 | SHA-1 |
|---|---:|---|---|
| `krom2.00.ic1` (BIOS 2.00) | 128 KiB | `e31b5580` | `4a6a34a9a94c8249c3b441c2516bdd03e198c458` |
| `krom1.ic1` (BIOS 1.00) | 64 KiB | `c9010002` | `f4c74086a83b728b1c1af3a021a60efa80eff5a4` |
| `atrom-4s-0.rom5` (menu ROM, `PSS-61`) | 512 KiB | `ad3ec05c` | `a3d336db585fe02a37c323422d9db6a33fd489a6` |

**Multi-game cartridges (`GS 0871-102`):**

| Cart | Slot | `GROM` (32 KiB) | Included SNES titles & coprocessors |
|---|---|---|---|
| `PSS-61` | 0 (req.) | `grom1-1.ic1` (`333bf9a7`) | *Super Mario Kart* (`shvc-mk-0`, `DSP-1A`/`1B`), *Super Mario Collection* (`shvc-4m-1`), *Star Fox* v1.1 (`shvc-fo-1`, `MARIO CHIP 1` / Super FX), `ATROM-4S-0`, `1 Mbit + 256 Kbit` SRAM |
| `PSS-62` | 1 (opt.) | `grom2-1.ic1` (`bcfc5642`) | *Waialae Golf* (`shvc-gc-0`), *Super Mahjong 2* (`shvc-2a-1`) |
| `PSS-63` | 1 (opt.) | `grom3-1.ic1` (`ebec4c1c`, aka `GROM1-3`) | *Super Donkey Kong* (`shvc-8x-1`), *Super Tetris 2 + Bombliss* (`shvc-t2-1`) |
| `PSS-64` | 1 (opt.) | `grom4-1.ic1` (`fcdbcb7d`) | *Super Donkey Kong* (`shvc-8x-1`), *Super Bomberman 2* (`shvc-m4-0`) — socket order open ([U-6208](../../unknowns/U-6208-sfcbox-slot-media-and-pss64.md)) |

---

## 4. Behaviour and quirks summary

1. **Both supervisors boot with SNES held in reset.** Neither NSS nor SFC Box boots straight into a SNES game; the Z80 / HD64180 owns power-on self-test, OSD rendering, and release of `/RESET` (`M1:760–762`, `M2:461–462`).
2. **NSS joypad disable disconnects the whole serial line.** Bit 17 changes level, unlike PlayChoice-10 (`K:23117–23125`, [U-6192](../../unknowns/U-6192-nss-watchdog-and-joypad-gate.md)).
3. **NSS `RP5H01` reset/clock glitch.** A falling clock edge simultaneous with reset release must be suppressed (`M5:103–115`, `K:23261–23266`, [U-6198](../../unknowns/U-6198-nss-rp5h01-polarity-and-glitch.md)).
4. **SFC Box shares one SNES cartridge bus across two physical slots and two coprocessors.** `$C0`/`$C1` select sockets, slots, `DSP-1A/1B`, `MARIO CHIP 1`, and shared `PSS-61` SRAM ([U-6201](../../unknowns/U-6201-sfcbox-mapper-regs-c0-c1.md), [U-6209](../../unknowns/U-6209-sfcbox-coprocessor-bus-and-clocks.md)).
5. **SFC Box `ATROM` uses both `WRIO`/`RDIO` and `$84–$87` as communication channels**, and relies on `KROM` issuing `/RESET` after boot-time `BRK` storms (`K:24055–24070`, `K:24107–24125`, `K:24279–24285`).
6. **OSD chips are external analog overlays.** Neither `M50458-001SP` nor `MB90082-001` shares the SNES PPU VRAM or dot clock; both output separate RGB/blanking streams mixed downstream by `IR3P32A` / `S-ENC A` (`M1:15,72–74`, `M2:57–58`, [U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md), [U-6205](../../unknowns/U-6205-sfcbox-mb90082-osd-and-font.md)).

---

## 5. Known unknowns (`U-6190..U-6209`)

- **NSS Z80 I/O & SNES interface:** [U-6190](../../unknowns/U-6190-nss-z80-nmi-and-vsync.md), [U-6191](../../unknowns/U-6191-nss-control-latch-bits.md), [U-6192](../../unknowns/U-6192-nss-watchdog-and-joypad-gate.md), [U-6193](../../unknowns/U-6193-nss-snes-cpu-stepping-and-dsw.md), [U-6194](../../unknowns/U-6194-nss-cn4-cn5-and-sound-halt.md), [U-6195](../../unknowns/U-6195-nss-eeprom-m6m80011-protocol.md)
- **NSS OSD, PROM & shared RTC:** [U-6196](../../unknowns/U-6196-nss-m50458-clock-and-regs.md), [U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md), [U-6198](../../unknowns/U-6198-nss-rp5h01-polarity-and-glitch.md), [U-6199](../../unknowns/U-6199-s3520cf-rtc-protocol-and-nvram.md)
- **Super Famicom Box:** [U-6200](../../unknowns/U-6200-sfcbox-hd64180-clock.md), [U-6201](../../unknowns/U-6201-sfcbox-mapper-regs-c0-c1.md), [U-6202](../../unknowns/U-6202-sfcbox-wrio-link-and-port-80-81.md), [U-6203](../../unknowns/U-6203-sfcbox-joypad-bridge-83-87.md), [U-6204](../../unknowns/U-6204-sfcbox-coin-box-and-int0.md), [U-6205](../../unknowns/U-6205-sfcbox-mb90082-osd-and-font.md), [U-6206](../../unknowns/U-6206-sfcbox-sram-and-backup-protect.md), [U-6207](../../unknowns/U-6207-sfcbox-watchdog-and-reset-lines.md), [U-6208](../../unknowns/U-6208-sfcbox-slot-media-and-pss64.md), [U-6209](../../unknowns/U-6209-sfcbox-coprocessor-bus-and-clocks.md)

---

## 6. References

- **M** — MAME contributors, [`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f):
  - **M1** `src/mame/nintendo/nss.cpp:1–1112`
  - **M2** `src/mame/nintendo/sfcbox.cpp:1–589`
  - **M3** `src/mame/nintendo/snes_m.cpp:418–426,490–491,952–953,1077–1085,1154`; `src/mame/nintendo/snes.h:333–337`
  - **M4** `src/devices/video/m50458.cpp:1–450`
  - **M5** `src/devices/machine/rp5h01.cpp:1–175`
  - **M6** `src/devices/machine/m6m80011ap.cpp:1–231`
  - **M7** `src/devices/machine/s3520cf.cpp:1–340`
  - **M8** `src/devices/video/mb90082.cpp:1–260`
- **K** — Martin Korth, [*Fullsnes — Nocash SNES Specs*](https://problemkaputt.de/fullsnes.htm) (`fullsnes.htm` lines 223, 2150, 3591, 6162, 7161–7162, 7520–7523, 9250, 22922–23952 [NSS & M50458], 23953–25085 [SFC Box, HD64180, MB90082], 25086–25178 [S-3520CF]).
- **T** — TopEmu [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d): `crates/top-snes/src/sys.rs`, `board.rs`, `chips/superfx.rs:34–36`, `chips/nec_dsp.rs`, `chips/misc.rs`.
