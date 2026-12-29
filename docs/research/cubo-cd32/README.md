<!-- SPDX-License-Identifier: MPL-2.0 -->
# Cubo CD32 (C.D. Express) hardware research

- **Date:** 2026-12-29
- **Status:** clean-room research study for a proposed `cubo_cd32` driver under
  `Family::Arcade` / `System::Arcade` ([ADR-0075](../../adr/0075-arcade-family.md)).
  No Cubo CD32 driver code exists yet.
- **Companion documents:** [Implementation plan and crate reuse audit](plan.md) ·
  [Retail Amiga CD32 research](../cd32/README.md) ·
  [Amiga CD32 reference contract](../cd32/references.md) ·
  [ADR-0057 (Amiga CD32 family)](../../adr/0057-amiga-cd32-family.md)
- **Unknown range:** `U-6270..U-6289` (`arcade` tag in
  [RANGES.md](../../unknowns/RANGES.md)), layered on top of retail CD32 unknowns
  `U-4900..U-4999`.

## Evidence and provenance

This study was written in our own words following
[CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Retail Amiga CD32 behaviour
inherits from TopEmu's existing [CD32 research](../cd32/README.md),
[reference table](../cd32/references.md), and the `//!` module specifications
in `crates/top-m68020`, `crates/top-aga`, `crates/top-paula`,
`crates/top-cia8520`, `crates/top-akiko`, `crates/top-cd32`, and
`crates/top-machine-cd32` (all audited at `main` commit
`2e19e69f4257be9a15838d8b08dcaac3ed11185d`).

Cubo CD32-specific facts come from public hardware databases, archived
release notes, forum threads, and public descriptions of the MAME
`src/mame/amiga/cubo.cpp` driver and WinUAE 3.6.0+ Cubo CD32 support. The
source code of `cubo.cpp`, WinUAE's Cubo expansion code, and any firmware or
PIC dump were **not** opened or inspected line-by-line during this session. No
board, BIOS, disc image, PIC image, or reference emulator was executed. Every
claim that has not been verified directly against a primary schematic, PCB
measurement, or pinned driver source file is explicitly labelled with its
confidence level and, where open, filed under `U-6270..U-6289`.

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):

| Level | Meaning in this study |
| --- | --- |
| `official` | Manufacturer manual (Commodore, Motorola) for the retail CD32 core |
| `consensus` | Multiple independent hardware databases or technical references agree |
| `single-source` | One secondary reference, release note, or emulator summary |
| `unknown` | Not settled by the evidence reviewed here → filed in `docs/unknowns/U-6270..U-6289` |

No Cubo CD32 claim in this study is `hw-measured`.

## 1. System overview and physical architecture

The **Cubo CD32** (often marketed as *Sistema Cubo CD32*) is an Italian
coin-operated arcade conversion platform produced by **C.D. Express** (Milan,
Italy) beginning around 1994–1995 and remaining active into at least 1999
[C1][C2][C3][C4]. Rather than designing a bespoke arcade motherboard, C.D.
Express mounted a **stock retail Commodore Amiga CD32** console onto a metal
or composite baseplate and attached two external assemblies [C1][C2][C3]:

1. **Rear expansion connector board:** plugs into the retail CD32's 182-pin
   rear expansion bay, exposing the CPU bus, analog RGB/sync video signals,
   audio, and cabinet I/O lines [C1][C3][R7].
2. **JAMMA adapter board:** links via cabling to the rear expansion board,
   controller connectors, and audio path to adapt the console to a standard
   56-pin JAMMA arcade cabinet (power, 15 kHz RGB monitor, coin chutes, panel
   switches, and speakers) [C1][C3].

Later cabinet configurations and software revisions additionally mention
onboard **DIP switches**, a **Microchip PIC** security microcontroller,
auxiliary **serial touchscreen** support (MicroTouch protocol), expansion
**NVRAM**, an **RTC**, and payout/hopper-related peripherals for gambling and
prize-style releases [C5][C6][C7][C8]. How those additions partition across
distinct hardware revisions is not settled by the public documentation reviewed
here (`U-6287`).

## 2. Delta versus retail Amiga CD32

