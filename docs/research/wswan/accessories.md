<!-- SPDX-License-Identifier: MPL-2.0 -->
# Bandai WonderSwan — Infrared, Network, Sonar and Robot Accessories (ACC1)

- Epic: #2951 (ticket `ACC1`)
- Date: 2026-12-27
- Slug: `wswan`
- Unknown range: `U-4360..U-4419` (new entries from this study: `U-4410..U-4415`; related existing entries: `U-4378`, `U-4380`, `U-4385`)
- Scope: clean-room hardware and protocol research for WonderSwan / WonderSwan Color / SwanCrystal accessories across four categories: infrared transceivers, network and serial adapters, sonar fish-finder hardware, and programmable robotics. Cartridge mappers (Bandai 2001/2003, KARNAK, WonderWitch flash, S-3511A RTC) and the two-console link cable (`LINK1`) are covered only where accessory interfaces build on them.

## Confidence level legend

Every technical claim below carries an explicit ACC1 confidence level mapped directly to the evidence taxonomy in [`docs/process/CLEAN-ROOM.md`](../../process/CLEAN-ROOM.md):

| ACC1 level | `CLEAN-ROOM.md` basis | Meaning |
|---|---|---|
| `confirmed` | `hw-measured`, `official`, or `consensus` | Verified by hardware measurement, official vendor documentation, or independent agreement across ≥ 2 implementations or catalogues with no contradiction. |
| `documented` | `single-source (<name>)` | Explicitly described by one credible technical reference (such as WSdev wiki, a MAME software-list PCB record, `ws-pcb-db`, or a hardware tool repository), not yet independently replicated. |
| `provisional` | `single-source` (secondary) or `inferred` | Reported by secondary summaries, retail catalogues, or reasoned from adjacent hardware evidence; requires primary confirmation before implementation. |
| `unknown` | `unknown` | Missing, unverified, or contradictory in the public record; tracked in `docs/unknowns/U-4410..U-4415` (and existing `U-4378`, `U-4380`, `U-4385`). |

## Executive summary

| Accessory | Category | Console interface | Retail status | Reference emulator support | Recommendation |
|---|---|---|---|---|---|
| WonderWave (`SWJ-7AC001`) | Infrared | EXT 8-pin port (UART, 9,600 bps) | Shipped (2000) | None | Needs hardware capture (`U-4410`) |
| Tanita *mama Mitte'* (`MM-280`) | Infrared (cartridge, `provisional`) | Cartridge slot (`BANDAI 2003` + `led1`) | Shipped (2002-11-03) | None (ROM dumped) | Needs hardware capture (`U-4415`) |
| Communication Cable / WonderLink (`SWJ-888003`) | Serial | EXT 8-pin port (UART, 9,600 / 38,400 bps) | Shipped | Mednafen/Beetle; TopEmu `LINK1` | Already modeled on the bench |
| WonderWitch PC Serial (`PTS-0101` + RS-232 cable) | Serial | EXT 8-pin port (UART) + `BANDAI 2003` flash/RTC | Shipped (2000-07-18) | Flash/RTC partial; no PC XMODEM bridge | Ready for optional host serial endpoint |
| MobileWonderGate (`SWJ-SCC001`) | Network / Serial | EXT 8-pin port (UART, 9,600 bps) + browser cart (`BANDAI 2001`) | Shipped (2000-07-14) | None (ROM dumped) | Partial spec exists; needs command trace (`U-4411`, `U-4412`); host bridge only |
| Handy Sonar (`SWJ-BAN00F`) | Sonar | Cartridge slot (`BANDAI 2001` + `74HCT373A`) | Shipped (1999-05-13) | None (ROMs dumped) | Needs PCB trace / ROM disassembly (`U-4413`) |
| WonderBorg / *Robot Works* (`SWJ-BAN033`/`034`/`035`) | Robot / Infrared | Cartridge slot (`BANDAI 2003` + onboard IR port) | Shipped (2000-08-04) | None (ROMs dumped; MCU undumped) | Needs hardware capture & MCU dump (`U-4414`) |

---

## 1. Shared console interfaces

WonderSwan accessories attach to one of two physical expansion buses: the side **EXT (accessory) 8-pin connector** or the **cartridge slot**. None of the three console SoCs (ASWAN, SPHINX, SPHINX2) contains dedicated infrared, modem, sonar, or robotics registers; accessories either tunnel over the console's asynchronous UART or expose custom circuitry on the cartridge bus (`confirmed` \[W-IO]\[W-EXT]\[W-CART]).

### 1.1 EXT (accessory) 8-pin port

The side EXT port combines power, a two-wire asynchronous UART, and an I²S stereo audio bus \[W-EXT]. Because the console provides only one EXT connector, accessories that plug into it (headphone DAC WonderBeat 9480, Communication Cable, WonderWave, MobileWonderGate adapter, WonderWitch PC cable) are mutually exclusive at any moment (`confirmed` \[W-EXT]\[W-BEAT]).

| Pin (female plug on peripheral) | Signal | Group | Function | Confidence |
|---|---|---|---|---|
| 1 | `GND` | Power | Common ground | `confirmed` \[W-EXT]\[G-EXTF] |
| 2 | `MOSI` (TX) | UART | Console transmit (WonderSwan → accessory) | `confirmed` \[W-EXT]\[G-EXTF] |
| 3 | `MISO` (RX) | UART | Console receive (accessory → WonderSwan) | `confirmed` \[W-EXT]\[G-EXTF] |
| 4 | `+3V` | Power | Nominal ~3.3 V supply to accessory (exact rail tolerance unverified) | `documented` \[W-EXT] |
| 5 | `BCLK` | I²S | Audio bit clock | `confirmed` \[W-EXT]\[G-EXTF] |
| 6 | `LRCK` | I²S | Audio left/right channel clock | `confirmed` \[W-EXT]\[G-EXTF] |
| 7 | `SDAT` | I²S | Audio serial data | `confirmed` \[W-EXT]\[G-EXTF] |
| 8 | `/HDPN` | I²S | Headphone adapter detect (active low) | `confirmed` \[W-EXT]\[G-EXTF] |

**Electrical polarity and framing.** The EXT UART uses inverted logic polarity compared to standard idle-high TTL UARTs (`confirmed` \[W-EXT]\[H-MIST]\[G-EXTF]): WSdev notes inverted polarity \[W-EXT], `ws-extfriend` applies hardware RX/TX GPIO inversion \[G-EXTF], and MiSTer specifies the bit-level convention as idle low, start bit high, data bits inverted, and stop bit low (`documented` \[H-MIST]). Framing is fixed at 8 data bits, no parity, 1 stop bit (8N1), giving 10 bit times per byte (`confirmed` \[W-UART]\[E-MESEN]\[H-MIST]\[E-MED]).

**Console UART registers and timing.** Software controls the UART through two I/O ports, with a third test-mode override (`confirmed` \[W-UART]\[W-IO]\[H-MIST]):

