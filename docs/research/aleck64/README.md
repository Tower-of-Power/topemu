<!-- SPDX-License-Identifier: MPL-2.0 -->
# Seta Aleck 64 hardware research

- **Date:** 2026-12-29
- **System:** Arcade family (`Family::Arcade`, `System::Arcade`, [ADR-0075](../../adr/0075-arcade-family.md))
- **Proposed driver key:** `aleck64`
- **Plan & reuse audit:** [plan.md](plan.md)
- **Unknown range:** `U-6110..U-6129` (sub-ranges in [RANGES.md](../../unknowns/RANGES.md) and [§8](#8-known-unknowns))
- **Baseline commit audited:** [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d)
- **Policy:** [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Written in our own words from public documentation and secondary references only; no emulator code, vendor source, firmware image, ROM, or key is included.

The **Seta Aleck 64** (*Advanced Leading Entertainment Computer Kit*, 1998) is a
Japan-only arcade system board jointly developed by Seta and Nintendo around
Nintendo 64 silicon. Its digital core mirrors the retail `NUS-001` (VR4300 CPU
and `RCP-NUS` containing RSP and RDP), packaged for commercial cabinets with
15 kHz RGB video over JAMMA, amplified audio, arcade control panels, DIP
switches, coin inputs, and a proprietary cartridge slot secured by the
`CIC-NUS-5101` lockout chip.

Two motherboard revisions are documented:

- **Seta E90** — integrated PCB with ROMs fitted directly on the board, used
  for *Magical Tetris Challenge* (which also carries an undocumented extra
  playfield video/overlay layer).
- **Seta E92** — modular motherboard with a proprietary cartridge slot and
  expanded memory, used for the remaining released titles.

Because TopEmu already implements `top-vr4300`, `top-rsp`, `top-rdp`,
`top-joybus`, and `top-n64`, the core silicon delta is small compared to a
new arcade platform. The real engineering work sits at the board boundary:
memory population and auxiliary CPU-only SDRAM, `CIC-NUS-5101` verification,
the arcade I/O and DIP/coin layer, cabinet-specific panels (hybrid digital/analog
and Mahjong), and the E90 *Magical Tetris Challenge* extra video chip.

## Evidence labels

Following [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and the
[Nintendo 64 hardware note](../n64/hardware.md):

| Label | Meaning |
|---|---|
| `hw-measured` | Measured on real hardware (test ROM, logic analyzer, PCB inspection) with a cited source. |
| `official` | Stated in NEC, Nintendo, or Seta hardware documentation. |
| `consensus` | Two or more independent, accuracy-focused implementations or references agree without contradiction. |
| `single-source` | One emulator, wiki page, or community note; treat as a lead requiring verification. |
| `derived` | Arithmetic on cited values, shown in place. |
| `unknown` | Not settled by reviewed sources; tracked in `docs/unknowns/U-6110..U-6129`. |

No physical Aleck 64 PCB, cartridge, firmware image, or reference emulator was
run for this study. Inherited retail N64 rules are explicitly noted as
inferences until measured on Aleck 64 hardware.

## 1. Hardware inventory and delta vs retail N64

| Subsystem | Retail N64 (`NUS-001` NTSC) | Seta Aleck 64 (E90 / E92) | Confidence |
|---|---|---|---|
| Main CPU | NEC VR4300 (`µPD30200` / `NUS-CPU`), big-endian MIPS III @ 93.75 MHz (`RCP × 3/2`) | Same `CPU-NUS` VR4300 @ 93.75 MHz nominal | `consensus` \[1]\[3]\[4]; crystal verification `unknown` ([U-6111](../../unknowns/U-6111-aleck64-clocks-and-rcp-revision.md)) |
| Co-processor | `RCP-NUS` (RSP + RDP + MI/VI/AI/PI/RI/SI) @ 62.5 MHz | Same `RCP-NUS` @ 62.5 MHz nominal | `consensus` \[1]\[3]\[4]; revision `unknown` ([U-6111](../../unknowns/U-6111-aleck64-clocks-and-rcp-revision.md)) |
| RDRAM | 4 MiB on board (9-bit bytes), 8 MiB with Expansion Pak | Reported as 4 MiB base or 8 MiB fitted (9 MB incl. 9th bit) depending on source/board revision | Conflicting/unverified — see note below & [U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md) |
| Extra RAM | None | CPU-only auxiliary SDRAM (Toshiba `TC59S1616AFT` parts listed in E92 PCB notes; secondary sources report 4 MiB) | `single-source` \[2]\[6] ([U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)) |
| PIF & boot ROM | `PIF-NUS` (1984-byte ROM + 64-byte RAM), region-specific NTSC/PAL/MPAL | `PIF-NUS`; MAME `aleck64` BIOS bundles 2048-byte `pifdata.bin` (SHA-1 matches retail NTSC 2048-byte dump) | `single-source` \[3]\[8] ([U-6115](../../unknowns/U-6115-aleck64-pif-rom-identity.md)) |
| Lockout chip | `CIC-NUS-6101/6102/6103/6105/6106` (NTSC), `7101..7106` (PAL) | `CIC-NUS-5101` (reported seed `0xAC`) | Chip `consensus` \[1]\[2]; seed `single-source` \[7], checksum `unknown` ([U-6116](../../unknowns/U-6116-aleck64-cic-5101-checksum-and-challenge.md)) |
| ROM header category | `'N'` (Game Pak), `'D'` (64DD), `'C'`/`'E'` (expandable) | `'Z'` (Aleck 64 Game Pak) | `consensus` \[2] ([U-6118](../../unknowns/U-6118-aleck64-rom-header-and-pi-timing.md)) |
| Media | Retail cartridge slot, mask ROM up to 64 MiB | Proprietary arcade cartridge (E92) up to 32 MiB typical, or hardwired ROMs (E90) | `consensus` \[3]\[4] ([U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md)) |
| Saves | EEPROM 4/16 Kbit (Joybus ch. 4), SRAM 32/96 KiB, FlashRAM 128 KiB (PI domain 2) | EEPROM (4 Kbit / 16 Kbit) and/or 32 KiB battery SRAM / NVRAM per title | `single-source` \[3]\[9] ([U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md)) |
| Controls | 4 Joybus controller ports (+ paks) | JAMMA edge + dedicated 4-port serial connectors (hybrid digital/analog); Mahjong panel on table titles | `single-source` \[3]\[5] ([U-6120](../../unknowns/U-6120-aleck64-jamma-and-io-mapping.md), [U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md)) |
| Arcade I/O | None | Coins, Service, Test, DIPSW1/DIPSW2, coin counters/lockouts | `single-source` \[3] ([U-6121](../../unknowns/U-6121-aleck64-dipswitch-registers-and-polarity.md), [U-6122](../../unknowns/U-6122-aleck64-coin-counters-and-lockouts.md)) |
| Video output | Composite / S-Video (RGB mod on early boards) | 15 kHz RGB via JAMMA edge connector | `consensus` \[4]\[5]; DAC/sync `unknown` ([U-6112](../../unknowns/U-6112-aleck64-rgb-video-output-and-dac.md)) |
| Audio output | Stereo line-level RCA | Amplified mono via JAMMA speaker pins + stereo RCA outputs | `single-source` \[3]; amp/mix `unknown` ([U-6113](../../unknowns/U-6113-aleck64-audio-amp-and-routing.md)) |
| Extra video | None | *Magical Tetris Challenge* (E90) only: undocumented additional playfield video/overlay chip | `consensus` (ares release notes + MAME/community reports) \[4]\[10] ([U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md)) |

### Note on RDRAM and auxiliary SDRAM capacity

Retail N64 ships with 4 MiB of RDRAM (expandable to 8 MiB with the Expansion
Pak). Public descriptions of the Aleck 64 conflict between a **4 MiB RDRAM**
baseline (matching retail `NUS-001` without an Expansion Pak) and **8 MiB RDRAM**
(9 MB counting the hidden ninth bit) on the E92 motherboard alongside an
additional **4 MiB of CPU-only SDRAM** (`TC59S1616AFT` devices noted in PCB
descriptions \[3]\[6]). N64brew's *Memory Map* page explicitly notes that
Aleck 64 attaches auxiliary CPU-only SDRAM to the external SysAD region above
`0x8000_0000` (which stops the processor on retail N64) \[2]. Until exact chip
markings and address decoding are verified from PCB photos and guest probes,
**do not hard-code a single capacity**: parameterize RDRAM size (4 MiB or
8 MiB) and treat auxiliary CPU-only SDRAM as an explicit optional board region
([U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)).

## 2. Processor, RCP, and clocks

### 2.1 VR4300 and RCP

Aleck 64 reuses the retail Nintendo 64 compute stack (`consensus` \[1]\[3]\[4]):

- **NEC VR4300** (big-endian MIPS III, 64-bit GPRs, 32-entry TLB, 16 KiB
  direct-mapped I-cache with 32-byte lines, 8 KiB direct-mapped D-cache with
  16-byte lines, on-chip IEEE 754 FPU, CP0 `Count`/`Compare` timer at half the
  pipeline clock). Nominal pipeline clock: **93.75 MHz**.
- **RSP** (62.5 MHz scalar MIPS-like core + 128-bit CP2 vector unit, 4 KiB
  DMEM at `0x0400_0000`, 4 KiB IMEM at `0x0400_1000`, SP registers at
  `0x0404_0000`, `SP_PC` at `0x0408_0000`). Runs each game's own microcode
  (LLE).
- **RDP** (62.5 MHz rasterizer, 4 KiB TMEM, 8 tile descriptors, sub-pixel edge
  walker, coverage, combiner, blender, Z-buffer with 9th-bit delta-Z, DP
  registers at `0x0410_0000` / `0x0420_0000`).
- **Small RCP interfaces** at `0x0430_0000`–`0x048F_FFFF`: MI, VI, AI, PI, RI,
  and SI, each spaced 1 MiB apart.

All shared VR4300/RCP/VI/AI/PI/SI unknowns remain tracked in the retail N64
range (`U-5100..U-5199`) and are not duplicated here.

### 2.2 Clocks

Nominal rates inherited from retail NTSC N64 (`derived` from \[1] and
[ADR-0059 §2](../../adr/0059-nintendo-64-family.md#2-time)):

| Clock | Nominal rate | Ratio |
|---|---|---|
| VR4300 pipeline | 93.75 MHz | `RCP × 3/2` |
| CP0 `Count` | 46.875 MHz | `CPU / 2` |
| RCP (RSP, RDP, PI, SI) | 62.5 MHz | reference oscillator |
| Video clock (VI, AI) | `535_500_000 / 11` Hz (~48,681,818.18 Hz) | NTSC subcarrier × 13.6 |
| Frame/field rate (progressive, 526 half-lines) | ~59.83 Hz | `VI / (3094 × 263)` |
| Field rate (interlaced, 525 half-lines) | ~59.94 Hz | `VI / (3094 × 262.5)` |

Whether Aleck 64 motherboards fit the exact same crystal parts as NTSC `NUS-001`
(and whether E90 vs E92 differ) is **unverified**
([U-6111](../../unknowns/U-6111-aleck64-clocks-and-rcp-revision.md)).

## 3. Physical memory map and deltas

Base physical map matches retail N64 (`consensus` \[1]\[2]\[3]):

| Physical range | Retail N64 | Aleck 64 delta / status |
|---|---|---|
| `0x0000_0000`–`0x03EF_FFFF` | RDRAM (4 or 8 MiB fitted, rest reads 0) | 4 MiB or 8 MiB RDRAM ([U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)) |
| `0x03F0_0000`–`0x03FF_FFFF` | RDRAM module registers | Same |
| `0x0400_0000`–`0x0403_FFFF` | RSP DMEM / IMEM (8 KiB repeated) | Same |
| `0x0404_0000`–`0x040B_FFFF` | SP registers and `SP_PC` | Same |
| `0x0410_0000`–`0x042F_FFFF` | DP command and span registers | Same |
| `0x0430_0000`–`0x048F_FFFF` | MI, VI, AI, PI, RI, SI | Same |
| `0x0500_0000`–`0x07FF_FFFF` | 64DD registers / ROM | Unused (no 64DD) |
| `0x0800_0000`–`0x0FFF_FFFF` | PI domain 2: cartridge save (SRAM / FlashRAM) | Title SRAM / NVRAM (plus candidate board I/O? [U-6120](../../unknowns/U-6120-aleck64-jamma-and-io-mapping.md)) |
| `0x1000_0000`–`0x1FBF_FFFF` | PI domain 1: cartridge ROM | Aleck 64 cartridge ROM (up to 32 MiB typical; E90 ROMs fitted on PCB) ([U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md)) |
| `0x1FC0_0000`–`0x1FC0_07BF` | PIF boot ROM (1984 bytes) | Aleck 64 `PIF-NUS` boot ROM ([U-6115](../../unknowns/U-6115-aleck64-pif-rom-identity.md)) |
| `0x1FC0_07C0`–`0x1FC0_07FF` | PIF RAM (64 bytes) | Same communication window; arcade input/CIC bridge ([U-6120](../../unknowns/U-6120-aleck64-jamma-and-io-mapping.md)) |
| `0x1FD0_0000`–`0x7FFF_FFFF` | Cartridge bus, domain 1 | Candidate mapping for E90 extra video or board I/O (unverified) |
| `0x8000_0000`–`0xFFFF_FFFF` | External SysAD (halts retail N64) | N64brew reports Aleck 64 attaches CPU-only SDRAM here \[2] ([U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)) |

> **Note on `0x8000_0000`:** In the VR4300, unmapped virtual segments `KSEG0`
> (`0x8000_0000`–`0x9FFF_FFFF`) and `KSEG1` (`0xA000_0000`–`0xBFFF_FFFF`)
> strip the top 3 bits to reach physical addresses `0x0000_0000`–`0x1FFF_FFFF`.
> Physical addresses at or above `0x8000_0000` are only reachable through a
> TLB entry (or 64-bit `XKPHYS`). The exact physical address, window size, and
> mirroring of the auxiliary SDRAM remain **unknown** until confirmed by
> guest TLB setup or PCB tracing ([U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)).

## 4. PIF, boot sequence, and `CIC-NUS-5101`

### 4.1 PIF boot ROM

MAME's `aleck64` BIOS set declares `pifdata.bin` (2048 bytes, CRC32 `5ec82be9`,
SHA-1 `9174eadc0f0ea2654c95fd941406ab46b9dc9bdd`) alongside two 128-byte
auxiliary lookup ROMs (`normpnt.rom`, `normslp.rom`, also present in MAME's
retail `n64` set) \[3]\[8]. Notably, that 2048-byte SHA-1 matches the
2048-byte retail NTSC PIF ROM+RAM dump cited in
[docs/research/n64/hardware.md §2.14](../n64/hardware.md#214-firmware).
Whether the Aleck 64 motherboard mounts the exact same 1984-byte `PIF-NUS` mask
ROM as retail NTSC `NUS-001` (with the 64-byte trailing region being RAM/init
bytes), or a distinct revision not yet separately dumped, is recorded as
[U-6115](../../unknowns/U-6115-aleck64-pif-rom-identity.md).

As with retail N64, **no firmware bytes enter this repository**. Exact mode
will require the owner's verified PIF ROM image by hash; direct boot from the
documented post-boot state follows the same policy as
[ADR-0059 §6](../../adr/0059-nintendo-64-family.md#6-start-of-the-machine).

### 4.2 `CIC-NUS-5101` lockout chip

All Aleck 64 cartridges are reported to carry **`CIC-NUS-5101`** instead of
the consumer `6101..6106` / `7101..7106` parts (`consensus` \[2]\[3]\[7]):

- **Seed:** Secondary tooling and flashcart reports give **`0xAC`**
  (`single-source` \[7]).
- **IPL3 checksum:** As on retail N64, the boot ROM computes the rolling
  checksum over the 4032-byte IPL3 at cartridge offset `0x40..0x1000` using the
  CIC seed and sends the 48-bit result to the PIF to match the CIC's stored
  value. The exact expected 48-bit checksum value for `CIC-NUS-5101` and
  whether `5101` implements a custom 15-byte challenge transform (like `6105`)
  or simple bit-inversion were **not** verified from primary sources during
  this session ([U-6116](../../unknowns/U-6116-aleck64-cic-5101-checksum-and-challenge.md)).
- **ROM header category:** Byte `0x3B` uses `'Z'` (*Aleck 64 Game Pak*)
  (`consensus` \[2]).

## 5. Cartridge ROM board and save memory

On the modular E92 board, cartridges connect to the PI bus (domain 1 ROM at
`0x1000_0000`, domain 2 save memory at `0x0800_0000`) through a proprietary
arcade edge connector physically incompatible with retail `NUS-001` \[4]\[5].
Released titles are typically up to **32 MiB** of mask ROM (smaller puzzle and
mahjong games occupy less). The E90 board (*Magical Tetris Challenge*) solders
ROMs directly onto the mainboard rather than using a cartridge slot \[3]\[5].

Save hardware across the catalog uses standard N64-compatible non-volatile
mechanisms to retain high scores, coin bookkeeping, and operator settings:

- **Serial EEPROM** (4 Kbit = 512 B or 16 Kbit = 2048 B) on Joybus channel 4
  (commands `0x04` / `0x05`).
- **Battery-backed SRAM** (32 KiB typical) in PI domain 2 (`0x0800_0000`).

No confirmed use of retail 128 KiB FlashRAM, 96 KiB banked SRAM, Controller
Pak, Transfer Pak, or cartridge RTC was found in reviewed sources. Per-title
PCB-verified save types and exact ROM sizes remain open
([U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md)).

## 6. JAMMA, arcade controls, DIP switches, and coin I/O

Aleck 64 adapts retail N64's Joybus input architecture for arcade cabinets
while adding standard JAMMA wiring (`single-source` \[3]\[5]):

- **JAMMA edge connector:** Supplies power, 15 kHz RGB + sync, mono speaker
  audio, Coin, Service, Test, and standard player inputs.
- **Dedicated 4-port serial connectors:** Next to the JAMMA edge, the board
  exposes four 3-wire serial connectors (VCC, GND, Data — matching Joybus
  electrical topology) for official Aleck 64 control panels that support
  hybrid digital/analog joysticks \[5].
- **Joybus/PIF vs dedicated I/O:** It is not yet settled from primary
  schematics which signals (JAMMA buttons, Coin 1/2, Service, Test, Tilt,
  DIPSW1, DIPSW2) arrive as synthesized Joybus controller reports through the
  PIF versus dedicated motherboard latches mapped into the PI/cartridge/external
  address space ([U-6120](../../unknowns/U-6120-aleck64-jamma-and-io-mapping.md)).
- **DIP switches:** MAME's `aleck64` driver models two 8-bit DIP banks
  (`DIPSW1`, `DIPSW2`) with active-low bit polarity covering coinage (3 bits),
  player/cabinet configuration, language, and demo sound \[3]. The exact
  physical bus address, register width, and whether each game interprets them
  identically remain open ([U-6121](../../unknowns/U-6121-aleck64-dipswitch-registers-and-polarity.md)).
- **Coin meters and lockouts:** Output latch addresses, pulse polarity, and
  power-loss retention ownership between motherboard NVRAM and cartridge
  EEPROM/SRAM require schematic or hardware verification
  ([U-6122](../../unknowns/U-6122-aleck64-coin-counters-and-lockouts.md)).
- **Mahjong / special panels:** Table titles (*Super Real Mahjong VS*,
  *Hi Pai Paradise*, *Hi Pai Paradise 2*) use dedicated multi-button Mahjong
  panels rather than standard JAMMA joysticks. Whether those panels speak a
  multiplexed Joybus protocol (or Randnet-like matrix) or dedicated I/O ports
  is tracked in [U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md).

## 7. Video, audio, and special PCB hardware

- **Video (15 kHz RGB):** The RCP Video Interface produces the digital pixel
  stream (filtered by AA, divot, de-dither, gamma, and resampling inside the
  VI — matching retail N64), converted to **15 kHz RGB** with sync on the
  JAMMA edge connector for standard CRT arcade monitors (`consensus` \[4]\[5]).
  DAC part numbers, sync polarity, and any analog filter differences from the
  retail NTSC encoder remain [U-6112](../../unknowns/U-6112-aleck64-rgb-video-output-and-dac.md).
- **Audio:** Driven by the RCP Audio Interface (16-bit stereo PCM mixed by RSP
  microcode and VR4300, no separate sound chip). The board provides both stereo
  RCA outputs and an amplified mono speaker output on the JAMMA harness \[3].
  Exact DAC/amplifier parts and mono-summing circuit remain
  [U-6113](../../unknowns/U-6113-aleck64-audio-amp-and-routing.md).
- ***Magical Tetris Challenge* (E90) extra video layer:** Multiple independent
  sources (including `ares` release notes explaining why `ares` v142 excluded
  the title, plus MAME and ROM-hacking research) report that the E90 board
  contains an **additional undocumented playfield video/overlay chip** (and
  associated CHR/tile data) responsible for compositing the Tetris playfield
  over the N64 background \[4]\[10]. Without it, only a black box appears
  over the playfield. Exact chip identity, registers, address mapping, and
  compositing rules are completely open
  ([U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md),
  [U-6126](../../unknowns/U-6126-aleck64-e90-vs-e92-board-delta.md)).

## 8. Released game catalog

Eleven commercial titles are documented for the Seta Aleck 64 (1998–2004,
Japan). Set names follow MAME naming conventions for interoperability
([ADR-0075 §3](../../adr/0075-arcade-family.md#3-media-contract)); no ROM
bytes, dumps, or keys are included. Verify exact publisher credits, board
revisions, ROM sizes, and save chips per PCB before committing layer-2 recipes
([U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md)).

| Set name | Title | Year | Developer / publisher | Genre / panel notes | Board / special hardware |
|---|---|---:|---|---|---|
| `11beat` | *Eleven Beat: World Tournament* | 1998 | Hudson Soft / Seta | Soccer / standard | E92 cart |
| `mtetrisc` | *Magical Tetris Challenge* | 1998 | Capcom / Seta | Puzzle / standard | **E90 PCB**, extra playfield video chip ([U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md)) |
| `starsldr` | *Star Soldier: Vanishing Earth* | 1998 | Hudson Soft / Seta | Vertical shooter / standard | E92 cart (arcade variant of N64 release) |
| `vivdolls` | *Vivid Dolls* | 1998 | Visco | Area-capture puzzle / standard | E92 cart |
| `srmvs` | *Super Real Mahjong VS* | 1999 | Seta | Mahjong / Mahjong panel | E92 cart ([U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md)) |
| `mayjin3` | *Mayjinsen 3* | 2000 | Seta | Shogi (table game) | E92 cart (verify panel type) |
| `doncdoon` | *Don-chan Puzzle: Hanabi de Doon!* | 2003 | Aruze | Puzzle / standard | E92 cart |
| `kurufev` | *Kuru Kuru Fever* | 2003 | Aruze / Takumi | Puzzle / standard | E92 cart |
| `twrshaft` | *Tower & Shaft* | 2003 | Aruze / Altron | Falling-block puzzle / standard | E92 cart |
| `hipai` | *Hi Pai Paradise* | 2003 | Aruze / Seta | Mahjong / Mahjong panel | E92 cart ([U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md)) |
| `hipai2` | *Hi Pai Paradise 2* | 2004 | Aruze / Seta / Paon | Mahjong / Mahjong panel | E92 cart ([U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md)) |

*Note:* Clone sets exist in MAME (for example `srmvsa` for *Super Real Mahjong
VS*) and should be registered with `parent` once hash inventories are
extracted from a pinned MAME revision under the
[third-party data policy](../../process/CLEAN-ROOM.md#third-party-data-in-the-repository-owner-delegation-2026-12-17).

## 9. Known unknowns (`U-6110..U-6129`)

Board-specific gaps only. Shared VR4300, RSP, RDP, VI, AI, PI, SI, PIF, and
Joybus questions stay in the retail N64 range `U-5100..U-5199`.

- **Board, memory, clocks, A/V (`U-6110..U-6114`):**
  - [U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md) — RDRAM capacity (4 vs 8 MiB) and auxiliary CPU-only SDRAM decode.
  - [U-6111](../../unknowns/U-6111-aleck64-clocks-and-rcp-revision.md) — Crystal frequencies and VR4300/RCP silicon revisions across E90 and E92.
  - [U-6112](../../unknowns/U-6112-aleck64-rgb-video-output-and-dac.md) — 15 kHz RGB DAC, sync polarity, and analog filter deltas vs retail NTSC.
  - [U-6113](../../unknowns/U-6113-aleck64-audio-amp-and-routing.md) — Audio DAC, JAMMA mono summing, amplifier, and RCA output routing.
  - `U-6114` — spare.
- **Boot, PIF, `CIC-NUS-5101`, and cartridge board (`U-6115..U-6119`):**
  - [U-6115](../../unknowns/U-6115-aleck64-pif-rom-identity.md) — Aleck 64 PIF ROM identity vs retail NTSC `PIF-NUS` and auxiliary BIOS files.
  - [U-6116](../../unknowns/U-6116-aleck64-cic-5101-checksum-and-challenge.md) — `CIC-NUS-5101` expected 48-bit IPL3 checksum, seed verification, and challenge rule.
  - [U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md) — PI-bus cartridge map, max ROM size, and per-title save memory types.
  - [U-6118](../../unknowns/U-6118-aleck64-rom-header-and-pi-timing.md) — `'Z'` header conventions and PI Domain 1/2 bus timings.
  - `U-6119` — spare.
- **JAMMA, I/O, DIP switches, and special panels (`U-6120..U-6124`):**
  - [U-6120](../../unknowns/U-6120-aleck64-jamma-and-io-mapping.md) — Split between Joybus/PIF inputs and dedicated motherboard I/O registers.
  - [U-6121](../../unknowns/U-6121-aleck64-dipswitch-registers-and-polarity.md) — DIPSW1 and DIPSW2 physical addresses, width, polarity, and latch timing.
  - [U-6122](../../unknowns/U-6122-aleck64-coin-counters-and-lockouts.md) — Coin meter/lockout outputs, boot switch sampling, and credit retention.
  - [U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md) — Mahjong control panel protocol / matrix scan wiring.
  - `U-6124` — spare.
- **Special board hardware (`U-6125..U-6129`):**
  - [U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md) — *Magical Tetris Challenge* (E90) extra playfield video chip.
  - [U-6126](../../unknowns/U-6126-aleck64-e90-vs-e92-board-delta.md) — Full PCB delta between Seta E90 and E92 (including any Seta custom ICs).
  - `U-6127..U-6129` — spare.

## 10. References

1. TopEmu, [Nintendo 64 hardware research](../n64/hardware.md) and [ADR-0059](../../adr/0059-nintendo-64-family.md) (baseline retail `NUS-001` contract).
2. N64brew wiki, *CIC-NUS*, *ROM Header*, *Memory Map*, *PIF-NUS*, and *Joybus Protocol*, <https://n64brew.dev/wiki/Main_Page> (documents `CIC-NUS-5101`, category `'Z'`, and Aleck 64 CPU-only SDRAM on the external SysAD region).
3. MAME contributors, `src/mame/nintendo/aleck64.cpp` (historically `src/mame/drivers/aleck64.c`), <https://github.com/mamedev/mame> (referenced for PCB revision notes E90/E92, `aleck64` BIOS filenames, DIP switch definitions, and set names; pin a commit hash before Stage 2 implementation).
4. ares project, v142 and v144 release notes and `ares/n64/system/system.cpp`, <https://ares-emu.net/> and <https://github.com/ares-emulator/ares> (Aleck 64 support notes, PIF ROM requirement, and exclusion of *Magical Tetris Challenge* due to undocumented extra video chip).
5. Arcade-Projects community threads on Seta Aleck 64 E90/E92 PCBs, JAMMA harness, 4-port hybrid digital/analog serial connectors, and 15 kHz RGB output, <https://www.arcade-projects.com/>.
6. Secondary PCB parts notes listing `TC59S1616AFT` SDRAM and 8 MiB RDRAM / 4 MiB CPU-only SDRAM on E92 (`single-source`, verify against PCB photos for [U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)).
7. Community CIC tooling and flashcart documentation (`sc64deployer` / SummerCart64 / `ipl3checksum`) reporting `CIC-NUS-5101` seed `0xAC` (`single-source`, verify checksum for [U-6116](../../unknowns/U-6116-aleck64-cic-5101-checksum-and-challenge.md)).
8. MAME `aleck64` BIOS inventory listing `pifdata.bin` (2048 bytes, CRC32 `5ec82be9`, SHA-1 `9174eadc0f0ea2654c95fd941406ab46b9dc9bdd`), `normpnt.rom` (128 bytes), and `normslp.rom` (128 bytes) — cross-checked against retail NTSC PIF hash in [../n64/hardware.md §2.14](../n64/hardware.md#214-firmware).
9. Micro-64 and community Aleck 64 conversion notes regarding EEPROM 4 Kbit / SRAM save configurations on flashcarts (`single-source`, verify per PCB for [U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md)).
10. ROMhacking / community documentation of the *Magical Tetris Challenge* E90 playfield/CHR overlay issue when run on retail N64 hardware.