The table below contrasts the retail Amiga CD32 core (already modelled or in
progress in TopEmu under [ADR-0057](../../adr/0057-amiga-cd32-family.md)) with
the Cubo CD32 arcade additions.

| Subsystem | Retail Amiga CD32 | Cubo CD32 delta | Confidence / unknown |
| --- | --- | --- | --- |
| CPU | Motorola MC68EC020 (24-bit bus, 256-byte I-cache, 32-bit data bus with dynamic bus sizing), `X / 2` | Same retail console CPU (14.187580 MHz PAL / 14.318182 MHz NTSC) | `consensus` [R6][C3][C9] |
| Master clock / standard | PAL (`28,375,160 Hz`, 50 Hz) and NTSC (`315,000,000 / 11 Hz`, 60 Hz) console variants | Italian/European deployment strongly suggests PAL; whether NTSC retail units were also converted is unconfirmed | `unknown` (`U-6270`) |
| Chipset | AGA: Alice (8374) + Lisa (4203) + Paula (8364) | Same retail chipset; inherits `U-4901`, `U-4902`, `U-4909`, `U-4962`, `U-4990..U-4996` | `consensus` [R6][C3] |
| CIAs | Two 8520 CIAs (`$BFE001` CIA-A odd, `$BFD000` CIA-B even); Akiko supplies vertical TOD pulse | Same retail CIAs; CIA-A port A/B lines participate in cabinet input wiring in emulator summaries | `single-source` [C8][C9], `U-6280` |
| Akiko | Gate array at `$B80000` (CD host interface, C2P, I²C EEPROM lines, board glue) | Same retail chip; CD drive interface is mandatory for booting commercial discs | `consensus` [R6][C8][C9] |
| Chip RAM | 2 MiB (`$000000..$1FFFFF`) | Same retail 2 MiB Chip RAM | `consensus` [R6][C3] |
| ROM / BIOS | 512 KiB Kickstart 3.1 r40.60 (`$F80000`) + 512 KiB Extended ROM r40.60 (`$E00000`) | Public emulation guides reference standard CD32 r40.60 ROMs; whether any Cubo revision fitted custom/patched ROMs is unverified | `single-source` [C9][C10], `U-6271` |
| Video output | Composite, S-Video, RF; **no stock analog RGB connector** | Rear 182-pin expansion board extracts analog RGB + sync for 15 kHz JAMMA arcade monitors | `consensus` [C1][C3]; exact taps `unknown` (`U-6273`) |
| Audio output | Paula stereo + Akiko CD-DA analogue mix | Routed to JAMMA speaker connector via adapter board; mono vs stereo summing, amp, and CD-DA mute polarity unverified | `consensus` [C1][C3]; mixing `unknown` (`U-6273`, `U-4904`, `U-4906`) |
| Retail NVRAM | 1 KiB I²C serial EEPROM (AT24C08-class) via Akiko `$30`/`$32` | Retained; later Cubo hardware additionally reports expansion NVRAM for arcade bookkeeping/settings | `consensus` for AT24C08 [R5][R12]; extra NVRAM `single-source` [C5][C6] (`U-6276`) |
| Real-time clock (RTC) | None fitted on retail CD32 | Reported on later Cubo expansion revisions (I²C or register-mapped) | `single-source` [C5][C6] (`U-6277`) |
| Operator DIP switches | None | Reported 8-switch bank (`Cubo Switch #1–8` in WinUAE notes) for arcade settings / game behaviour | `single-source` [C5][C7] (`U-6278`) |
| Controls & coins | 2× DE-9 CD32 pads (7-button shift register) + optional mouse/joystick/keyboard | JAMMA joysticks, buttons, Start, Coin 1/2, Service/Test routed through adapter; coin-to-service-mode convention at boot reported in MAME summary | `single-source` [C1][C3][C8] (`U-6272`, `U-6280`) |
| Coin meters / lockouts | None | Common on JAMMA cabinets, but exact Cubo adapter output lines and polarity are unconfirmed | `unknown` (`U-6281`) |
| Hopper / ticket payout | None | Mentioned in context of later gambling/prize titles; exact hardware wiring and revision applicability unconfirmed | `unknown` (`U-6282`) |
| Serial / touchscreen | Auxiliary mini-DIN keyboard; Paula UART (`SERDAT`/`SERPER`) | MicroTouch serial touchscreen reported for titles such as *Eldorado* | `single-source` [C5][C7][C8] (`U-6283`) |
| Security / dongle | None beyond CD-ROM licensed trademark check (`U-4920`) | Microchip PIC microcontroller (PIC12C508 / PIC16-family cited in secondary notes) handling copy protection, game ID, language, and handshake timeout | `single-source` [C5][C6][C7] (`U-6285`, `U-6286`) |
| CD-ROM drive | Double-speed top-loader (~300 KiB/s Mode 1, 75/150 sectors/s) | Same retail drive; commercial titles distributed on CD-ROM (CHD in MAME) | `consensus` [C1][C3][C9] |