- Port `$B1` (R/W): receive buffer on read, transmit buffer on write (one-byte buffer in each direction).
- Port `$B3` (R): bit 7 UART enable, bit 6 speed select (`0` = 9,600 bps, `1` = 38,400 bps), bit 2 transmit buffer empty, bit 1 receive overrun, bit 0 receive buffer full.
- Port `$B3` (W): bit 7 UART enable, bit 6 speed select, bit 5 write `1` to clear receive overrun (`0x20`). *(Note: WSdev's ASCII bit diagram `ebO. ....` places overrun-clear at bit 5, matching Mesen2, ares, Mednafen, MiSTer, and `top-wswan`; occasional secondary summaries miscount this as bit 4.)*
- Port `$A3` bit 3 (W): UART test speed mode, selecting 192,000 bps (`confirmed` \[W-IO]\[H-MIST]\[G-EXTF]).
- Bit dividers from the 3.072 MHz processor clock (`confirmed` \[H-MIST]\[E-MESEN]\[E-MED]):
  - 9,600 bps: 320 CPU clocks/bit (3,200 clocks/byte; 960 bytes/s max).
  - 38,400 bps: 80 CPU clocks/bit (800 clocks/byte; 3,840 bytes/s max).
  - 192,000 bps (test mode): 16 CPU clocks/bit (160 clocks/byte) (`confirmed` \[H-MIST]\[G-EXTF]).
- Interrupts: level-triggered IRQ 0 (send buffer empty) and IRQ 3 (receive byte waiting), active only while the UART is enabled (`confirmed` for IRQ 0 across \[W-UART]\[E-MESEN]\[E-ARES]\[H-MIST]\[E-MED] and for IRQ 3 across \[W-UART]\[E-ARES]\[H-MIST]\[E-MED]; Mesen2 models only the send interrupt and never sets receive data \[E-MESEN]). Remaining single-buffer and link-reception edge behavior is tracked in [U-4378](../../unknowns/U-4378-wswan-serial-buffer-edges.md) and [U-4385](../../unknowns/U-4385-wswan-link-reception.md).

### 1.2 Cartridge bus and Bandai 2003 GPO pins

The SoC forwards physical memory `0x10000–0xFFFFF` (with `M/IO` high) and I/O ports `$C0–$FF` (8-bit bus, with `M/IO` low), plus a cartridge `/IRQ` input (`documented` \[W-CART]\[W-IO]). Two mapper families matter for accessories:

- **Bandai 2001:** provides only ROM/SRAM/EEPROM banking (`$C0–$C8`). Cartridges that add peripheral hardware on a 2001 board (such as Handy Sonar) must decode additional bus addresses or ports using external logic on the PCB (`documented` \[M-WS]).
- **Bandai 2003 (`LUXSOR2`, TQFP-48):** adds RTC ports (`$CA–$CB`), self-flash control (`$CE`), extended banking (`$CF–$D5`), and **four General-Purpose Output (GPO) pins** on pins 2–5 (`GPO 3`..`GPO 0`) controlled by two I/O registers (`documented` \[W-2003]\[W-2003P]):
  - Port `$CC` (R/W, bits 3..0): GPO data direction (`1` = output, `0` = high-impedance with weak pull-down).
  - Port `$CD` (R/W, bits 3..0): GPO data level (`1` = ~3 V when enabled as output).
  - Power-on state and whether `GPO 0..3` can be read back as external digital inputs remain open in [U-4380](../../unknowns/U-4380-wswan-cartridge-pin-input.md) (`unknown`).

---

## 2. Infrared accessories

### 2.1 WonderWave (`SWJ-7AC001`)

**Product overview.** Bandai's **WonderWave** (`SWJ-7AC001`) is an external infrared transceiver that plugs directly into the WonderSwan EXT port. Secondary Japanese catalogues report a standalone launch on 2000-06-29 at ¥1,500 and compatibility across WonderSwan, WonderSwan Color, and SwanCrystal, as well as software bundles with *Digital Partner* (`SWJ-BAN02F`) and *SD Gundam G Generation Gather Beat* (`SWJ-BAN031`) (`provisional` \[S-WWAVE]; MAME `hash/wswan.xml` independently documents *Digital Partner* serials `SWJ-BAN02C / SWJ-BAN02F` and *Gather Beat* serial `SWJ-BAN030` \[M-WS]). Because the unit occupies the EXT port, headphones cannot be connected simultaneously (`confirmed` \[W-EXT]).

**Electrical and protocol layer.** WSdev's `WonderWave` page (citing WonderWitch community note `waza035`) states that the WonderWave is implemented as a **bi-directional 9,600 bps converter between IrDA and the WonderSwan's EXT-port UART** (`documented` \[W-WAVE]). It introduces no new SoC or cartridge registers: software drives the console UART via ports `$B1` and `$B3` (`documented` \[W-WAVE]\[W-UART]).

- **WonderWitch / PC IrDA compatibility:** Historical WonderWitch user note `waza035` ("WonderWaveでファイル転送") verified file transfer between an IrDA-equipped PC (tested on Windows 95 on an NEC mobio NX, noting other OSes required tweaking) running TransMagic and a WonderWitch cartridge via WonderWave at 9,600 bps (`documented` \[W-WAVE]). Hardware hobbyists on yAronet ("Tribulations avec le WonderWave") noted a small surface-mount PCB connected to the EXT serial/power pins and tested minimal UART terminal routines against IrDA peers (`provisional` \[S-YARO]).
- **Unverified hardware details (`U-4410`):** No public schematic, IC part number (e.g., discrete IrDA SIR encoder/decoder vs. small MCU), or logic-analyzer trace of the EXT pins during an active IR exchange is published. Consequently, the following remain `unknown`:
  1. Whether the WonderWave hardware supports 38,400 bps or is strictly fixed at 9,600 bps.
  2. How half-duplex IR optical echo (TX leaking into the local photodiode) is suppressed on `MISO` (`RX`), and what turnaround delay exists between TX and RX.
  3. Whether the adapter passes raw SIR-encoded UART bytes transparently or requires any control/wake sequence or framing overhead.

**Peer ecosystems and supported software.**

1. **Sony PocketStation cross-platform link:** The WonderWave's flagship commercial use was exchanging monster, unit, and save data between WonderSwan Bandai titles and Sony's PlayStation **PocketStation** peripheral (`provisional` \[S-WWAVE]; *Digital Partner* `SWJ-BAN02C / SWJ-BAN02F` and *Gather Beat* `SWJ-BAN030` are catalogued in MAME \[M-WS]). Secondary catalogues list compatible WonderSwan titles including:
   - *Digimon Adventure 02: Digital Partner* (`SWJ-BAN02C` / bundle `SWJ-BAN02F`) ↔ *Pocket Digimon World* (`provisional` for link pairing \[S-WWAVE]; cart serials `documented` \[M-WS]).
   - *SD Gundam G Generation Gather Beat* (`SWJ-BAN030`, secondary bundle code `SWJ-BAN031`) ↔ *SD Gundam G Generation-F* (`provisional` for link pairing and `SWJ-BAN031` \[S-WWAVE]; `SWJ-BAN030` `documented` \[M-WS]).
   - *Digimon Adventure 02: Tag Tamers* (`SWJ-BAN032`), *D-1 Tamers* (`SWJ-BANC03`), and *SD Gundam Eiyuu Densetsu* Knight/Musha editions (`SWJ-BANC0A`, `SWJ-BANC0B`) (`provisional` \[S-WWAVE]).
   On the PocketStation side, `psx-spx` documents low-level memory-mapped IR hardware (`0x0C800000` `IRDA_MODE`, `0x0C800004` `IRDA_DATA`, `0x0C80000C` `IRDA_MISC`, edge-triggered `INT_INPUT.12` measured with Timer 2) with no universal BIOS protocol — each title drives IR in software (`documented` \[S-PSXSPX]). The exact packet framing, checksums, and timing tolerances used by Bandai's WonderWave ↔ PocketStation titles are `unknown` ([U-4410](../../unknowns/U-4410-wswan-wonderwave-irda-framing.md)).
2. **WonderSwan-to-WonderSwan IR link:** Because WonderWave converts bidirectionally between IrDA and the console's 9,600 bps UART \[W-WAVE], two WonderSwans fitted with WonderWaves can plausibly exchange 9,600 bps serial streams over line-of-sight IR (and WonderWitch homebrew can transfer files over 9,600 bps IrDA), though half-duplex optical contention is expected to prevent full-duplex simultaneous transmission (`provisional` inferred from \[W-WAVE]; exact contention and turnaround behavior `unknown`, [U-4410](../../unknowns/U-4410-wswan-wonderwave-irda-framing.md)).
3. **Other consumer IrDA devices:** Secondary retro hardware notes mention compatibility with the Casio WQV-3 Wrist Camera via IrDA (`provisional` \[S-WWAVE], unverified at protocol level).
4. **Clarification on "Pocket Dream":** None of the primary WonderSwan technical sources inspected (`ws.nesdev.org`, MAME `hash/wswan.xml` and `hash/wscolor.xml` at `43299ee9`, or `remy/ws-pcb-db`) mentions any Bandai, Sony, or third-party WonderSwan-compatible IR peer named "Pocket Dream." Web searches for that phrase return unrelated products (generic "Pocket Dream Console" plug-and-play handhelds and modern mobile titles). Its existence as a WonderSwan IR peer is therefore unverified (`unknown` — recorded explicitly so future work does not conflate Sony's **PocketStation** with an unverified "Pocket Dream" device).

### 2.2 Cartridge-integrated optical / infrared hardware

Two retail WonderSwan cartridges add onboard optical hardware directly on a **Bandai 2003** PCB rather than plugging into the EXT port:

- **WonderBorg / *Robot Works*** (`SWJ-BAN033`/`034`, PCBs `PTS-0123` / `PTS-0123A`) — carries an integrated infrared port (`documented` \[M-WS]); detailed in [Section 5](#5-robot-accessory-wonderborg-and-robot-works).
- **Tanita *mama Mitte'*** (`MM-280`, PCB `WSS-0001-T`, released 2002-11-03): a maternal and infant health-tracking system co-developed by Tanita and Bandai for WonderSwan Color / SwanCrystal. MAME `hash/wscolor.xml` (`mamamit`) and `ws-pcb-db` independently agree on PCB `WSS-0001-T` with SRAM save (`confirmed` \[M-WSC]\[G-PCB]). MAME additionally documents a `BANDAI 2003` mapper, 1 MiB `29LV800TA` flash ROM (CRC32 `F366172E`, SHA-1 `196190b24297008ab4e48b418ff29b2f8d4bc610`), 32 KiB SRAM, 32 kHz crystal + RTC, two unidentified chips (`u2`, `u4`), and an onboard `led1` component (`documented` \[M-WSC]; `ws-pcb-db` lists CRC32 `CC5ABF8D` for its flash dump \[G-PCB], likely reflecting differing writable-flash contents). Secondary coverage reports that the cartridge receives weight/health telemetry wirelessly via infrared from a paired Tanita scale (`provisional` \[S-MITTE]); MAME's `led1` entry alone does not prove IR signaling. How `led1` and any IR receiver connect to `BANDAI 2003` GPO ports (`$CC`/`$CD`) or other bus lines, and what packet format the Tanita scale transmits, are `unknown` ([U-4415](../../unknowns/U-4415-wswan-mama-mitte-cartridge-ir.md)).

---

## 3. Network and serial accessories

### 3.1 Communication Cable / WonderLink (`SWJ-888003`)

Bandai's official two-player link cable (catalogued under model `SWJ-888003`, often informally called WonderLink or the WonderSwan Communication Cable) connects two consoles through their EXT ports (`provisional` for model number \[S-CABLE]; `confirmed` for electrical topology \[W-EXT]\[G-EXTF]\[G-WSMT]).

- **Wiring:** Passive three-wire crossover between the two EXT plugs: Console A pin 2 (`MOSI`/TX) ↔ Console B pin 3 (`MISO`/RX), Console A pin 3 (`MISO`/RX) ↔ Console B pin 2 (`MOSI`/TX), and pin 1 (`GND`) straight-through (`confirmed` \[W-EXT]\[G-EXTF]\[G-WSMT]).
- **HDMI mechanical note:** Male HDMI plugs share an approximate pin pitch with the EXT port and are widely repurposed by DIY adapters (`ws-extfriend`, `WSMtool`), using HDMI pins 15 (`GND`), 11 (`MOSI`), and 7 (`MISO`) (`confirmed` \[W-EXT]\[G-EXTF]\[G-WSMT]). An unmodified straight-through HDMI cable cannot serve as a link cable because it does not cross `MOSI` and `MISO` and lacks the EXT retention sleeve (`documented` \[W-EXT]).
- **Protocol & TopEmu status:** Pure 9,600 or 38,400 bps 8N1 byte stream over ports `$B1`/`$B3` (application framing is game-defined). Already modeled in TopEmu under ticket `LINK1` (`crates/top-wswan/src/serial/link.rs` and `crates/top-runtime/tests/wswan_link.rs`); receive-edge timing and mid-frame speed/enable changes remain tracked in [U-4385](../../unknowns/U-4385-wswan-link-reception.md).

### 3.2 WonderWitch serial interface and FreyaBIOS / FreyaOS

Released by Qute Corporation on 2000-07-18, the **WonderWitch** homebrew development kit pairs a `BANDAI 2003` reflashable cartridge (PCB `PTS-0101`, 512 KiB Fujitsu `MBM29DL400TC` NOR flash, 256 KiB `D442000LGU` SRAM, `S-3511A` RTC; MAME `hash/wscolor.xml` catalogs FreyaOS 1.2.0 CRC32 `8E5E9633` / SHA-1 `d9dd280972ec45e56de98f3d425533dd49713caf` and FreyaOS 1.1.5 CRC32 `45BA7287` / SHA-1 `905cca29fd6188b2c6237b1fb71e89d7b6a1f842`) with a WonderSwan EXT ↔ PC RS-232 serial adapter cable (`confirmed` for `BANDAI 2003`, `MBM29DL400TC`, RTC, release date, and `PTS-0101` across \[W-WW]\[M-WSC]\[G-PCB]; `documented` for ROM hashes and `D442000LGU` SRAM \[M-WSC]).

- **Physical adapter:** Translates between the WonderSwan's inverted EXT UART (`GND`, `MOSI`, `MISO`) and standard PC RS-232 voltage levels (`documented` \[W-WW]\[W-EXT]); modern USB replacements (`ws-extfriend`, `WSMtool`) invert RX/TX in GPIO hardware and expose a standard USB CDC-ACM serial port supporting 9,600, 38,400, and 192,000 bps (`confirmed` \[G-EXTF]\[G-WSMT]).
- **FreyaBIOS `INT $14` communication ABI (`documented` \[W-WWC]):**
  - `AH=$00` `comm_open` / `AH=$01` `comm_close`: enables/disables console UART (baud rate must be configured before `comm_open`).
  - `AH=$02` `comm_send_char`, `AH=$03` `comm_receive_char`, `AH=$04` `comm_receive_with_timeout` (timeout in frames via `CX`).
  - `AH=$05` `comm_send_string`, `AH=$06` `comm_send_block`, `AH=$07` `comm_receive_block`.
  - `AH=$08` `comm_set_timeout` (`BX` RX / `CX` TX frames; `0xFFFF` = wait forever), `AH=$09` `comm_set_baudrate` (`0` = 9,600 bps, `1` = 38,400 bps), `AH=$0A` `comm_get_baudrate`.
  - `AH=$0B` `comm_set_cancel_key`, `AH=$0C` `comm_get_cancel_key`.
  - `AH=$0D` `comm_xmodem`: stateful XMODEM transfer engine (`DS:BX` points to a 16-byte state block: state/error word, mode byte where bit 0 selects Send=0 / Receive=1 and bit 1 enables obfuscation, retry counter, block count, max blocks, block size = 128 bytes, target bank and offset). States progress `$0001` Start → `$0002` Negotiate → `$0003` Block / `$0004` Retry / `$0008` Erase bank → `$0005` Close → `$0007` Done, returning error codes `$8100–$8107` on busy, timeout, RX overrun, cancel, invalid state, lost block, or oversize transfer (`documented` \[W-WWC]).
- **Host tooling:** PC transfer software (Qute's TransMagic, or modern tools over `ws-extfriend`) speaks standard 128-byte XMODEM over 9,600 or 38,400 bps to upload `.fx` executables and obfuscated FreyaOS `.bin` images into the cartridge's SRAM/flash (`documented` \[W-WWC]\[W-WWOS]\[G-EXTF]). Because `top-wswan` already models the UART (`$B1`/`$B3`), `BANDAI 2003` self-flash (`$CE`), and `S-3511A` RTC, supporting WonderWitch host transfers only requires an optional host-side serial/XMODEM endpoint on the bench.

### 3.3 MobileWonderGate (`SWJ-SCC001`)

**Product identity and two-part architecture.** Released on 2000-07-14 by Bandai and NTT DoCoMo at ¥10,200 (game servers closed 2003-03-31; remaining services closed 2004-12-31) (`confirmed` for release date 2000-07-14 across \[G-PCB]\[S-WGATE]; `provisional` for price and shutdown dates \[S-WGATE]), the **MobileWonderGate** kit consists of **two distinct pieces of hardware** — a distinction often blurred in secondary summaries:

1. **Browser/mailer cartridge (`SWJ-SCC001`):** A standard cartridge-slot board with 2 MiB ROM (CRC32 `80DE367D`, SHA-1 `92d4a6ff6f2b1152d8935025f38f910155e5d709`) and SRAM save (`confirmed` for `PTS-0105` PCB, SRAM save, and CRC32 `80DE367D` across \[M-WS]\[G-PCB]). MAME `hash/wswan.xml` (`mobilewg`) additionally documents `PTS-0110`, `BANDAI 2001`, `GIZA`, `BS62LV4000STC` SRAM, and SHA-1 (`documented` \[M-WS]); `ws-pcb-db` additionally records PCB revision `PTS-0118` (`documented` \[G-PCB]). It provides an HTML 3.2 subset browser (`SWAN/1.0`, `documented` \[W-MOP]), POP3/SMTP email client, and 32 KiB mini-game download storage (`provisional` \[S-WGATE]). *(Note: MAME `hash/wswan.xml` declares `0x10000` [64 KiB] SRAM while `BS62LV4000STC` is a 4 Mbit / 512 KiB part and contemporary press quoted a 128 KiB user area; this discrepancy is recorded in [U-4412](../../unknowns/U-4412-wswan-wondergate-mopera-and-sram.md).)* Retail WonderGate-enabled games (such as *Digimon Adventure 02: D-1 Tamers*, *Final Lap 2000*, *GunPey EX*, *Lode Runner*, *Star Hearts*, and *Fishing Freaks: Bass Rise*) swap into the cartridge slot and communicate with the same external adapter box (`provisional` \[S-WGATE]).
2. **External EXT-port mobile adapter box:** Clips onto the WonderSwan and connects to the **EXT 8-pin port**, powered by 1× AAA battery, with a retractable cable for an NTT DoCoMo PDC digital mobile phone (`provisional` for AAA battery and retractable cable \[S-WGATE]; `documented` for PPP/PDC role and PCB internals \[W-WG]). WSdev's PCB inspection identifies three major ICs inside the adapter box (`documented` \[W-WG]):
   - **Suntac `D82525GC001`** (listed on WSdev as `"CPU?"`; sometimes transcribed `D825256GC001` in secondary notes)
   - **ST `M29W800AT`** (8 Mbit NOR flash, presumed adapter firmware — undumped in public catalogues)
   - **Cypress `CY7C1021V33`** (1 Mbit SRAM)
   - Phone-side connector: appears to be a 10-pin JST SH-1.0 (explicitly marked unverified on WSdev \[W-WG]).

**Console ↔ Adapter UART protocol (`documented` \[W-WG]).** Rather than having the WonderSwan send modem dial strings directly, the adapter exposes a **binary command protocol over the EXT port at 9,600 bps 8N1** covering phone status, dialing, PPP credentials, DNS configuration, and TCP socket operations (`documented` \[W-WG]); handling of the PDC phone-side modem link (plausibly Hayes AT commands over PDC serial) is inferred to be offloaded to the adapter's onboard processor (`provisional`, inferred from \[W-WG]\[S-WGATE]).

| Byte offset | Length | Field | Notes |
|---|---|---|---|
| `$00` | 1 | `Type` | Command group identifier |
| `$01` | 1 | Unknown | Purpose undocumented ([U-4411](../../unknowns/U-4411-wswan-wondergate-uart-commands.md)) |
| `$02` | 1 | `Length` | Payload length counted from `$03` onward (maximum 145 bytes) |
| `$03` | 1 | `Command` | Subcommand ID (usually echoed at `$03` in responses) |
| `$04..` | `Length - 1` | `Parameters` | Command-specific arguments / reply data |

Unimplemented commands and packets whose length exceeds 145 bytes receive no response (`documented` \[W-WG]). Documented `Type:Command` IDs from WSdev revision 739 (`documented` \[W-WG]):

| `Type:Command` | Operation | Known response / notes |
|---|---|---|
| `$01:$00` | Check PDC phone status | Payload `$01`: `$00` ready, `$01` busy, `$02` out of service, `$03` phone not connected; payload `$02`: reception level (`0–15?`) |
| `$01:$01` | Unknown | Undocumented |
| `$01:$02` | Initialize adapter (or query protocol version) | Payload `$01`: major version (`1`); payload `$02`: minor version (`0`) |
| `$01:$03`, `$01:$04` | Unknown | Undocumented |
| `$01:$08` | Dial phone number | Payload format undocumented |
| `$01:$09` | Unknown | Undocumented |
| `$01:$0A` | Hang up | Payload format undocumented |
| `$01:$10` | Set PPP login / password | Returns `$01` on success, `$00` on failure |
| `$01:$11` | Set DNS servers | Returns `$01` on success, `$00` on failure |
| `$02:$01` | Get adapter status | Payload format undocumented |
| `$03:$00` | Unknown | Undocumented |
| `$0F:$FF` | Deinitialize adapter | Payload format undocumented |
| `$11:$01` | Create socket | Payload / handle format undocumented |
| `$11:$03` | Connect socket | Payload / address format undocumented |
| `$11:$07` | Close socket | Payload format undocumented |
| `$11:$08` | Resolve host name / IP address | Payload format undocumented |
| `$11:$0D` | Read line from socket | Payload format undocumented |
| `$11:$0E` | Write bytes to socket | Payload format undocumented |
| `$11:$0F` | Read bytes from socket | Payload format undocumented |

**Remote gateway protocols (`documented` \[W-MOP]\[W-WG]\[G-MOP]).** Once a TCP socket is open, the browser cartridge speaks a proprietary binary proxy protocol to NTT DoCoMo's `bpl01.mopera.ne.jp` / `bpl02.mopera.ne.jp` on **TCP port 5555** (which fetches web pages upstream using user-agent `Mozilla/3.0 (compatible; InfoBridge-mopera 1.1.1; Linux)`):

- **24-byte (`0x18`) global header** (little-endian): byte `0x00` = `0x01`, byte `0x01` = `0x18`, bytes `0x02–0x03` = request flags (bit 1 POST, bit 8 width 1/2-screen, bit 10 image scale 50%/100%, bit 12 images disable, bits 15..14 encoding auto/S-JIS/EUC) or response type (`0x0010` allow, `0x0012` deny/redirect?, `0x0021` auth required, `0x0023` error/image too large), bytes `0x04–0x07` = total packet length, bytes `0x08–0x17` = unknown fields (`0x10` observed as `216.0.192.1?`, `0x14` as `255.255.0.0?`).
- **Length-prefixed sub-blocks:** 16-bit LE block length (including 3-byte header) + 8-bit type (`0x01` URL, `0x03` referer, `0x11` ID/password, `0x22` query field), with `0xFFFF`/`0x00` triggering a multipart chunked response (`documented` \[W-MOP]\[G-MOP]; both are authored by the same researcher, so agreement is one voice). How HTTP response bodies are returned inside this framing remains open ([U-4412](../../unknowns/U-4412-wswan-wondergate-mopera-and-sram.md)).
- **Bandai game service endpoints:** WSdev additionally logs `wgb01.channel.or.jp` CGI paths `/service/charge/nph-srvccount`, `nph-gettime`, `nph-srvcinfo`, and `nph-session` (`documented` \[W-WG]).

**Emulation note on "WonderFence" myths.** Some secondary search summaries claim Mednafen includes a WonderGate module called "WonderFence." Direct inspection of `beetle-wswan-libretro`'s `mednafen/wswan/comm.c` confirms Mednafen implements only the basic EXT-port UART and two-console link cable (`RETRO_LINK_PROTOCOL_WS_SIO`) with no WonderGate or "WonderFence" peripheral (`confirmed` \[E-MED]). Likewise, MAME's `mobilewg` entry explicitly notes `"wondergate hardware is not emulated yet"` (`documented` \[M-WS]).

---

## 4. Sonar accessory: Handy Sonar vs. Pocket Sonar

### 4.1 Verified scope vs. myths

| Claim / item | Verdict | Evidence |
|---|---|---|
| **Bandai Pocket Sonar** (1998) is a WonderSwan accessory | **Myth / wrong platform** — Pocket Sonar is a **Nintendo Game Boy** cartridge peripheral (already tracked in TopEmu under `U-2021..U-2023`). | `confirmed` (TopEmu GB ledger `docs/unknowns/U-2021..U-2023`) |
| **WonderSwan Handy Sonar** (`SWJ-BAN00F`, 1999) is a real Bandai WonderSwan sonar accessory | **Verified real retail hardware** — released in Japan on 1999-05-13 (¥9,800), co-developed by Bandai and **Honda Electronics (Hondex)** as the WonderSwan successor to Pocket Sonar. | `confirmed` for release & ROM dumps \[M-WS]\[G-PCB]; `provisional` for price/Hondex details \[S-SONAR] |
| WonderBorg had an ultrasonic sonar accessory | **Myth** — WonderBorg uses infrared proximity LEDs and mechanical bumper switches, not ultrasonic sonar. | `documented` for WonderBorg IR port \[M-WS]; `provisional` for sensor list \[S-BORG] |
| Handy Sonar plugs into the WonderSwan EXT port or uses `BANDAI 2003` GPO pins | **Incorrect** — Handy Sonar is a **cartridge-slot** device built on **`BANDAI 2001`** plus an external `74HCT373A` octal latch. | `documented` \[M-WS] |

### 4.2 Verified hardware and ROM facts

- **Title and retail identity:** *Keitai Gyogun Tanchiki — WonderSwan Handy Sonar* (携帯魚群探知機 ワンダースワン ハンディーソナー), serial `SWJ-BAN00F`, released 1999-05-13 for original WonderSwan monochrome (`documented` \[M-WS]; two ROM dumps with matching CRC32s independently listed in \[G-PCB] → `confirmed` for ROM identity).
- **Physical form factor:** An oversized translucent-blue cartridge housing containing the WonderSwan ROM PCB and sonar electronics, paired with a floating corded Hondex acoustic transducer probe (plugging into the cartridge housing) and a splash-resistant pouch for the console (`provisional` \[S-SONAR]).
- **PCB and ROM dumps (`confirmed` for CRC32 across \[M-WS]\[G-PCB]; `documented` for PCB ID, ICs, and SHA-1 \[M-WS]):**

| Revision | MAME set (`hash/wswan.xml`) | PCB ID | ICs listed | Size | CRC32 | SHA-1 |
|---|---|---|---|---|---|---|
| Rev 1 | `handsonra` (`L1168–1184`) | `04041009EAC0003` | `IC1`: `BANDAI 2001`, `IC2`: ROM, `IC3`: `74HCT373A` | 1 MiB | `2AB9852D` | `70d65a936ee1dfc2b89c543312c205285d955efb` |
| Rev 2 | `handsonr` (`L1149–1167`) | `04041009EAC0003?` | `IC1`: `BANDAI 2001`, `IC2`: ROM, `IC3`: `74HCT373A` | 1 MiB | `D4188811` | `a1691ef96097c409b56c77f1d4c731fbfb3f386b` |

- **Acoustic specifications (`provisional` \[S-SONAR]):** 200 kHz ultrasonic transducer, 20° beam angle, maximum depth ~20 m (matching Hondex's Game Boy Pocket Sonar class).
- **Conflicting power reports:** Secondary descriptions disagree on whether the Handy Sonar cartridge carries its own AAA battery pack (like the Game Boy Pocket Sonar's 4× AAA compartment) or draws solely from the console's AA battery (`unknown` / conflicting \[S-SONAR]; recorded in `U-4413`).

### 4.3 Protocol and hardware gaps

WSdev has no Handy Sonar hardware page, and no reference emulator (`Mesen2`, `ares`, `MAME`, `Mednafen`, `MiSTer`) models the sonar interface — MAME maps both sets to the plain `ws_rom` slot (`confirmed` across \[E-MESEN]\[E-ARES]\[E-MAME]\[M-WS]\[E-MED]\[H-MIST]). Because `BANDAI 2001` lacks the `2003`'s GPO ports (`$CC`/`$CD`), the presence of the `74HCT373A` (an octal D-type transparent latch with 3-state outputs) indicates custom cartridge-bus decoding, likely latching control signals and/or reading digitized echo returns in either cartridge memory space (`0x10000–0x1FFFF`) or cartridge I/O space (`$C0–$FF`), possibly with cartridge `/IRQ` timing (`provisional` inference from \[M-WS]\[W-CART]). The exact address/port decode, ping trigger sequence, ADC width/sampling rate, and power-off bus state are `unknown` ([U-4413](../../unknowns/U-4413-wswan-handy-sonar-cartridge-protocol.md)).

---

## 5. Robot accessory: WonderBorg and Robot Works

### 5.1 Product identity and hardware

**WonderBorg** (ワンダーボーグ) is an autonomous programmable beetle-like robot released by Bandai in Japan in 2000. MAME `hash/wswan.xml` (`robworks` / `robworks1`) and `remy/ws-pcb-db` (`Sheet1.csv:117,126`, `Sheet2.csv:117,126`) independently confirm the bundled *Robot Works* Ver 1.0 (`PTS-0123`, released 2000-08-04, CRC32 `6ADF0E32`) and Ver 1.5 (`PTS-0123A`, CRC32 `BE6BE690`) cartridges (`confirmed` \[M-WS]\[G-PCB]). MAME additionally documents serials `SWJ-BAN033` and `SWJ-BAN034` (`hash/wswan.xml:2221,2247`, `documented` \[M-WS]), and `ws-pcb-db` records the 2000-12-07 date for Ver 1.5 (`Sheet1.csv:126`, `documented` \[G-PCB]). Retail pricing (¥12,000), June 2000 internet pre-orders, body-color variants (`SWJ-BAN033` Aircraft Grey, `SWJ-BAN034` Silver, `SWJ-BAN035` Gun Metallic), and the later western PC-only Tiger Electronics release with a serial-to-IR puck come from secondary catalogues (`provisional` \[S-BORG]).

- **Robot chassis:** 6-legged (or wheeled) locomotion driven by 2 independent DC motors, powered by 3× AAA batteries (`provisional` \[S-BORG]).
- **Onboard microcontroller:** **Elan `EM78P451AQ`** (8-bit OTP RISC MCU); its internal firmware ROM is **undumped** (`documented` \[M-WS] `hash/wswan.xml:2218-2219,2250-2251`).
- **WonderSwan interface (`Robot Works` cartridge — NOT WonderWave):** Unlike WonderWave and MobileWonderGate, WonderBorg does **not** use the console's EXT port. Its bundled programming cartridge, ***Robot Works***, integrates an infrared port directly on the cartridge (`documented` \[M-WS] `hash/wswan.xml:2217-2218,2249-2250`):

| Version | MAME set (`hash/wswan.xml`) | Serial | PCB ID | Mapper & ICs | Size | CRC32 | SHA-1 |
|---|---|---|---|---|---|---|---|
| Ver 1.0 | `robworks` (`L2212–2239`) | `SWJ-BAN033` | `PTS-0123` | `BANDAI 2003`, `GIZA`, ROM, 32 KiB `BS62LV256TC` SRAM, RTC, integrated IR port | 1 MiB | `6ADF0E32` | `4d4d4a3fde6b1dbbc8f008fbd035fb59624dfba7` |
| Ver 1.5 / Asia Rev 1 | `robworks1` (`L2240–2269`) | `SWJ-BAN033` (same ROM as `SWJ-BAN034` "Ver.1.5") | `PTS-0123A` | `BANDAI 2003`, `GIZA`, ROM, 32 KiB `BS62LV256TC` SRAM, RTC, integrated IR port | 1 MiB | `BE6BE690` | `2117ed92e8cb4ae61868535f1d4d16851b480890` |

### 5.2 Sensor, actuator, and programming model

Secondary manuals and technical reviews describe the WonderBorg's high-level behavior model (`provisional` \[S-BORG]):

- **7 sensor / input sources:**
  1. Front IR receiver (short-range program upload at ~20 cm; longer-range inter-robot "pheromone" IR signaling at ~2 m).
  2. Left and right mechanical antennae (tactile collision switches).
  3. Left and right IR "eyes" (infrared proximity / obstacle sensors).
  4. Upward ambient light sensor.
  5. Downward floor / cliff sensor (table-edge / dark-line detection).
  6. Internal clock / timer sensor.
  7. Mechanical step counter.
- **Actuators and outputs:** Left/right drive motors (forward, reverse, left/right turns, preset dance routines), tone buzzer (8 selectable tones), IR emitter (calling or threatening other WonderBorgs via "pheromone" pulses), and an optional external expansion connector (`Option`).
- **Rule-based execution ("Robot Works"):** The WonderBorg ships with no fixed autonomy until programmed. *Robot Works* presents a visual, priority-ordered rule table split into switchable panels (1–8). Each row pairs a sensor trigger with an action; higher rows preempt lower rows when the running action is marked interruptible. Pressing send compiles the rule table into a compact bytecode payload and transmits it over IR into the robot's onboard memory, after which the robot runs autonomously (`provisional` \[S-BORG]).

### 5.3 Cartridge IR interface and protocol gaps

Because `PTS-0123` / `PTS-0123A` uses the **Bandai 2003** mapper (which provides four GPO lines on ports `$CC`/`$CD`), the cartridge's onboard IR transmitter is plausibly driven through GPO pins — either toggling an IR LED directly or gating a discrete ~38 kHz carrier oscillator (`provisional` inference from \[W-2003]\[M-WS]). However, no schematic, GPO pin map, IR carrier/pulse capture, bytecode specification, or `EM78P451AQ` ROM dump exists in the public record. All four layers — cartridge register wiring, IR waveform framing, rule bytecode ISA, and robot MCU firmware — are `unknown` ([U-4414](../../unknowns/U-4414-wswan-wonderborg-ir-and-mcu.md)).

---

## 6. Reference emulator coverage and TopEmu recommendations

### 6.1 Cross-emulator coverage matrix

| Accessory / feature | Mesen2 (`b9fa69dd`) | ares (`99a40a48`) | MAME (`43299ee9`) | Mednafen / Beetle (`77d26500`) | MiSTer (`c964245d`) | TopEmu (current) |
|---|---|---|---|---|---|---|
| EXT UART (`$B1`/`$B3`, 9,600 / 38,400 bps) | TX timing only; no RX peer \[E-MESEN] | Stub TX clear; no RX peer \[E-ARES] | Register storage only \[E-MAME] | Full TX/RX + link cable \[E-MED] | Full inverted-polarity UART HDL \[H-MIST] | Full TX/RX + bench link (`LINK1`) |
| Bandai 2003 GPO (`$CC`/`$CD`) | Unmapped (open bus) \[E-MESEN] | Register storage only \[E-ARES] | Not emulated \[E-MAME] | Not emulated | Not mapped to peripherals | Register storage (`U-4380`) |
| WonderWave (`SWJ-7AC001`) | None | None | None | None | None | None |
| MobileWonderGate (`SWJ-SCC001`) | None | None | ROM only (`supported="partial"`) \[M-WS] | None | None | None |
| Handy Sonar (`SWJ-BAN00F`) | None | None | ROM only (`ws_rom` slot) \[M-WS] | None | None | None |
| WonderBorg / *Robot Works* (`PTS-0123`) | None | None | ROM only (`supported="partial"`) \[M-WS] | None | None | None |
| Tanita *mama Mitte'* (`MM-280`) | None | None | ROM only (`supported="no"`) \[M-WSC] | None | None | None |

### 6.2 Implementation recommendations

1. **Communication Cable (`SWJ-888003`) — Done:** Already implemented cleanly through TopEmu's deterministic bench link (`LINK1`).
2. **WonderWitch PC serial (`PTS-0101`) — Ready when desired:** No new console or mapper registers are needed. A host-side serial/XMODEM bench endpoint can speak FreyaBIOS `INT $14` transfers over the existing UART without touching determinism in `top-core`.
3. **MobileWonderGate (`SWJ-SCC001`) — Deferred pending UART trace (`U-4411`, `U-4412`):** WSdev documents enough of the 9,600 bps binary framing and `bplXX.mopera.ne.jp` protocol to make a future **out-of-core host bridge** feasible once the remaining `$01:*` / `$11:*` command payloads are captured from `SWJ-SCC001` execution or real adapter traces. Consistent with TopEmu's determinism rule (`AGENTS.md`), no live sockets or wall-clock networking may enter `top-core` or `top-wswan`; any adapter model must sit behind the serial connection boundary.
4. **WonderWave (`U-4410`), Handy Sonar (`U-4413`), WonderBorg (`U-4414`), and *mama Mitte'* (`U-4415`) — Needs hardware lab / ROM & PCB analysis:** No reference emulator models them, and critical register/protocol details are absent from the public record. Do not invent behavior; wait for logic-analyzer traces, PCB continuity maps, or verified ROM disassemblies before opening implementation tickets.

---

## 7. Known unknowns

| Unknown | Accessory / component | Summary question | Impact |
|---|---|---|---|
| [U-4378](../../unknowns/U-4378-wswan-serial-buffer-edges.md) | Console UART (existing) | Separate TX shift register vs. single buffer; full-buffer and disabled-port edges | low |
| [U-4380](../../unknowns/U-4380-wswan-cartridge-pin-input.md) | Bandai 2003 GPO (existing) | Power-on values of `$CC`/`$CD` and input readback on externally driven GPO pins | low |
| [U-4385](../../unknowns/U-4385-wswan-link-reception.md) | Link cable (existing) | Receive-ready edge relative to stop bit; speed mismatch and mid-frame control writes | medium |
| [U-4410](../../unknowns/U-4410-wswan-wonderwave-irda-framing.md) | WonderWave (`SWJ-7AC001`) | Internal IrDA bridge IC, baud limits, half-duplex echo/turnaround, and PocketStation framing | medium |
| [U-4411](../../unknowns/U-4411-wswan-wondergate-uart-commands.md) | MobileWonderGate (`SWJ-SCC001`) | Header byte `$01`, undocumented UART command payloads (`$01:*`, `$02:$01`, `$03:$00`, `$11:*`), and Suntac firmware | medium |
| [U-4412](../../unknowns/U-4412-wswan-wondergate-mopera-and-sram.md) | MobileWonderGate `mopera` / cart | Unknown `bplXX.mopera.ne.jp` header bytes `0x08–0x17`, HTTP response body framing, and cartridge SRAM size (64 vs. 128 KiB) | low |
| [U-4413](../../unknowns/U-4413-wswan-handy-sonar-cartridge-protocol.md) | Handy Sonar (`SWJ-BAN00F`) | `74HCT373A` bus decode, ping/echo register protocol, ADC timing, and power supply | medium |
| [U-4414](../../unknowns/U-4414-wswan-wonderborg-ir-and-mcu.md) | WonderBorg / *Robot Works* | Cartridge IR GPO pin/carrier wiring, IR bytecode framing, and undumped Elan `EM78P451AQ` firmware | medium |
| [U-4415](../../unknowns/U-4415-wswan-mama-mitte-cartridge-ir.md) | Tanita *mama Mitte'* (`MM-280`) | `WSS-0001-T` `led1` / IR receiver wiring on `BANDAI 2003` and scale telemetry protocol | low |

---

## 8. References

- \[W-EXT] WSdev wiki, "Accessory port pinout" (rev 470, 2024-12-28), <https://ws.nesdev.org/w/index.php?title=Accessory_port_pinout&oldid=470>
- \[W-UART] WSdev wiki, "UART" (rev 616, 2025-06-01), <https://ws.nesdev.org/w/index.php?title=UART&oldid=616>
- \[W-IO] WSdev wiki, "I/O port map" (rev 715), <https://ws.nesdev.org/w/index.php?title=I/O_port_map&oldid=715>
- \[W-CART] WSdev wiki, "Cartridge" (rev 331, 2024-08-02), <https://ws.nesdev.org/w/index.php?title=Cartridge&oldid=331>
- \[W-2003] WSdev wiki, "Bandai 2003" (rev 578, 2025-04-03), <https://ws.nesdev.org/w/index.php?title=Bandai_2003&oldid=578>
- \[W-2003P] WSdev wiki, "2003 Mapper pinout" (rev 64), <https://ws.nesdev.org/w/index.php?title=2003_Mapper_pinout&oldid=64>
- \[W-BEAT] WSdev wiki, "WonderBeat 9480" (rev 197, 2023-08-27), <https://ws.nesdev.org/w/index.php?title=WonderBeat_9480&oldid=197>
- \[W-WAVE] WSdev wiki, "WonderWave" (rev 45, 2023-08-19), <https://ws.nesdev.org/w/index.php?title=WonderWave&oldid=45> (citing WonderWitch community note `waza035`, "WonderWaveでファイル転送", <http://www.wonderwitch.com/neta/waza035/index.html>)
- \[W-WG] WSdev wiki, "WonderGate" (rev 739, 2026-07-03), <https://ws.nesdev.org/w/index.php?title=WonderGate&oldid=739>
- \[W-MOP] WSdev wiki, "WonderGate/bplXX.mopera.ne.jp" (rev 96, 2023-08-22), <https://ws.nesdev.org/w/index.php?title=WonderGate/bplXX.mopera.ne.jp&oldid=96>
- \[W-WW] WSdev wiki, "WonderWitch" (rev 646, 2025-08-07), <https://ws.nesdev.org/w/index.php?title=WonderWitch&oldid=646>
- \[W-WWC] WSdev wiki, "WonderWitch/FreyaBIOS/Communication" (rev 428, 2024-12-16), <https://ws.nesdev.org/w/index.php?title=WonderWitch/FreyaBIOS/Communication&oldid=428>
- \[W-WWOS] WSdev wiki, "WonderWitch/FreyaOS" (rev 676, 2025-10-25), <https://ws.nesdev.org/w/index.php?title=WonderWitch/FreyaOS&oldid=676>
- \[E-MESEN] Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`), `Core/WS/WsSerial.cpp:11-76` and `Core/WS/Carts/WsCart.cpp:39-60`, <https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/WS>
- \[E-ARES] ares (`99a40a48677075c4b6b120ef69c656fe48fbed98`), `ares/ws/serial/serial.cpp:19-88` and `ares/ws/cartridge/io.cpp:67-73`, <https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ws>
- \[E-MAME] MAME (`43299ee947b34307404b8c726a19cefd1357d1ad`), `src/mame/bandai/wswan.cpp:632-635,791-818` and `src/devices/bus/wswan/rom.cpp:24-27`, <https://github.com/mamedev/mame/tree/43299ee947b34307404b8c726a19cefd1357d1ad>
- \[M-WS] MAME (`43299ee947b34307404b8c726a19cefd1357d1ad`), `hash/wswan.xml` (`digipart` lines 808–824, `handsonr` lines 1149–1167, `handsonra` lines 1168–1184, `mobilewg` lines 1757–1773, `robworks` lines 2212–2239, `robworks1` lines 2240–2269, `sdgundgb` / *Gather Beat* lines 2422–2437), <https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/hash/wswan.xml>
- \[M-WSC] MAME (`43299ee947b34307404b8c726a19cefd1357d1ad`), `hash/wscolor.xml` (`mamamit` lines 1302–1320, `sdgundg1` lines 1903–1919, `wwitch` lines 2381–2408, `wwitcha` lines 2409–2432), <https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/hash/wscolor.xml>
- \[E-MED] Beetle WonderSwan (`77d26500ac23f7d30ecfd4014a9ce2bdcbe67963`, Mednafen `wswan` port), `mednafen/wswan/comm.c:50-136`, <https://github.com/libretro/beetle-wswan-libretro/blob/77d26500ac23f7d30ecfd4014a9ce2bdcbe67963/mednafen/wswan/comm.c>
- \[H-MIST] MiSTer WonderSwan core (`c964245dcc99e430c38bbdc39de6db840a691f75`), `rtl/serial.vhd:9-15,88-95`, <https://github.com/MiSTer-devel/WonderSwan_MiSTer/blob/c964245dcc99e430c38bbdc39de6db840a691f75/rtl/serial.vhd>
- \[G-EXTF] Adrian Siekierka, `ws-extfriend` (`e830770c563cc991e5e05b83f60d17c6c1cc34b3`: `README.md`, `uart.c:27-41`), <https://github.com/asiekierka/ws-extfriend/tree/e830770c563cc991e5e05b83f60d17c6c1cc34b3>
- \[G-WSMT] zwenergy, `WSMtool` (`23e6546e81aff932978c3a9e8d9bbce6a821283d`), <https://github.com/zwenergy/WSMtool/tree/23e6546e81aff932978c3a9e8d9bbce6a821283d>
- \[G-MOP] Adrian Siekierka, `mini-mopera` (`63a763a75464952018089e0cdd9df8d8d6a938e9`: `server.py:6-46`), <https://github.com/asiekierka/mini-mopera/tree/63a763a75464952018089e0cdd9df8d8d6a938e9>
- \[G-PCB] Remy, `ws-pcb-db` (`1c56a2a909491c77c4cb917ab633116c71a25226`: `WonderSwan PCBs - Sheet1.csv:108-109,117,126,244` and `WonderSwan PCBs - Sheet2.csv:108-109,117,126,244-246,250`), <https://github.com/remy/ws-pcb-db/tree/1c56a2a909491c77c4cb917ab633116c71a25226>
- \[S-PSXSPX] Martin Korth (nocash), *PSX-SPX* — "PocketStation IO Infrared" (`0C800000h`–`0C80000Ch`, `INT_INPUT.12`), <https://problemkaputt.de/psx-spx.htm> (accessed 2026-12-27)
- \[S-WWAVE] Secondary catalogues for Bandai WonderWave (`SWJ-7AC001`) release date, pricing, and PocketStation / Casio WQV-3 compatibility lists: Japanese Wikipedia ("ワンダーウェーブ", <https://ja.wikipedia.org/wiki/%E3%83%AF%E3%83%B3%E3%83%80%E3%83%BC%E3%82%B9%E3%83%AF%E3%83%B3>, accessed 2026-12-27) and PriceCharting retail listings (secondary, `provisional` only)
- \[S-YARO] Zerosquare, "Tribulations avec le WonderWave", yAronet Pocket Videogames > WonderSwan forum (<https://www.yaronet.com>, accessed 2026-12-27; secondary community teardown and IrDA terminal notes)
- \[S-CABLE] Secondary retail catalogue listing for Bandai WonderSwan Communication Cable `SWJ-888003` (PriceCharting, accessed 2026-12-27; `provisional` only)
- \[S-WGATE] Secondary Japanese press coverage of NTT DoCoMo / Bandai MobileWonderGate launch (ASCII.jp, Impress Watch, Dengeki Online, July 2000; service termination notices 2003–2004; accessed 2026-12-27; `provisional` only)
- \[S-SONAR] Secondary product summaries for Bandai / Honda Electronics (Hondex) *WonderSwan Handy Sonar* (`SWJ-BAN00F`: 200 kHz / 20° / 20 m acoustic specs, bundle contents, and conflicting battery accounts; accessed 2026-12-27; `provisional` only)
- \[S-BORG] Secondary product coverage and manual summaries for Bandai *WonderBorg* / *Robot Works* (ASCII.jp, Impress Watch, The Old Robots manual archive — pricing, `SWJ-BAN035` / body colors, PC release, 7 sensors, rule-panel execution model, 2 motors, 3× AAA cells; accessed 2026-12-27; `provisional` only)
- \[S-MITTE] Secondary coverage of Tanita *mama Mitte'* (`MM-280`: infrared scale pairing and release overview; Siliconera, 4Gamer, Video Game Kraken; accessed 2026-12-27; `provisional` only)
