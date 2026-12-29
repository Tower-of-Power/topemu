<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo NES-based arcade boards hardware research (Vs. System and PlayChoice-10)

- 2026-12-29 · Nintendo Vs. UniSystem, Vs. DualSystem and PlayChoice-10 · Arcade driver proposals `vs_unisystem`, `vs_dualsystem`, `playchoice10`
- [Implementation plan and reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md) · [NES / Famicom contract](../../adr/0029-nes-family.md)
- Boundary: **FamicomBox / FamicomStation** is explicitly excluded from this arcade family ([§5](#5-boundary-against-famicombox)).

Nintendo produced two distinct families of coin-operated arcade hardware built
around the Ricoh `RP2A03` CPU/APU and RGB-output derivatives of the `RP2C02`
PPU: the **Vs. System** (1984, deployed as single-board **Vs. UniSystem** and
twin-board **Vs. DualSystem** cabinets) and the **PlayChoice-10** (1986,
deployed as dual-monitor and single-monitor 10-slot cabinets). Both reuse the
core Ricoh `RP2A03` instruction set, APU, and DMA architecture already
implemented in TopEmu, while departing from the retail NTSC NES in video
encoding (direct 9-bit RGB PPUs with custom scrambled palettes or register
swaps), arcade I/O, coin/DIP wiring, nametable RAM capacity, protection ASICs,
and — in Vs. DualSystem and PlayChoice-10 — multi-CPU, dual-screen cabinet
topologies.

## Evidence and limits

[Confidence policy](../../process/CLEAN-ROOM.md). **N** cites the `NESdev` Wiki
hardware reference pages (`hw-measured` where die-shot or logic-analyser
measurements are cited, `consensus` where independent hardware tests and
emulators agree). **S** cites official Nintendo Vs. System and PlayChoice-10
operator and service documentation (`official` for cabinet wiring, connectors,
DIP assignments, and operator-visible behaviour). **M** cites MAME (`vsnes.cpp`,
`playch10.cpp`, `rp5h01.cpp`, `ppu2c0x.cpp`), and **E** cites Mesen2
(`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, the pinned baseline NES reference
in `CLEAN-ROOM.md`). Agreement across independent `N` + `M` + `E` counts as
`consensus`; claims backed by only one emulator or secondary description are
tagged `single-source`. **Choice** marks a proposed clean-room model; **unknown**
links to [§7](#7-known-unknowns) (`U-6160..U-6189`). Addresses, register
offsets, and masks are hexadecimal. No ROM, BIOS, security PROM, palette dump,
or copied lookup table is included. No board, firmware, game, or reference
emulator was executed for this study.

## 1. System taxonomy and delta vs retail NTSC NES

**N1–N7, S1–S2, M1–M3, E1–E3.** Every board in scope builds on the NTSC
`21.477272 MHz` (`236,250,000 / 11 Hz`) Ricoh `RP2A03` master domain, but each
replaces composite television video with RGBS arcade video and adds cabinet
supervision or multi-board interconnects.

| Subsystem | Retail NTSC `NES-001` | Vs. UniSystem | Vs. DualSystem | PlayChoice-10 | FamicomBox (out of scope) |
|---|---|---|---|---|---|
| Main game CPU | 1× `RP2A03G` (÷12) | 1× `RP2A03` / `E` / `G` (÷12) | 2× `RP2A03` / `E` / `G` (Master + Slave) | 1× `RP2A03G` (÷12) | 1× `RP2A03G` (÷12) |
| Supervisor CPU | None | None | None (symmetric peer `RP2A03`s) | 1× Zilog Z80 (`4.0 MHz`) | None (6502 menu ROM) |
| Game PPU | 1× `RP2C02G` (composite) | 1× `RP2C03B`/`G`, `RP2C04-0001..0004`, or `RC2C05-01..05` | 2× `RP2C03`/`RP2C04`/`RC2C05` (independent per side) | 1× `RP2C03B` (RGB) | 1× `RP2C02G` (composite) |
| Video output | 1× NTSC composite | 1× 15 kHz RGBS (`256×240`) | 2× 15 kHz RGBS (`256×240` × 2) | Dual CRT (Z80 menu + `RP2C03B` game) or switched single CRT | 1× NTSC composite / RF |
| PPU odd-frame dot skip | Yes (`89,342` / `89,341`) | No (`89,342` always, U-6160) | No (`89,342` always, U-6160) | No (`89,342` always, U-6160) | Yes (retail `RP2C02G`) |
| CPU WRAM (`$0000`) | 2 KiB | 2 KiB | 2 KiB per CPU | 2 KiB | 2 KiB |
| Board RAM (`$6000`) | Cartridge-only | 2 KiB onboard (4× mirrored) | 2 KiB **shared** (Master `$4016.2` gated) | Cartridge-only | Cartridge-only |
| Nametable RAM | 2 KiB (cart mirroring) | **4 KiB** onboard (hardwired 4-screen) | **4 KiB** per PPU (hardwired 4-screen) | 2 KiB (standard cart mirroring) | 2 KiB (standard cart mirroring) |
| Cabinet I/O | `$4016`/`$4017` pads | `$4016`/`$4017` pads, coins, service, 8 DIPs; `$4020` coin counter | Per-side `$4016`/`$4017`, cross-IRQ `$4016.1`, 16 DIPs, watchdog | Z80 I/O ports (coins, 16 DIPs, `Channel`/`Enter`/`Reset`, timer) + gated NES pads | `$5000–$5007` regs, keyswitch, CATV billing |
| Light gun | Direct bits 3–4 on `$4017` | **8-bit serial shift** via `$4016`/`$4017` bit 0 | 8-bit serial shift | Retail NES Zapper (`$4017` bits 3–4) | Retail NES Zapper |
| Media & security | Single 72-pin cart + 10NES CIC | 6× 8 KiB EPROM sockets or daughterboard; RGB PPU / protection ASIC | Twin ROM banks (Master + Slave); RGB PPU / protection ASIC | Up to 10 PC10 carts (NES ROM + `8 KiB` `INST-ROM` + `RP5H01` PROM) + Z80 BIOS | 15 game slots + 1 BIOS cart + `3198`/`3199` slot CICs |

## 2. Ricoh RGB PPUs (`RP2C03B`/`G`, `RP2C04-0001..0004`, `RC2C05-01..05`)

**N1, N2, N3, M3, E1, `consensus` unless marked.** Every Vs. System and
PlayChoice-10 game screen is generated by an RGB-output member of the Ricoh
`2C0x` PPU family. The raster fetch pipeline, scroll registers (`v`/`t`/`x`/`w`),
OAM evaluation, sprite-0 hit, sprite overflow, and `/NMI` timing derive from
the NTSC `RP2C02`, with four architectural differences that directly affect
core emulation and presentation.

### 2.1 Internal 64×9-bit palette ROM, 3-bit DACs, and colour emphasis

1. **Direct RGB generation (`hw-measured` N1, N2).** Instead of synthesizing a
   12-phase composite NTSC chroma carrier, `RP2C03`, `RP2C04`, and `RC2C05`
   index a mask-programmed `64 × 9`-bit internal palette ROM using the 6-bit
   post-grayscale palette index (`0x00..=0x3F`). Each entry supplies three
   3-bit digital levels `(R, G, B)` in `0..=7` driving on-die 3-bit resistor
   DACs and a composite sync pin (`RGBS`).
2. **Emphasis saturates channels to full scale (`hw-measured` N1, N2).** On
   composite `RP2C02`, `PPUMASK` bits 5–7 attenuate the complementary chroma
   phases. On all Ricoh RGB PPUs (`RP2C03`, `RP2C04`, `RC2C05`), setting
   `PPUMASK` bit 5 (Red), bit 6 (Green), or bit 7 (Blue) forces the
   corresponding 3-bit DAC output to its maximum level `7`, overriding the ROM
   entry for that channel. Setting all three emphasis bits (`$E0`) drives every
   visible pixel to full white `(7, 7, 7)`. Exact analog DAC linearity and
   monitor termination curves are tracked in `U-6160`.
3. **No odd-frame pre-render dot skip (`consensus` N2, M3, E1; `U-6160`).**
   Composite `RP2C02G` skips pre-render dot `(261, 340)` on odd frames when
   rendering is enabled to adjust NTSC chroma phase. Because RGB PPUs generate
   no NTSC colour subcarrier, `RP2C03B`/`G`, `RP2C04-0001..0004`, and Vs.
   `RC2C05-01..04` emit strictly `341 × 262 = 89,342` dots on every frame
   (`29,531,250 / 491,381 Hz ≈ 60.098478 Hz`). (By contrast, the later
   consumer `RC2C05-99` inside the Sharp Famicom Titler is documented to
   restore dot-skip timing; `U-6160` tracks silicon-level confirmation across
   every arcade `2C0x` revision, along with `$2004` readback and warm-up gate
   parity against `RP2C02E` vs `RP2C02G`.)

### 2.2 PPU variants, palette permutations, and `RC2C05` register protection

| PPU part | Used in | Palette ROM | `$2000` / `$2001` | `$2002` low bits (`bits 4..0` / mask) | NES 2.0 byte 13 low nibble | Confidence |
|---|---|---|---|---|---|---|
| `RP2C03B` / `RP2C03G` | PlayChoice-10 (`B`), early Vs. titles (`B`/`G`: *Vs. Tennis*, *Vs. Baseball*, *Vs. Duck Hunt*) | Standard 2C03 64×9-bit RGB map (distinct from composite 2C02: `$1D` black, missing some dark greys) | Normal | Open-bus I/O latch (`bits 4..0`) | `$0` (`RP2C03B`), `$1` (`RP2C03G`) | `hw-measured` N1, N2 |
| `RP2C04-0001` | Vs. System (e.g., *Vs. Baseball* alt, *Vs. Hogan's Alley*, *Vs. Pinball*, *Vs. Urban Champion*) | Scrambled permutation #1 of the 64×9-bit RGB palette | Normal | Open-bus I/O latch | `$2` | `hw-measured` N1, N2 |
| `RP2C04-0002` | Vs. System (e.g., *Vs. Castlevania*, *Vs. Mach Rider*, *Vs. Slalom*, *Vs. Top Gun*) | Scrambled permutation #2 | Normal | Open-bus I/O latch | `$3` | `hw-measured` N1, N2 |
| `RP2C04-0003` | Vs. System (e.g., *Vs. Dr. Mario*, *Vs. Excitebike*, *Vs. Gooney/Goonies*, *Vs. Gumshoe*) | Scrambled permutation #3 | Normal | Open-bus I/O latch | `$4` | `hw-measured` N1, N2 |
| `RP2C04-0004` | Vs. System (e.g., *Vs. Super Mario Bros.*, *Vs. Ice Climber*, *Vs. Gradius*, *Vs. Clu Clu Land*) | Scrambled permutation #4 | Normal | Open-bus I/O latch | `$5` | `hw-measured` N1, N2 |
| `RC2C05-01` | Vs. System (*Vs. Ninja Jajamaru-kun*) | Standard 2C03 RGB map | **Swapped** (`$2000` ↔ `$2001`) | Unconfirmed (`U-6161`: game does not test ID) | `$8` | `single-source` N2, M3 |
| `RC2C05-02` | Vs. System (*Vs. Mighty Bomb Jack*) | Standard 2C03 RGB map | **Swapped** (`$2000` ↔ `$2001`) | Low bits return `$1D` (game masks `$3F` expecting `$3D` when bit 5 set, or `$1D` in `bits 4..0`; `U-6161`) | `$9` | `consensus` N2, M3, E1 |
| `RC2C05-03` | Vs. System (*Vs. Gumshoe* alt, *Vs. TKO Boxing*, *Vs. Atari R.B.I. Baseball*) | Standard 2C03 RGB map | **Swapped** (`$2000` ↔ `$2001`) | `bits 4..0` return `$1C` (mask `$1F`) | `$A` | `consensus` N2, M3, E1 |
| `RC2C05-04` | Vs. System (*Vs. Super Xevious*, *Vs. Platoon*, *Vs. Freedom Force*) | Standard 2C03 RGB map | **Swapped** (`$2000` ↔ `$2001`) | `bits 4..0` return `$1B` (mask `$1F`) | `$B` | `consensus` N2, M3, E1 |
| `RC2C05-05` | Vs. System (catalogued in NES 2.0; *Vs. Mahjong* / rare kits) | Standard 2C03 RGB map | **Unsettled** (`U-6161`: NES 2.0 notes normal order vs swapped) | `bits 4..0` return `$00` (mask `$1F`, `U-6161`) | `$C` | `single-source` N2 |

- **`RC2C05` swap semantics (`consensus` N2, M3, E1).** On `RC2C05-01..04`,
  CPU writes to `$2000` (and mirrors `$2008`, …, `$3FF8`) target `PPUMASK`,
  while writes to `$2001` (and mirrors `$2009`, …, `$3FF9`) target `PPUCTRL`
  (including NMI enable and nametable select). Reads of `$2000`/`$2001` remain
  write-only and return the PPU I/O decay latch.
- **`$2002` ID vs I/O decay latch (`U-6162`).** On `RC2C05-02..04`, reading
  `$2002` drives the fixed chip-ID bits onto `D4..D0` instead of returning the
  decayed I/O latch. Whether that read refreshes `bits 4..0` of the internal
  I/O decay latch for subsequent reads of write-only registers is unverified on
  silicon (`U-6162`).
- **Palette ROM provenance.** All four `RP2C04-0001..0004` 64×9-bit palette
  permutations and the `RP2C03` 64×9-bit palette are hardware-measured facts
  recovered from decapped/readout Ricoh silicon (`N1`, `M3`). At implementation
  time, TopEmu derives its 9-bit RGB tables from the documented silicon RGB
  triplets (`0..=7` per channel) and cites the hardware measurement directly;
  no emulator lookup table is copied here.

## 3. Nintendo Vs. UniSystem and Vs. DualSystem

### 3.1 Board revisions, clocks, and memory map

**S1, N4, M1, E1–E2.** Nintendo manufactured Vs. mainboards across revisions
`MDS-01` through `MDS-05`. A **Vs. UniSystem** board populates one CPU/PPU
half (6× 28-pin 8 KiB EPROM sockets: `1A–1D` for 32 KiB PRG-ROM `$8000–$FFFF`,
`2A–2B` for 16 KiB CHR-ROM `$0000–$1FFF`, or a daughterboard header plugging
into the CPU/PPU ROM sockets). A **Vs. DualSystem** board ("Red Tent" sit-down
cabinet or upright twin-monitor cabinet) populates **both** halves —
**Master (Primary)** and **Slave (Secondary)** — on one shared PCB (`MDS-01`..
`05`), driven from a single `21.477272 MHz` (`236,250,000 / 11 Hz`) master
crystal (or matched twin clocks; `U-6169`).

| CPU Address | Size | Vs. UniSystem | Vs. DualSystem (Master / Slave) | Notes & Confidence |
|---|---:|---|---|---|
| `$0000–$07FF` | 2 KiB | Local CPU WRAM (mirrored to `$1FFF`) | Local CPU WRAM per side (mirrored to `$1FFF`) | Same as retail NES (`consensus`) |
| `$2000–$2007` | 8 B | Local RGB PPU ports (mirrored to `$3FFF`) | Local RGB PPU ports per side (mirrored to `$3FFF`) | `$2000`/`$2001` swapped on `RC2C05-01..04` (`consensus`) |
| `$4000–$4015` | 22 B | Local `RP2A03` APU & `$4014` OAM DMA | Local `RP2A03` APU & `$4014` OAM DMA | Early boards may carry rev-0 `RP2A03` (`U-6169`) |
| `$4016` | 1 B | R: P1 serial, Service, DIP 1–2, Coins 1–2, ID=0; W: `OUT0..2` | R: Side P1 serial, Service, DIP 1–2, Coins 1–2, ID (`0`=Master / `1`=Slave); W: `OUT0` strobe, `OUT1` peer `/IRQ`, `OUT2` CHR bank + (Master) shared RAM select | Arcade I/O & inter-CPU bus ([§3.2](#32-arcade-io-4016-4017-4020-and-control-swaps), `consensus`) |
| `$4017` | 1 B | R: P2 serial, DIP 3–8; W: APU Frame Counter | R: Side P2 serial, DIP 3–8; W: APU Frame Counter | Frame counter write unchanged (`consensus`) |
| `$4020` | 1 B | W: Coin counter pulse (bit 0) / watchdog pet | W: Per-side coin counter pulse / watchdog pet | Exact decode mask & watchdog in `U-6167`, `U-6168` |
| `$5000–$5FFF` | 4 KiB | Open bus unless protection sub-board fitted | Open bus (no known DualSystem protection ASIC) | Tengen/Namco `$5E00/$5E01` & `$54FF..$578F` ([§3.4](#34-vs-mappers-daughterboards-and-protection-asics)) |
| `$6000–$7FFF` | 8 KiB | 2 KiB onboard static RAM (mirrored 4× across `$6000–$7FFF`) | **2 KiB shared static RAM** (mirrored 4×), accessible only to the side selected by Master `$4016.2` | Unowned side reads open bus / `$FF` (`U-6166`) |
| `$8000–$FFFF` | 32 KiB | PRG-ROM (`1A–1D` sockets or daughterboard mapper) | Independent PRG-ROM per side (`1A–1D` Master, `6A–6D` Slave) | *Vs. Gumshoe* banks `$8000–$9FFF` via `$4016.2` (`U-6175`) |

**PPU Address Space (`$0000–$3FFF`):** Each Vs. PPU has **4 KiB of dedicated
nametable RAM** wired for permanent **4-screen mirroring** (`$2000–$2FFF`,
mirrored to `$3EFF`), eliminating cartridge-controlled H/V mirroring on the
motherboard (`consensus` N4, M1, E1). On standard Mapper 99 boards, `$0000–$1FFF`
maps one of two 8 KiB CHR-ROM banks selected by `$4016.2` (`OUT2`).

### 3.2 Arcade I/O (`$4016`, `$4017`, `$4020`) and control swaps

**S1, N4, N5, M1, E2 (`consensus` for bit positions; edge timing in `U-6167`,
`U-6168`).**

```text
Port    Dir  Bit 7        Bit 6       Bit 5       Bit 4      Bit 3      Bit 2          Bit 1        Bit 0
$4016   R    CPU ID*      Coin 2      Coin 1      DIP 2      DIP 1      Service credit Unused/Zpr   Joy 1 serial
$4017   R    DIP 8        DIP 7       DIP 6       DIP 5      DIP 4      DIP 3          Unused       Joy 2 serial
$4016   W    —            —           —           —          —          OUT2 (CHR/RAM) OUT1 (IRQ)   OUT0 (Strobe)
$4020   W    —            —           —           —          —          —              —            Coin counter
```

`*` **CPU ID (`$4016` bit 7):** `0` on Vs. UniSystem and on the Vs. DualSystem
Master (Primary) board; `1` on the Vs. DualSystem Slave (Secondary) board,
allowing identical or shared code paths to identify their board role (`consensus`
N4, M1).

1. **8-bit joystick shift registers (`$4016.0` / `$4017.0`).** Latching `OUT0`
   (`1 -> 0`) captures 8 bits per player in the standard NES bit order
   `(A, B, Button1/Start1, Button2/Start2, Up, Down, Left, Right)`, with two
   cabinet-level quirks:
   - **Start/Select cabinet mapping:** Vs. control panels provide an 8-way
     joystick, two action buttons (`A`, `B`), and shared `1P Start` / `2P Start`
     buttons (no dedicated `Select` button). Depending on the game's cabinet
     harness, `1P Start` and `2P Start` map onto serial bits 2 and 3 (the
     retail `Select` and `Start` slots), and some games swap which slot is
     polled as `Start`.
   - **Swapped Player 1 / Player 2 ports (`NES 2.0` byte 15 `$04` vs `$05`).**
     Several Vs. titles (notably *Vs. Super Mario Bros.*, *Vs. Ice Climber*,
     *Vs. Pinball*, *Vs. Raid on Bungeling Bay*, *Vs. Hogan's Alley*, *Vs.
     Wrecking Crew*) read Player 1 from `$4017.0` and Player 2 from `$4016.0`,
     while others read Player 1 from `$4016.0` and Player 2 from `$4017.0`.
     TopEmu models this strictly as **per-set cabinet wiring metadata** in the
     Arcade set recipe — never as a title-keyed core hack.
2. **Vs. Zapper (`N5`, `M1`, `E2`, `U-6168`).** Unlike the retail NES Zapper
   (which exposes light-sense and trigger in parallel on `$4017` bits 3 and 4),
   the arcade Vs. Zapper (*Vs. Duck Hunt*, *Vs. Hogan's Alley*, *Vs. Gumshoe*,
   *Vs. Freedom Force*) attaches an **8-bit serial shift register** to bit 0 of
   the configured controller port (`$4016.0` or `$4017.0`). After an `OUT0`
   strobe, 8 sequential reads return: bits `0..=3 = 0`, bit `4 = 1` (hardware
   presence signature polled by the game at boot), bit `5 = 0`, bit `6 =`
   optical light-sense (`1` when dark / `0` when lit, or inverted per board
   check — confirm polarity and CRT photodiode decay window in `U-6168`), and
   bit `7 =` trigger (`1` when pulled).
3. **Coins, Service, DIPs, and `$4020` (`S1`, `N4`, `M1`, `U-6168`).** Coin
   chutes 1 and 2 (`$4016` bits 5–6) and the Service credit switch (`$4016`
   bit 2) are active-high transient pulses polled during VBlank. Writing bit 0
   of `$4020` pulses the cabinet electromagnetic coin counter coil. DIP
   switches 1–8 split across `$4016` bits 3–4 (DIP 1–2) and `$4017` bits 2–7
   (DIP 3–8); Vs. DualSystem carries two independent 8-switch banks (one per
   CPU).

### 3.3 Vs. DualSystem shared RAM, cross-CPU IRQ, and watchdog

**S1, N4, M1, E1–E2 (`consensus` for topology; arbitration & timing in `U-6166`,
`U-6167`).**

1. **Shared 2 KiB RAM (`$6000–$7FFF`).** Only **one** 2 KiB static RAM chip
   serves `$6000–$7FFF` for both CPUs on a DualSystem board (mirrored four times
   across `$6000–$7FFF`). The **Master CPU's `$4016` bit 2 (`OUT2`)** drives
   the bus multiplexer deciding which CPU owns the shared RAM (`consensus` N4,
   M1: when Master clears/sets `OUT2`, access flips between Master and Slave;
   the Slave's `OUT2` selects only its own CHR bank and never steals RAM
   ownership). Exact polarity verification, bus-release gate delay during a
   concurrent Slave access, and unowned-side read value (open bus vs `$FF`) are
   recorded in `U-6166`.
2. **Cross-CPU IRQ handshake (`$4016` bit 1 / `OUT1`).** Each CPU's `$4016.1`
   (`OUT1`) drives an active-low interrupt request line into the **peer** CPU's
   `/IRQ` pin (Master `OUT1` → Slave `/IRQ`; Slave `OUT1` → Master `/IRQ`).
   Software coordinates shared-RAM handoffs by asserting `OUT1` low to wake
   the peer and returning `OUT1` high to release it (`U-6167` records exact
   latch vs level semantics and reset clearing).
3. **Watchdog timer (`S1`, `M1`, `U-6167`).** DualSystem boards include a
   hardware watchdog circuit that resets the board if software stops servicing
   it within its timeout period (nominally ~1.2–1.5 s). Exact pet address/edge
   and whether the watchdog resets Master alone or both CPUs simultaneously are
   tracked in `U-6167`.
4. **Dual-screen video & audio (`S1`, `M1`, `U-6169`).** Master and Slave PPUs
   drive two independent 15 kHz RGBS CRT monitors (e.g., *Vs. Wrecking Crew*,
   *Vs. Balloon Fight*, *Vs. Tennis*, *Vs. Baseball*, *Vs. Mahjong*, *Vs. Ice
   Climber* Dual, *Vs. Raid on Bungeling Bay*, *Vs. Pinball*, *Vs. Clu Clu
   Land*). Both `RP2A03` APUs output audio to separate cabinet speakers (one
   per side of the Red Tent / upright) or a mono mix depending on cabinet
   harness (`U-6169`).

### 3.4 Vs. mappers, daughterboards, and protection ASICs

**N4, N6, N7, M1, E1 (`consensus` for banking; ASIC edge cases in `U-6174`,
`U-6175`).**

| Mapper / Board | Representative Vs. titles | Banking & bus behaviour | Delta vs retail `top-cart::nes` |
|---|---|---|---|
| **Mapper 99** (Base Vs. mainboard) | *Vs. Super Mario Bros.*, *Vs. Duck Hunt*, *Vs. Excitebike*, *Vs. Clu Clu Land*, *Vs. Wrecking Crew*, *Vs. Balloon Fight*, *Vs. Tennis*, *Vs. Baseball*, *Vs. Ice Climber*, *Vs. Pinball*, *Vs. Hogan's Alley*, *Vs. Mach Rider* | 32 KiB fixed PRG (`$8000–$FFFF`); two 8 KiB CHR banks switched by `$4016.2` (`OUT2`); 2 KiB onboard RAM at `$6000–$7FFF`; 4-screen CIRAM | **New** (small: 1 CHR bit + `$4016.2` hook) |
| **Mapper 99 (40 KiB PRG)** | *Vs. Gumshoe* | Same as Mapper 99, plus `$4016.2` (`OUT2`) also switches the lower 8 KiB PRG window `$8000–$9FFF` between bank 0 and bank 1 while `$A000–$FFFF` stay fixed to the remaining 24 KiB (`U-6175`) | **New** (40 KiB PRG variant of Mapper 99) |
| **Mapper 151** (Vs. Konami VRC1) | *Vs. The Goonies*, *Vs. Gradius* | Electrically Konami `VRC1` (iNES Mapper 75: 3× 8 KiB PRG + fixed last 8 KiB, 2× 4 KiB CHR) mounted on a Vs. daughterboard with hardwired 4-screen CIRAM (ignoring `$9000.0` mirroring bit) and Vs. `$6000–$7FFF` RAM | **Reuse** existing `top-cart::nes::tier2` Mapper 75 with 4-screen override |
| **Mapper 206** (`Namco 108` / `DxROM`) | *Vs. Battle City*, *Vs. Star Luster*, *Vs. Babel no Tou*, *Vs. Sky Kid*, *Vs. Valkyrie no Bouken*, *Vs. Super Xevious*, *Vs. Atari R.B.I. Baseball*, *Vs. TKO Boxing* | 2× 8 KiB switched PRG + 16 KiB fixed PRG, 2× 2 KiB + 4× 1 KiB CHR (`$8000/$8001` mask `$E001`), no scanline IRQ; Vs. 4-screen CIRAM + `$6000–$7FFF` RAM | **Reuse** existing `top-cart::nes::mmc3` (`Mmc3Revision::DxRom`) + optional protection overlay |
| **Mapper 67** (`Sunsoft-3`) | *Vs. Fantasy Zone* | 16 KiB switched + 16 KiB fixed PRG, 4× 2 KiB CHR, 16-bit CPU-cycle IRQ counter (`$8000–$F800`); Vs. 4-screen / RAM wiring (`U-6175`) | **Reuse** existing `top-cart::nes::tier2::sunsoft3` |
| **Mapper 1** (`MMC1`), **Mapper 2** (`UNROM`), **Mapper 4** (`MMC3`) | *Vs. Castlevania* (2), *Vs. Top Gun* (2), *Vs. Trojan* (2), *Vs. Dr. Mario* (1), *Vs. Mighty Bomb Jack* (1), *Vs. Platoon* (68/1/4 variants), *Vs. Freedom Force* (4), *Vs. Slalom* (1) | Standard retail ASIC/discrete banking mounted on Vs. daughterboards with Vs. 4-screen CIRAM and onboard `$6000–$7FFF` RAM decode (`U-6175`) | **Reuse** existing `top-cart::nes` (`mmc1`, `discrete`, `mmc3`) |

**Tengen / Namco `$5000–$5FFF` protection sub-boards (`N6`, `M1`, `E1`, `U-6174`):**

1. **Vs. Atari R.B.I. Baseball (`NES 2.0` Vs. hardware type `1`):** Sits on a
   Mapper 206 daughterboard with a PAL/discrete protection counter at `$5E00`
   (write resets internal index to `0`) and `$5E01` (read returns the current
   byte and increments index: returns `$00` on reads `0..=2` and `$B4` on read
   `3` before wrapping/continuing; `consensus` N6, M1, E1).
2. **Vs. TKO Boxing (`NES 2.0` Vs. hardware type `2`):** Sits on a Mapper 206
   daughterboard with `$5E00` (write resets 5-bit index to `0`) and `$5E01`
   (read steps through a fixed 32-byte hardware-defined sequence; exact
   out-of-sequence/reset behaviour in `U-6174`).
3. **Vs. Super Xevious (`NES 2.0` Vs. hardware type `3`):** Sits on a Mapper
   206 daughterboard responding to reads/writes across `$54FF`, `$5678`,
   `$578F`, and `$5567` with a small protection state machine returning fixed
   handshake bytes (`consensus` for boot check, undocumented edge cases in
   `U-6174`).

## 4. Nintendo PlayChoice-10

### 4.1 Dual-processor architecture and clocks

**S2, N7, M2, E3 (`consensus` for architecture; exact crystal phasing in
`U-6180`).** PlayChoice-10 is an arcade multi-game showcase built from two
loosely coupled subsystems on the `PC10-CPU` motherboard:

1. **NES Game Subsystem:** One NTSC `RP2A03G` CPU/APU and one `RP2C03B` RGB PPU
   clocked by a `21.477272 MHz` (`236,250,000 / 11 Hz`) crystal, 2 KiB CPU WRAM,
   2 KiB PPU CIRAM (using each cartridge's standard mirroring — **not** Vs.
   4-screen), and standard 2-player NES controls + retail-compatible Zapper
   interface (`$4017` bits 3–4). The Z80 supervisor controls the game side
   solely via hardware gating lines: `NESRST` (reset hold/release), `CSEL0..3`
   (which of the 10 cartridge slots is connected to the NES CPU/PPU buses),
   `DISPMASK` (video blank/mux), and `SNDMASK` (audio mute/unmute). There is
   **no** shared RAM or data bus between the Z80 and the `RP2A03`.
2. **Z80 Menu & Timer Supervisor:** One Zilog **Z80** clocked at **`4.0 MHz`**
   (`U-6180`), executing a `16 KiB` BIOS ROM (`8T`), backed by `4 KiB` of
   system RAM (`2 KiB` `8V` + `2 KiB` `8W`), `2 KiB` of menu video RAM (`8R`),
   an `8 KiB` character generator ROM, and three `82S129` (`256 × 4`) bipolar
   RGB colour PROMs. A periodic vertical-blank / timer **NMI** (~60 Hz, gated
   by `NMIEN`, `U-6180`) drives the coin countdown timer, attract menu, and
   instruction screen updates.

### 4.2 Z80 memory map, control latches, and `RP5H01` security

**S2, M2 (`single-source` M2 corroborated by S2 schematics; edge details in
`U-6181`, `U-6182`, `U-6183`).**

```text
Z80 Addr       Size   Access  Device / Function
$0000–$3FFF    16 KiB R       BIOS Program ROM (slot 8T; differs between dual- and single-monitor)
$8000–$87FF     2 KiB R/W     System RAM bank 0 (slot 8V)
$8800–$8FFF     2 KiB R/W     System RAM bank 1 (slot 8W; NVRAM / bookkeeping candidate, U-6183)
$9000–$97FF     2 KiB R/W     Menu Video RAM (slot 8R: 32×32 tiles × 2 bytes: tile index + attr/palette)
$C000–$DFFF     8 KiB R       Active slot INST-ROM (/INST ROM SEL; decrypted/gated with RP5H01)
$E000–$EFFF     4 KiB R/W     Active slot RP5H01 Security PROM interface (/IDSEL)
```

**Z80 I/O / Addressable Latch Controls (`74LS259` banks, `S2`, `M2`, `U-6182`):**

- **Output latches:**
  - `NMIEN` — enables/disables periodic Z80 NMI (clearing acknowledges/masks pending NMI).
  - `DISPMASK` — blanks the game CRT on dual-monitor cabinets, or switches the hardware RGB video multiplexer between Z80 menu and `RP2C03B` game on single-monitor cabinets (`U-6181`, `U-6183`).
  - `SNDMASK` — gates/mutes `RP2A03` audio output when on the menu or when game time reaches zero (`U-6183`).
  - `NESRST` — asserts/releases hardware reset on the NES `RP2A03` (and `RP2C03B`, `U-6182`) during slot switching and timer expiry.
  - `CSEL0..CSEL3` — 4-bit slot address selecting active cartridge slot `0..=9` (slots `10..=15` unpopulated / empty).
  - `RP5H01` control lines (`CE`, `CLK`, `RST`, `TEST`) — drives the selected cartridge's `RP5H01` serial security PROM.
  - Cabinet coin-counter coils and panel indicator lamps (`Channel Select`, `Enter`, `Reset` LEDs).
- **Input ports:**
  - Two 8-bit DIP switch banks (16 switches: coinage, initial time per coin, bonus time, free play, cabinet mode, diagnostic tests).
  - Dedicated PC10 cabinet buttons: `Channel Select` (cycles through populated slots), `Enter` (starts/switches game), `Reset` (soft-resets active NES game without losing remaining time), `Game Select` (menu navigation), `Coin 1`, `Coin 2`, `Service`, and `Test`.
  - `RP5H01` readback bits: `DATA` (serial PROM bit output) and `COUNTER_OUT` (terminal/carry output of the 5-bit internal counter).

**`RP5H01` Security PROM & `INST-ROM` (`N7`, `M2`, `U-6182`):** Each
PlayChoice-10 cartridge board holds three logical ROM/PROM devices:
1. Standard NES **PRG-ROM + CHR-ROM + retail NES mapper** (`NROM`, `CNROM`,
   `UNROM`, `MMC1`, `MMC3`, `MMC2`, etc. — identical to retail cartridges
   aside from minor text/timer tweaks in certain releases).
2. **`8 KiB` `INST-ROM`:** Z80-readable game title, instruction text, control
   layout, and hints displayed on the secondary monitor. Stored XOR/bit-gated
   against the cartridge's security PROM output in the hardware path.
3. **`RP5H01` Serial PROM:** A custom Ricoh 64-bit PROM with an internal 5-bit
   counter and enable/test pins. At boot and whenever a slot is scanned, the
   Z80 resets the `RP5H01`, clocks it through its 64-bit sequence, and reads
   `DATA` and `COUNTER_OUT` to confirm that a genuine PlayChoice-10 cartridge
   is seated in that slot before enabling `INST-ROM` display and allowing
   selection. (In legacy iNES `.nes` PC10 dumps, the `8 KiB` `INST-ROM` plus
   16-byte PROM data and 16-byte counter-out tables are appended after CHR-ROM;
   in MAME sets, they are separate verified ROM entries.)

### 4.3 Dual-monitor vs single-monitor video and coin timer

**S2, M2 (`consensus` for cabinet modes; exact scan geometry in `U-6180`,
`U-6181`, `U-6183`).**

- **Dual-monitor cabinet (original upright & countertop):**
  - **Top monitor (Z80 menu CRT):** Driven by the Z80 video generator (`32 × 30`
    or `32 × 28` character tilemap from `$9000–$97FF`, `8×8` characters from
    the `8 KiB` character ROM, 4-bit RGB colour lookup via 3× `82S129` PROMs,
    nominally `256 × 224` active pixels at ~60 Hz, `U-6181`). Shows the 10-game
    menu, remaining time countdown, credit count, and active game's `INST-ROM`
    instructions continuously during gameplay.
  - **Bottom monitor (NES game CRT):** Driven directly by `RP2C03B` (`256 × 240`
    RGBS at `60.098478 Hz`), blanked via `DISPMASK` when no game is active.
- **Single-monitor cabinet (later conversion / tabletop):** Uses a single RGB
  CRT with an analog RGB multiplexer switched by the Z80 (`DISPMASK` / display
  select latch) and a dedicated single-monitor Z80 BIOS revision (`U-6183`).
  The player toggles between the menu/instructions screen and the active NES
  game (or views a timed status banner before returning to gameplay). Exact
  sync switching / genlock behaviour between the Z80 video clock and `RP2C03B`
  is tracked in `U-6180`.
- **Coin timer:** PlayChoice-10 sells **time** rather than lives. Inserting a
  coin adds minutes/seconds according to DIP bank 1/2. The Z80 decrements the
  countdown timer on its periodic NMI while a game runs; players may press
  `Channel Select` + `Enter` at any time to switch to any other populated slot
  while keeping remaining time. When time expires, the Z80 mutes audio
  (`SNDMASK`), blanks or switches video (`DISPMASK`), holds `NESRST`, and
  prompts for additional coins.

## 5. Boundary against FamicomBox

**N8, E3 (`consensus`).** Nintendo's **FamicomBox** (`SSS-CDS`, 1986, and
Sharp's **FamicomStation**) is frequently grouped with PlayChoice-10 because
both hold multiple NES/Famicom cartridges and enforce timed play, but its
hardware belongs to the **retail NES/Famicom console family** rather than the
arcade boards in this study:

- **No Z80, no RGB PPU, no arcade harness.** FamicomBox contains a single
  standard `RP2A03G` and composite `RP2C02G` (`21.477272 MHz` NTSC). Its menu
  and game checksum database execute natively on the `RP2A03G` from a built-in
  BIOS cartridge.
- **16-slot EXP-pin CIC architecture.** FamicomBox mounts up to 15 game slots
  plus 1 BIOS slot using `3198`/`3199` slot CIC chips addressed over cartridge
  `EXP` pins and onboard registers at `$5000–$5007`.
- **Hotel/kiosk management interface.** Instead of arcade JAMMA coin chutes and
  DIP banks, FamicomBox exposes a physical front-panel multi-position keyswitch
  and a hotel CATV billing/tamper connector (`PLAY`/`ALERT` lines).

Consequently, **FamicomBox is out of scope** of `docs/research/nes-arcade/` and
`Family::Arcade` (ADR-0075). If implemented later, it belongs as an explicit
console/kiosk profile or expansion under `System<Nes>` (ADR-0029), reusing
retail `RP2C02G` composite output rather than an arcade cabinet driver.

## 6. Behaviour and quirks

1. **RGB emphasis brightens instead of darkening (`hw-measured` N1, N2).**
   Software ported from retail NES to Vs. System or PlayChoice-10 that sets
   `PPUMASK` emphasis bits to darken a pause screen turns the screen bright
   pastel or solid white on `RP2C03`/`RP2C04`/`RC2C05`.
2. **No odd-frame dot skip on arcade RGB PPUs (`consensus` N2, M3, E1;
   `U-6160`).** Frame length is fixed at `89,342` dots (`714,736` half-master
   ticks), eliminating the alternating `89,341`-dot short frame of retail
   `RP2C02G`.
3. **`RC2C05` register swap and status ID (`consensus` N2, M3, E1; `U-6161`,
   `U-6162`).** Swapping `$2000`/`$2001` occurs at CPU port decode; `PPUCTRL`
   and `PPUMASK` internal behaviour is unchanged once decoded. Reading `$2002`
   must inject the chip's ID mask into `bits 4..0` (and preserve `VBlank`,
   `Sprite0`, `Overflow` in `bits 7..5`).
4. **Vs. 4-screen CIRAM overrides mapper mirroring (`consensus` N4, M1, E1).**
   Even when a daughterboard carries `VRC1` (Mapper 151), `MMC1`, `MMC3`, or
   `Sunsoft-3`, the Vs. motherboard provides 4 KiB of hardwired 4-screen
   nametable RAM.
5. **Vs. `$4016.2` (`OUT2`) serves double duty (`consensus` N4, M1; `U-6166`,
   `U-6175`).** On UniSystem Mapper 99 it switches the 8 KiB CHR bank (and on
   *Vs. Gumshoe*, also the `$8000–$9FFF` PRG bank); on DualSystem, Master
   `OUT2` additionally arbitrates ownership of the shared 2 KiB RAM at
   `$6000–$7FFF`.
6. **Vs. Zapper is serial, PlayChoice-10 Zapper is parallel (`consensus` N5,
   S2, M1–M2; `U-6168`).** Reusing the retail NES Zapper model works directly
   for PlayChoice-10, whereas Vs. System requires the 8-bit serial Zapper
   adapter on `$4016.0` / `$4017.0`.
7. **PlayChoice-10 Z80 and `RP2A03` are bus-isolated (`consensus` S2, M2;
   `U-6180`, `U-6182`).** The Z80 never reads or writes NES RAM; all
   supervision happens through `CSEL0..3`, `NESRST`, `DISPMASK`, `SNDMASK`,
   and the per-cart `INST-ROM` + `RP5H01` pins.

## 7. Known unknowns

Shared Ricoh `RP2A03` CPU, APU, DMA, and base `RP2C02` pipeline unknowns stay
in the NES ledger (`U-1100..U-1199`). The following entries cover NES-arcade
hardware gaps reserved in `U-6160..U-6189`:

- [U-6160](../../unknowns/U-6160-nes-arcade-rgb-ppu-timing-and-dac.md) — RGB PPU silicon revision (`$2004`, warm-up, dot skip) and 3-bit DAC linearity.
- [U-6161](../../unknowns/U-6161-nes-arcade-rc2c05-ids-and-swap.md) — `RC2C05-01` and `RC2C05-05` `$2002` IDs and `$2000`/`$2001` swap status.
- [U-6162](../../unknowns/U-6162-nes-arcade-rc2c05-status-latch.md) — `RC2C05` `$2002` ID interaction with PPU internal I/O decay latch.
- [U-6166](../../unknowns/U-6166-vs-dualsystem-shared-ram-arbitration.md) — Vs. DualSystem shared 2 KiB RAM polarity, handoff latency, and unowned reads.
- [U-6167](../../unknowns/U-6167-vs-dualsystem-irq-and-watchdog.md) — Vs. DualSystem cross-CPU IRQ latch semantics and watchdog reset period.
- [U-6168](../../unknowns/U-6168-vs-io-coin-and-zapper-timing.md) — Vs. coin-pulse conditioning, `$4020` coil strobe, and serial Zapper optical window.
- [U-6169](../../unknowns/U-6169-vs-board-revisions-and-audio-mix.md) — Vs. `MDS-01..05` `RP2A03` silicon revisions and DualSystem audio mixing.
- [U-6174](../../unknowns/U-6174-vs-protection-asic-state-machines.md) — Tengen/Namco Vs. protection ASICs (`$5E00/$5E01`, Super Xevious) edge cases.
- [U-6175](../../unknowns/U-6175-vs-mapper99-and-daughterboard-decode.md) — Vs. daughterboard `$6000–$7FFF` RAM decode and *Vs. Gumshoe* `$4016.2` switch timing.
- [U-6180](../../unknowns/U-6180-pc10-clocks-and-z80-nmi-source.md) — PlayChoice-10 Z80 4 MHz clock source, NMI generator, and single-monitor sync switch.
- [U-6181](../../unknowns/U-6181-pc10-menu-video-timing-and-dac.md) — PlayChoice-10 Z80 menu raster geometry, `DISPMASK`, and 82S129 DAC levels.
- [U-6182](../../unknowns/U-6182-pc10-latches-rp5h01-and-slot-switch.md) — PlayChoice-10 `74LS259` power-on state, `RP5H01` edge timing, and `NESRST` PPU scope.
- [U-6183](../../unknowns/U-6183-pc10-bios-revisions-and-audio-gate.md) — PlayChoice-10 single/dual BIOS strapping, `SNDMASK` path, and retained RAM.

## 8. References

References record hardware facts and observations; no implementation text or
lookup table is imported from any reference.

- **N1** — `NESdev` Wiki, *PPU palettes* (`2C03`, `2C04`, `2C05` 64×9-bit mask
  ROM, 3-bit DAC, full-scale RGB emphasis), <https://www.nesdev.org/wiki/PPU_palettes>.
- **N2** — `NESdev` Wiki, *PPU variants* and *NES 2.0* (`RP2C03B`/`G`,
  `RP2C04-0001..0004`, `RC2C05-01..05` register swaps, `$2002` IDs, absence of
  odd-frame dot skip, byte 13/15 encodings),
  <https://www.nesdev.org/wiki/PPU_variants>, <https://www.nesdev.org/wiki/NES_2.0>.
- **N3** — `NESdev` Wiki, *PPU registers* and *PPU rendering* (base `2C02`
  timing and warm-up comparison), <https://www.nesdev.org/wiki/PPU_registers>.
- **N4** — `NESdev` Wiki, *Vs. System* and *iNES Mapper 099* (`$4016`/`$4017`/
  `$4020`, 4-screen CIRAM, DualSystem shared 2 KiB RAM, cross-CPU IRQ,
  *Vs. Gumshoe* 40 KiB PRG banking), <https://www.nesdev.org/wiki/Vs._System>,
  <https://www.nesdev.org/wiki/INES_Mapper_099>.
- **N5** — `NESdev` Wiki, *Zapper* (retail `$4017` parallel vs Vs. System
  8-bit serial Zapper protocol), <https://www.nesdev.org/wiki/Zapper>.
- **N6** — `NESdev` Wiki, *iNES Mapper 151* (Vs. VRC1), *iNES Mapper 206*
  (Namco 108 / DxROM), *iNES Mapper 067* (Sunsoft-3), and Vs. protection
  sub-boards (*RBI Baseball*, *TKO Boxing*, *Super Xevious*),
  <https://www.nesdev.org/wiki/INES_Mapper_151>,
  <https://www.nesdev.org/wiki/INES_Mapper_206>.
- **N7** — `NESdev` Wiki, *PlayChoice-10* (`INST-ROM`, `RP5H01` security PROM,
  Z80 supervisor overview), <https://www.nesdev.org/wiki/PlayChoice-10>.
- **N8** — `NESdev` Wiki, *FamicomBox* (`SSS-CDS`, 16-slot EXP-pin CICs,
  `$5000–$5007` registers, keyswitch, CATV interface),
  <https://www.nesdev.org/wiki/FamicomBox>.
- **S1** — Nintendo of America, *Vs. DualSystem / Vs. UniSystem Service Manual
  & Schematics* (`MDS-01`..`MDS-05` cabinet wiring, DIP switches, coin chutes,
  shared RAM and dual CRT harnesses). `official`.
- **S2** — Nintendo of America, *PlayChoice-10 Operation, Maintenance and
  Service Manual* (`PC10-CPU` schematics, dual-monitor and single-monitor
  wiring, 10-slot backplane, DIP settings, operator tests). `official`.
- **M1–M3** — MAME contributors, pinned reference
  [`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f):
  **M1** `src/mame/nintendo/vsnes.cpp` (Vs. UniSystem / DualSystem boards,
  protection sub-boards, set declarations); **M2**
  `src/mame/nintendo/playch10.cpp` and `src/devices/machine/rp5h01.cpp`
  (PlayChoice-10 Z80 memory/latch map, menu video, `RP5H01`, set declarations);
  **M3** `src/devices/video/ppu2c0x.cpp` (`RP2C03`/`RP2C04`/`RC2C05` variants).
- **E1–E3** — Mesen2 contributors, pinned NES reference
  [`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES):
  **E1** `Core/NES/NesPpu.cpp` and Vs. PPU/protection handlers; **E2**
  `Core/NES/Input/VsControlManager.h` and `Core/NES/Mappers/VsSystem/`; **E3**
  NES 2.0 header handling for PlayChoice-10 and FamicomBox.
- **T** — TopEmu audited baseline
  [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d):
  `crates/top-6502/`, `crates/top-ppu/`, `crates/top-apu/`, `crates/top-nes/`,
  `crates/top-cart/src/nes/`, `crates/top-z80/`, `crates/top-core/src/nes/`,
  `crates/top-arcade/`, `crates/top-machine-arcade/`, and
  `crates/top-session/src/arcade/`.