### 2.1 Retail CD32 core constants inherited unchanged

The retail CD32 specifications already recorded in
[docs/research/cd32/README.md](../cd32/README.md) and
[ADR-0057](../../adr/0057-amiga-cd32-family.md) govern the base console:

- **Master crystal `X`:** `28,375,160 Hz` (PAL) or `315,000,000 / 11 Hz`
  (NTSC). CPU clock is `X / 2`, 7M/CDAC is `X / 4`, colour clock (`CCK`, one
  DMA slot) is `X / 8`, and CIA `E` clock is `X / 40`.
- **24-bit memory map** (`crates/top-cd32/src/map.rs`):
  - `$000000..$1FFFFF`: 2 MiB Chip RAM (Kickstart overlaid at `$000000..$07FFFF`
    until the first write to CIA-A).
  - `$200000..$9FFFFF`: Zorro II expansion memory space (empty on retail CD32).
  - `$B80000..$B87FFF`: Akiko registers (64-byte block repeated in the lower
    half; `$B88000..$B8FFFF` unassigned).
  - `$BE0000..$BFFFFF`: CIA-B (even, A13=0) and CIA-A (odd, A13=1).
  - `$DFF000..$DFF1FF`: custom chips (Alice, Lisa, Paula), mirrored at
    `$B90000`, `$C00000`, and `$DF0000`.
  - `$DD0000..$DEFFFF`: serial board ID (`$F1` shifted out bit 7 first at
    `$DE1000`).
  - `$E00000..$E7FFFF`: Extended ROM (512 KiB, 16-bit bus).
  - `$E80000..$EFFFFF`: Zorro II autoconfiguration space.
  - `$F00000..$F7FFFF`: Diagnostic / expansion ROM space.
  - `$F80000..$FFFFFF`: Kickstart ROM (512 KiB, 16-bit bus).
- **Interrupts:** Paula encodes 14 `INTREQ` sources across IPL 1–6 (autovectored).
  Akiko joins CIA-A on `PORTS` (level 2, `U-4903`).
- **Firmware reference hashes (secondary, unverified against a file in-repo):**
  - Kickstart 3.1 r40.60 (CD32, 512 KiB): SHA-1 `3525be8887f79b5929e017b42380a79edfee542d` [R15]
  - CD32 Extended ROM r40.60 (512 KiB): SHA-1 `5bef3d628ce59cc02a66e6e4ae0da48f60e78f7f` [R15]
  - Combined 1 MiB image: SHA-1 `9fa14825c40a2475a2eba5cf325bd483c447e7c1` [R15]
  - **Note:** Never commit ROM, BIOS, disc, or PIC binaries. Verify exact Cubo
    arcade BIOS set membership independently (`U-6271`).

## 3. Cubo CD32 expansion, I/O, and security delta

### 3.1 182-pin expansion bus and memory map

The retail CD32 leaves `$200000..$9FFFFF`, `$E80000..$EFFFFF`, and
`$F00000..$F7FFFF` empty on the stock console (`crates/top-cd32/src/map.rs`).
The Cubo CD32 rear expansion card attaches directly to the 182-pin CPU bus
[C1][C3], providing physical access to address, data, interrupt, RGB video,
and power lines.

**Unknown boundary (`U-6275`):** Public documentation reviewed in this session
does not establish the exact 24-bit register addresses, access widths, mirror
masks, or Zorro II autoconfiguration manufacturer/product IDs (if any) used by
the Cubo expansion PCB. Rather than guessing addresses (for instance assuming
`$600000` or `$E80000` holds specific registers), any expansion register map
must be documented from direct PCB inspection or pinned reference review into
`crates/top-arcade-cubo/src/lib.rs` before implementation.

### 3.2 JAMMA adapter, controller ports, and coin/service inputs

Secondary hardware descriptions indicate that early/base Cubo CD32 kits bridge
arcade controls and coins onto the CD32's native input hardware (`CIA-A`,
`JOY0DAT`/`JOY1DAT`, `POTGO`/`POT0DAT`/`POT1DAT`, and controller port
shift-register lines) [C1][C3][C8]:

- **Gamepad emulation / port mirroring:** MAME summaries describe port
  mirroring on `CIA0PORTA`/`CIA0PORTB` and CD32 pad select lines so standard
  Amiga/CD32 software reads arcade joystick directions and buttons through
  `lowlevel.library` or direct hardware registers [C8].
- **Coin inputs and service mode:** Public summaries of `cubo.cpp` report that
  holding **Coin 1** at startup enters operator service/test mode in supported
  games [C8]. Whether Coin 1/2 map solely to DE-9 controller pins/pad buttons
  or to a separate expansion register (and whether a hardware DIP or test pin
  exists independently) is tracked in `U-6272` and `U-6280`.
- **Coin counters, lockouts, and hoppers:** Standard JAMMA cabinets provide
  coin-meter coils and lockout solenoids, and gambling/prize variants mention
  payout hoppers or ticket dispensers [C8][C9]. Neither the pin routing nor the
  output polarity/timeout behaviour is established by the sources reviewed here
  (`U-6281`, `U-6282`).

### 3.3 Serial touchscreen (MicroTouch)

WinUAE 3.6.0 release notes, EAB threads, and MAME `cubo.cpp` summaries agree
that at least some Cubo CD32 titles — *Eldorado* is specifically named on EAB
[C7] — support a **MicroTouch** serial touchscreen controller [C5][C7][C8].

Two wiring hypotheses exist and are **not** settled here (`U-6283`):

1. Connected to **Paula's UART** (`SERDAT`/`SERDATR`/`SERPER`, `$DFF030`/`$DFF018`/`$DFF032`),
   which TopEmu already implements in `crates/top-paula/src/serial.rs`.
2. Connected to an **external UART** on the rear 182-pin expansion board.

The baud rate, framing, MicroTouch command subset, touch coordinate scaling,
and calibration persistence location must also be confirmed before building
touchscreen support. Note that EAB notes WinUAE maps host mouse/lightpen input
to the touchscreen device [C7]; TopEmu should model the serial protocol byte
stream cleanly rather than faking pointer coordinates in guest RAM.

### 3.4 DIP switches, expansion NVRAM, and RTC

WinUAE 3.6.0 release notes and MAME summaries report three additional board
features on later/expanded Cubo CD32 hardware [C5][C6][C7][C8]:

- **DIP switches:** Up to 8 switches (described as `Cubo Switch #1–8` in WinUAE
  discussion) controlling coin/difficulty/region/service options (`U-6278`).
- **Expansion NVRAM:** Separate 8-bit non-volatile storage beyond Akiko's 1 KiB
  AT24C08-class I²C EEPROM, used by arcade titles for bookkeeping, credits, and
  settings (`U-6276`).
- **RTC:** A real-time clock on an I²C bus (or expansion register) for
  timekeeping/bookkeeping on later cabinets (`U-6277`).

None of the exact part numbers, capacities, I²C slave addresses, or bus
attachments are verified from the public summaries reviewed here. All three
must be checked against hardware photos or pinned driver specs prior to
implementation.

### 3.5 Security microcontroller (PIC) and dongle checks

Multiple independent secondary sources (WinUAE 3.6.0 notes, EAB threads, and
MAME `cubo.cpp` summaries) state that Cubo CD32 hardware revisions include a
**Microchip PIC** microcontroller (one EAB thread specifically names
`PIC12C508`; other summaries refer generally to the `PIC16` family) used for
copy protection, game ID verification, and regional/language configuration
[C5][C6][C7][C8].

**Observable failure behaviour:** Public summaries report that if the PIC is
absent, unresponsive, or times out during startup, software displays a security
error (e.g. `"Security checking failed"`) or triggers a timeout reset [C7][C8].

**Clean-room boundary:** This research document records only the existence and
observable contract of the PIC security layer. It contains **no** PIC firmware
dumps, keys, challenge-response tables, or bypass patches. Exact device
part numbers, pin wiring, clock rate, and handshake timing are recorded in
`U-6285`; per-title dongle requirements and board-vs-game binding are recorded
in `U-6286`.

### 3.6 Analog RGB video and arcade audio path

The stock retail Amiga CD32 lacks an external analog RGB connector — it outputs
Composite, S-Video, and RF [R6][R7]. One of the defining functions of the Cubo
CD32 rear expansion card is exposing **15 kHz analog RGB + sync** suitable for
standard JAMMA CRT arcade monitors [C1][C3]. Audio from Paula and Akiko's CD-DA
mixer is likewise routed to the JAMMA edge connector [C1][C3]. Exact tap points,
sync combination (composite sync vs separate H/V), voltage levels, mono/stereo
amplification, and whether the CD32's CIA-A bit 0 CD-audio mute polarity
(`U-4904`) differs across Cubo adapters remain open (`U-6273`).

## 4. BIOS and CD-ROM boot flow

1. **Reset & ROM overlay:** On power-on or reset, Kickstart 3.1 r40.60 is
   overlaid at `$000000..$07FFFF`. The 68EC020 reads initial SSP and PC from
   `$000000` and `$000004`, initializes hardware, and clears the overlay on the
   first write to CIA-A (`crates/top-cd32/src/lib.rs`, quirk 1).
2. **Extended ROM init:** Kickstart transfers control to the CD32 Extended
   ROM at `$E00000`, which brings up `cd.device`, `lowlevel.library`,
   `nonvolatile.library` (Akiko I²C EEPROM), and probes Akiko at `$B80000`
   (testing `$C0CACAFE` / `$CAFE`).
3. **Disc discovery & trademark check:** Akiko issues drive commands to read
   the ISO 9660 volume descriptor and licensed trademark file immediately
   following it (`U-4920`). Because commercial Cubo discs boot through real
   CD32 firmware, Akiko's CD command/DMA/subcode engine (`top-akiko` tickets
   K-4..K-10) is a **hard prerequisite** for booting any Cubo CD32 title.
4. **Cubo software init:** Once the disc executable starts, it checks
   applicable arcade peripherals:
   - Coin / panel / DIP state (entering operator menu if Coin 1 or service
     condition is active at startup [C8]).
   - Optional PIC security handshake (`U-6285`, `U-6286`).
   - Optional expansion NVRAM / RTC initialization (`U-6276`, `U-6277`).
   - Optional serial touchscreen initialization (`U-6283`).
5. **Runtime loop:** Standard AGA rendering (Copper, Blitter, bit-planes,
   sprites, Akiko C2P), Paula + CD-DA audio, continuous coin/input polling, and
   bookkeeping saves.

Whether any Cubo CD32 board fitted a modified Kickstart or Extended ROM instead
of stock r40.60 (`U-6271`), and the exact hardware vs software division of the
service-mode trigger (`U-6272`), remain open.

## 5. Reported software library

The table below lists titles reported across public databases (`amiga.resource.cx`,
Big Book of Amiga Hardware, EAB, and MAME `cubo.cpp` listings) [C1][C2][C3][C8]
[C11]. Set names are cited solely as public catalogue identifiers for future
hash-addressed recipes (`top-arcade`); **no ROMs, BIOSes, CHDs, or hashes are
verified or included in this study.**

| Title | Year (reported) | Reported MAME set id | Genre / notable hardware notes | Confidence |
| --- | --- | --- | --- | --- |
| *Candy Puzzle* (v1.0) | 1995 | `cndypuzl` | Bubble-matching puzzle; standard JAMMA controls | `consensus` [C1][C3][C11] |
| *Harem Challenge* | 1995 | `haremchl` | Adult outline/strip puzzle | `consensus` [C1][C3][C11] |
| *Laser Quiz* / *Laser Quiz Italy* | 1995 | `lsrquiz` | Photo trivia quiz (regional/language editions) | `consensus` [C1][C3][C11] |
| *Laser Quiz 2* (Italy) | — | `lsrquiz2` | Trivia sequel | `consensus` [C1][C11] |
| *Laser Strixx* / *Double Strixx* | 1995 | `lasstixx` | Puzzle/arcade release | `single-source` [C1][C11] |
| *Magic Number* | 1995 | `mgnumber` | Card / number / gambling-style title | `consensus` [C1][C11] |
| *Magic Premium* (v1.1) | 1996 | `mgprem11` | Adult poker / card title | `consensus` [C1][C3][C11] |
| *Gangster Pursuit* | 1995/1996 | `gngstprs` | Arcade title (C.D. Express) | `single-source` [C1] |
| *Camel Racer* | — | `cmlracer` | Arcade racing title (C.D. Express) | `single-source` [C1] |
| *Eldorado* | 1995 | `eldorado` | Reported MicroTouch touchscreen support on EAB | `single-source` [C7][C11] |
| *Odeon Twister* / *Odeon Twister 2* | — / 1999 | `odeontw` / `odeontw2` | Later puzzle/multimedia titles | `consensus` [C1][C4][C11] |
| *Croupier* | — | — | Casino/roulette title; association with Cubo CD32 vs another Italian arcade platform (e.g. Playmark) is **unverified** (`U-6287`) | `unknown` |

Note: Because Cubo CD32 is a retail Amiga CD32 core with arcade I/O, secondary
sources also note that some stock CD32 discs may boot physically in a Cubo
chassis, while Cubo discs check for arcade inputs and/or PIC protection [C1][C3].
Per [ADR-0075 §1](../../adr/0075-arcade-family.md), only actual arcade cabinet
releases belong in `Family::Arcade`; retail console CD32 discs remain under
the `cd32` console system.

## 6. Known unknowns

Cubo CD32-specific unknowns are filed in `U-6270..U-6289` (`arcade` tag):

### Board, clocks, BIOS, and boot (`U-6270..U-6274`)
- [U-6270](../../unknowns/U-6270-cubo-cd32-video-standard.md) — PAL-only vs PAL/NTSC converted consoles.
- [U-6271](../../unknowns/U-6271-cubo-cd32-firmware-delta.md) — Stock r40.60 vs modified Kickstart/Extended ROM revisions.
- [U-6272](../../unknowns/U-6272-cubo-cd32-boot-and-service.md) — Service/test mode entry mechanism (Coin 1 hold vs test switch/DIP).
- [U-6273](../../unknowns/U-6273-cubo-cd32-rgb-video-audio.md) — Analog RGB/sync extraction and arcade audio mixing/mute polarity.

### Expansion bus, NVRAM, RTC, and DIP switches (`U-6275..U-6279`)
- [U-6275](../../unknowns/U-6275-cubo-cd32-expansion-decode.md) — 24-bit addresses, widths, and autoconfig IDs on the 182-pin expansion bus.
- [U-6276](../../unknowns/U-6276-cubo-cd32-extra-nvram.md) — Expansion NVRAM part, capacity, mapping, and persistence beyond Akiko's 1 KiB EEPROM.
- [U-6277](../../unknowns/U-6277-cubo-cd32-rtc-chip.md) — RTC chip identity, bus wiring (I²C vs parallel), and backup power.
- [U-6278](../../unknowns/U-6278-cubo-cd32-dip-switches.md) — Physical DIP switch count, read address/port, and polarity per revision.

### JAMMA, coin, hopper, and touchscreen I/O (`U-6280..U-6284`)
- [U-6280](../../unknowns/U-6280-cubo-cd32-jamma-port-mapping.md) — Exact JAMMA-to-DE-9/CIA/Paula/expansion signal mapping across revisions.
- [U-6281](../../unknowns/U-6281-cubo-cd32-coin-counters-lockouts.md) — Coin meter and lockout output wiring, polarity, and pulse timing.
- [U-6282](../../unknowns/U-6282-cubo-cd32-hopper-payout.md) — Coin payout hopper / ticket dispenser wiring, sensors, and title applicability.
- [U-6283](../../unknowns/U-6283-cubo-cd32-touchscreen-serial.md) — MicroTouch serial port (Paula UART vs expansion UART), framing, and calibration.

### PIC security, dongle protection, and revisions (`U-6285..U-6289`)
- [U-6285](../../unknowns/U-6285-cubo-cd32-pic-interface.md) — PIC microcontroller part, pin wiring, and observable handshake/timeout protocol.
- [U-6286](../../unknowns/U-6286-cubo-cd32-dongle-variants.md) — Per-game security PIC/dongle vs shared board PIC, and failure modes.
- [U-6287](../../unknowns/U-6287-cubo-cd32-board-revisions.md) — Full revision matrix and title assignment (including *Croupier* attribution).

Spare numbers reserved for follow-up research: `U-6274`, `U-6279`, `U-6284`,
`U-6288`, `U-6289`. Retail CD32 unknowns remain in `U-4900..U-4999` (notably
`U-4901`..`U-4912`, `U-4920`, `U-4930`, `U-4963`, `U-4964`, `U-4991`, `U-4995`).

## 7. References

- **Retail CD32 documentation (`R5`–`R7`, `R12`, `R15`):** see
  [docs/research/cd32/README.md](../cd32/README.md#references) and
  [docs/research/cd32/references.md](../cd32/references.md).
- **C1:** Amiga Hardware Database, "Cubo CD32" (C.D. Express),
  <https://amiga.resource.cx/exp/cubo> (secondary; hardware overview, baseplate,
  expansion card, JAMMA adapter, title list).
- **C2:** Big Book of Amiga Hardware, "Cubo CD32" (C.D. Express),
  <https://bigbookofamigahardware.com/> (secondary; Milan origin, cabinet conversion
  overview).
- **C3:** Secondary technical write-ups describing stock CD32 + 182-pin rear
  expansion board + RGB extraction + JAMMA adapter wiring (summarised across
  historical Amiga/arcade archive blogs and museum listings such as
  `museo-computer.it` and `retrovault.ch`).
- **C4:** English Amiga Board (EAB) discussions on Cubo CD32 software lineup and
  *Odeon Twister 2* (1999), <https://eab.abime.net/>.
- **C5:** WinUAE 3.6.0 release notes (January 2018), <https://www.winuae.net/>
  (documents addition of Cubo CD32 support, PIC copy protection, DIP switches,
  MicroTouch touchscreen, NVRAM, and RTC).
- **C6:** AmigaPortal / secondary summaries of WinUAE 3.6.0 Cubo CD32 changelog
  entries (PIC game ID/language settings, NVRAM, RTC).
- **C7:** English Amiga Board (EAB) threads discussing Cubo CD32 DIP switches,
  PIC12C508 / security-check timeout behaviour, and MicroTouch touchscreen usage
  on *Eldorado*, <https://eab.abime.net/>.
- **C8:** MAME project public repository metadata / summaries for
  `src/mame/amiga/cubo.cpp`, <https://github.com/mamedev/mame/blob/master/src/mame/amiga/cubo.cpp>
  (NOT opened line-by-line in this session; referenced only for public driver
  scope: Cubo CD32 arcade driver, CIA/Akiko port mirroring, Coin 1 startup
  service mode note, MicroTouch/NVRAM/RTC hookups).
- **C9:** Arcade Italia / mdk.cab public driver listings for `cubo` /
  `cubo.cpp` (lists MC68EC020, Paula, Akiko, CIA, CHD CD-ROM sets).
- **C10:** Retro-emulation documentation noting standard CD32 Kickstart +
  Extended ROM r40.60 requirement for Cubo sets.
- **C11:** Public MAME software/driver index listings (mdk.cab, emulab.it)
  enumerating `cndypuzl`, `haremchl`, `lsrquiz`, `lsrquiz2`, `lasstixx`,
  `mgnumber`, `mgprem11`, `eldorado`, `odeontw2`.
- **T:** TopEmu repository audited at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`
  (see [plan.md](plan.md#2-topemu-crate-reuse-audit) for exact file and line
  citations).
