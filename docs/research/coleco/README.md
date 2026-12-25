<!-- SPDX-License-Identifier: MPL-2.0 -->
# ColecoVision: hardware inventory and reuse

Research for a new family, slug `coleco`. Unknown range U-4000..U-4059.
The companion [plan](plan.md) turns this into decisions and tickets.

**Scope.** The ColecoVision console (1982), its cartridge boards, its
controllers and its expansion modules. The ADAM is a computer and is out of
scope by owner decision; where a ColecoVision expansion only exists to become
an ADAM (Expansion Module #3) it is out too.

**Provenance and clean room.** Documentation-class sources only: Coleco's
technical manual, TI data manuals, a community redraw of the logic board
schematic, period owner's manuals, hardware write-ups and forum posts. No
emulator source, no vendor source and no firmware listing was used. One
community PDF that two research helpers searched for its hardware appendix
(the "ColecoVision Coding Guide", \[CG]) also carries a commented listing of
the console firmware; a few lines of it reached the helpers' search output.
Nothing in this note comes from that listing and the author of this note did
not see it. Under the project's clean-room rule the document may be read as
evidence by anyone, implementers included; nothing in it may be copied,
pasted or transliterated. The forum threads cited as \[AA-*] were read only as
search-result excerpts (the forum refused automated fetches), so they are
leads, never more than `single-source`.

Confidence levels are those of [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).

## 1. Hardware inventory

### 1.1 Processor, video, sound

| Part | Detail | Confidence |
|---|---|---|
| CPU | Zilog Z80A (NMOS), 3.579545 MHz, 16-bit address bus, 8-bit data bus | `official` \[TM] |
| Video | TI TMS9928A (60 Hz, Y / R−Y / B−Y outputs) with 16 KiB of dedicated DRAM; TMS9929A on the 50 Hz console | `official` \[TM] for the 9928A, `consensus` \[W] for the 9929A |
| Sound | TI SN76489AN, three square channels and noise, clocked at 3.579545 MHz; its READY output joins the Z80 /WAIT line | `official` \[TM] |
| RAM | 1 KiB static (two 1K×4 chips) | `official` \[TM] |
| Firmware | 8 KiB ROM (OS 7) | `official` \[TM] |

Video modes are the four of the TMS9918A family: Graphics I, Graphics II,
Multicolor and Text, 256×192 picture, 15 colours and transparent, 32 sprites
of which four are shown per line. The chip-level behaviour is already
specified in the header of `crates/top-vdp/src/ti.rs` and is not repeated
here.

### 1.2 Clock tree (exact rationals)

One crystal, Y1 = 7.15909 MHz (2 × the NTSC colour subcarrier, nominally
315/44 MHz). \[TM] §III-3, §III-5 (`official`; the manual's
text once says "7.19 MHz", an apparent typo against its own parts list).

| Signal | Derivation | Rate |
|---|---|---|
| Z80A clock | Y1 ÷ 2 (D flip-flop) | 315/88 MHz = 3,579,545.45 Hz |
| SN76489AN input | same net as the Z80A clock | 315/88 MHz |
| TMS9928A input | third harmonic of the 3.58 MHz clock, wave-shaped | 945/88 MHz = 10,738,636.4 Hz |
| Dot clock | video input ÷ 2 (inside the video chip) | 945/176 MHz |

The video clock is the third harmonic of the CPU clock, so CPU and video are
phase-locked at exactly 1:3 and the console has **one** oscillator. (The
guardian's note assumed a separate 10.7 MHz crystal; the manual says
otherwise.) One line is 342 dots = 228 CPU clocks exactly.

The 50 Hz console keeps Y1 and adds a 4.433618 MHz crystal that feeds only the
colour encoder, per the community schematic redraw \[SCH] (`single-source`).
That puts its Z80A at the same 3.579545 MHz. Open as U-4000.

| | 60 Hz console | 50 Hz console |
|---|---|---|
| Lines per field | 262 | 313 |
| CPU clocks per line | 228 | 228 |
| CPU clocks per field | 59,736 | 71,364 |
| Field rate | 945/176 MHz ÷ (342 × 262) ≈ 59.9227 Hz | ÷ (342 × 313) ≈ 50.1590 Hz |

Line counts: TI data manual \[TI] §3.6 (`official`), as already cited by the
TI video spec in the repository. Fields are not interlaced.

**Wait states.** \[SCH] shows a flip-flop clocked from /M1 that pulls /WAIT,
read as one wait state in every opcode fetch (M1 cycle), so a fetch takes five
clock periods instead of four. Gearcoleco and MAME charge the same
(`consensus`). The SN76489AN holds READY low for about 32 input clocks after
a write \[SN] (`official` for the chip); on this board that stalls the Z80
(`official` for the wiring \[TM] §III-1; the exact number of stalled clocks on
this board is part of U-4001).

**Reset button.** The button, the power-on network and one input of the
expansion connector share a node that drives an active-low and an active-high
reset signal. They reach the Z80A and the expansion connector, and nothing
else: the video chip's reset pin has its own pull-up, and no reset reaches the
sound chip, the controller latches or the cartridge slot \[SCH]
(`single-source`; the 60 Hz and 50 Hz boards agree). Both chips and all RAM
therefore keep their state. The Z80A clears its interrupt enable, program
counter, I and R and selects interrupt mode 0 \[TM] (`official`). The delay
after the button is released is U-4014.

### 1.3 Memory map

Decoder U5 is a 74LS138 on A15–A13, gated by /MREQ and /RFSH. \[TM] "Memory"
(`official`), \[SCH] for the gating (`single-source`).

| Range | Select | Contents |
|---|---|---|
| `$0000–1FFF` | internal | firmware ROM, 8 KiB |
| `$2000–3FFF` | expansion connector | nothing on the stock console |
| `$4000–5FFF` | expansion connector | nothing on the stock console |
| `$6000–7FFF` | internal | 1 KiB RAM; only A9–A0 reach the chips, so eight mirrors. Firmware and games address it at `$7000–73FF` |
| `$8000–9FFF` | cartridge select 1 | cartridge ROM |
| `$A000–BFFF` | cartridge select 2 | cartridge ROM |
| `$C000–DFFF` | cartridge select 3 | cartridge ROM |
| `$E000–FFFF` | cartridge select 4 | cartridge ROM |

An expansion-connector signal can disable the internal decoder so that an
expansion unit substitutes its own memory (the ADAM and the Super Game Module
use it). \[SCH] (`single-source`).

**Cartridge header.** The firmware reads two bytes at `$8000`: `$AA $55`
shows the title screen (with the game name text taken from `$8024`) and then
starts the game; `$55 $AA` starts the game at once. Anything else leaves the
"insert cartridge" screen. \[CG] p. 11, citing Coleco's programmers' manual
(`official`, second-hand). The pointer table between `$8002` and `$8023`
(sprite tables, work buffer, controller map, start address, restart and
interrupt vectors) was **not** confirmed from a clean source: U-4007. It only
matters to a debugger view and to a future open firmware, since the real
firmware interprets it.

### 1.4 I/O ports

Decoder U6 is a 74LS138 on A6, A5 and /WR, enabled by A7 = 1 and /IORQ = 0.
/RD and /M1 are not part of the decode. \[SCH], \[ADAM-IO] (`consensus` of two
documents; both community).

| Ports | Write | Read |
|---|---|---|
| `$00–7F` | not decoded by the console (expansion units decode here) | not decoded |
| `$80–9F` | strobe: controllers to keypad mode | not connected, no effect |
| `$A0–BF` | video chip write; A0 is MODE (`$BE` data, `$BF` control) | video chip read (`$BE` data, `$BF` status) |
| `$C0–DF` | strobe: controllers to joystick mode | not connected, no effect |
| `$E0–FF` | SN76489AN data | controllers; A1 = 0 port 1 (`$FC`), A1 = 1 port 2 (`$FF`) |

The mode strobe sets a latch; the data written is ignored and both ports
share the latch. It starts in keypad mode, and a read of `$80–9F`, `$C0–DF` or
`$00–7F` with no expansion fitted returns `$FF` (`consensus` of four
emulators, no hardware read: U-4008). Because /M1 is not in the decode, an
interrupt acknowledge cycle with A7 high could raise a read strobe; that is
an inference from the redraw and is recorded in U-4008.

One circulating FAQ gives a different port table (sound at `$C0–DF`, video at
`$40–7F`); it contradicts the manual and the schematic and is rejected.

### 1.5 Interrupts

| Z80 input | Source | Notes |
|---|---|---|
| /NMI | video chip /INT | once per field while the video interrupt enable is set; vector `$0066`. `official` \[TM] |
| /INT | controller spinner inputs of both ports and the expansion connector, wire-ORed | a **pulse** made by a one-shot per port, not a level held until acknowledged. `official` \[TM] §III-6 for the function, `single-source` \[SCH] for the pulse; width unknown, U-4009 |

Because the video interrupt is on NMI, software cannot mask it at the CPU and
instead leaves the status flag unread, or clears the enable bit in the video
register. A status read that races the flag is the classic hazard of this
console; the timing of that race is already specified in the TI video header.

### 1.6 Controllers

Each port is a nine-pin connector read through one input buffer. All inputs
are active low with pull-ups. Pin 8 low selects the joystick half of the
controller, pin 5 low selects the keypad half. \[SCH] trace, \[JT] (`consensus`).

| Bit | Pin | Joystick mode | Keypad mode |
|---|---|---|---|
| D0 | 1 | Up | key code bit 0 |
| D1 | 4 | Right | key code bit 1 |
| D2 | 2 | Down | key code bit 2 |
| D3 | 3 | Left | key code bit 3 |
| D4 | 9 (after the one-shot node) | spinner phase that also raises /INT | 1 |
| D5 | 7 | spinner phase that gives the direction | 1 |
| D6 | 6 | left fire button | right fire button |
| D7 | 9 (one-shot output) | 1 while the one-shot of this port runs, else 0 | same |

\[CG]'s table lists the four directions in the opposite bit order. The
schematic trace and the keypad table of the same document agree with the
order above, which is the one adopted (`single-source` trace against a
second-hand table: U-4010 keeps the question until a hardware read confirms).

Keypad codes, D3–D0 as read (a pressed key pulls lines low; idle reads `$F`).
\[CG] p. 187 checked key by key against \[JT] (`consensus`):

| Key | Code | Key | Code | Key | Code | Key | Code |
|---|---|---|---|---|---|---|---|
| 0 | `$A` | 4 | `$2` | 8 | `$1` | `#` | `$6` |
| 1 | `$D` | 5 | `$3` | 9 | `$B` | Super Action purple | `$8` |
| 2 | `$7` | 6 | `$E` | `*` | `$9` | Super Action blue | `$4` |
| 3 | `$C` | 7 | `$5` | | | | |

Two keys held together read as the AND of their codes (1 + 2 reads as the
code of 7). \[JT] (`hw-measured` on the author's controller).

| Peripheral | What it is | Electrical summary | Confidence |
|---|---|---|---|
| Hand controller | 8-way stick, two side buttons, 12-key pad | table above | `consensus` |
| Super Action Controller | pistol grip: stick, four triggers, 12-key pad, speed roller | yellow = left fire, red = right fire, purple and blue on the keypad lines, roller on the spinner pins | `consensus` \[JT]\[CG] |
| Expansion Module #2 (driving) | steering wheel and pedal, in port 1; hand controller in port 2 as gear shift | wheel on the spinner pins, pedal is an on/off switch on the left fire line; own batteries | `official` owner's manual \[M2], `hw-measured` \[JT] for the lines |
| Roller Controller | trackball on a Y cable into **both** ports, pass-through wells for two hand controllers, mode switch ROLLER / JOYSTICK, power from the console's supply socket | one axis on the spinner pins of each port; which axis on which port and how JOYSTICK mode converts motion are open: U-4011 | `official` \[RC] for the connection, `unknown` for the mapping |

When the one-shot fires, D4 reads 0, D5 gives the rotation and D7 reads 1
(`consensus`). The pulse lengths and which physical rotation is which are in
U-4009.

### 1.7 Cartridge boards

| Board | ROM | Banking and extras | Confidence |
|---|---|---|---|
| Standard | 8, 16, 24 or 32 KiB | none; one console select per 8 KiB | `official` \[TM] |
| MegaCart | 128 KiB to 1 MiB, 16 KiB banks | last bank fixed at `$8000–BFFF`; bank at `$C000–FFFF` chosen by an access to the top addresses (`$FFC0–FFFF` on a 1 MiB board, a shorter range on smaller ones), bank = low address bits; bank 0 after power-on | `consensus` for the layout \[MC]\[USD]; `single-source` for the rest, U-4004 |
| Activision board | 64 KiB, 16 KiB banks | bank 0 fixed at `$8000–BFFF`; writes to `$FF90` / `$FFA0` / `$FFB0` select banks 1–3; a 24C-series serial EEPROM on four write addresses (`$FFC0` clock low, `$FFD0` clock high, `$FFE0` data low, `$FFF0` data high) and a read at `$FF80` | `single-source` \[AA-ACT], U-4006 |
| Atarimax Ultimate SD | flash cart | MegaCart mode plus two hybrid modes with other hot ranges | `single-source` \[USD]; out of scope (it is a loader) |
| Multicarts (31-in-1, 63-in-1) | 32 KiB images in 1 MiB EPROMs | bank latch near `$FFC0–FFFE` | `single-source`; out of scope |
| Opcode Super Game Cartridge | up to 1 MiB class, save memory | addresses not documented in what was read | `unknown`; deferred, U-4012 |
| 1983 prototype with battery SRAM | — | size and address not documented | `unknown`; deferred, U-4012 |

Images are raw. Nothing in a file names its board. A standard image shorter
than 32 KiB leaves selects without a chip; what a read there returns on
hardware is U-4003 (emulators return `$FF`). Original boards usually fit one 8 KiB chip per select,
with exceptions (a single 16 KiB chip).

No copy protection exists on the cartridge side. The firmware's only check is
the two header bytes.

### 1.8 Expansion modules

**Expansion Module #1 (Atari 2600 adapter).** A complete 2600-compatible
board: 6507, 6532 and a TIA clone, with its own cartridge slot, its own
controller jacks and its own switches. From the console it takes power and
the path to the television: an analog switch on the console's logic board
selects the module's video and sound instead of the console's. The Z80 and
the TMS9928A are "not used" while it runs. \[TM] "RF Modulator" (`official`
for the switch), \[EM1] (`single-source` for the chips and the quote).
Whether the Z80 is held in reset, halted or left running, and where the
module's clock comes from, are U-4013. Neither is observable from inside the
2600 program.

**Expansion Module #2.** The driving controller of §1.6.

**Super Game Module (Opcode, 2012; homebrew requires it).** Plugs into the
expansion connector.

| Port | Function | Confidence |
|---|---|---|
| `$50` write | AY-3-8910 register select | `consensus` \[MC]\[AA-SGM] |
| `$51` write | AY-3-8910 data write | `consensus` |
| `$52` read | AY-3-8910 data read | `consensus` |
| `$53` write | bit 0 = 1 maps 24 KiB of RAM at `$2000–7FFF` and hides the console's 1 KiB; 0 after power-on | Opcode's programming notes relayed by \[SGM] (`single-source`) |
| `$7F` write | bit 1 = 0 maps 8 KiB of RAM at `$0000–1FFF` in place of the firmware; 1 keeps the firmware. Software writes only `$0F` (firmware) or `$0D` (RAM) | same |

32 KiB of RAM in total. Both sound chips play together. Software detects the
module by probing for RAM at `$2000–5FFF` (present without enabling means an
ADAM), then enabling `$53` and probing again. Open: the AY clock, the mix
level against the SN76489AN, the power-on value of the `$7F` latch, read-back
of `$53` and `$7F`, and whether RAM contents survive a disable: U-4002 and
U-4005.

**Out of scope.** Expansion Module #3 (ADAM); the cancelled 1983 wafer-tape
Super Game Module; the F18A video replacement (an FPGA with extra modes; no
catalogued homebrew was found to require it).

### 1.9 Firmware

| Image | Size | Identity | Notes |
|---|---|---|---|
| Console firmware, original (OS 7) | 8,192 bytes | CRC32 `3AA93EF3`, MD5 `2c66f5911e5b42b8ebe113403548eee7` \[GC-doc] (`consensus` of emulator documentation). SHA-1 `45bedc4cbdeac66c7df59e9e599195c778d86a92` (`consensus`: MAME, next to the same CRC32, and openMSX) | required |
| European firmware | 8,192 bytes | CRC32 `D393C0CC`, SHA-1 `160077AFB139943725C634D6539898DB59F33657` (`single-source`, MAME) | shorter title delay (about 3.3 s against 12.7 s) and a byte at `$0069` that holds the field rate (60 or 50) \[W]\[CG] |
| Patched variants (no delay, other font) | 8,192 bytes | hashes not found | community patches; optional |

**Is there a free replacement?** No complete one was found. The only
candidate is the "minimal (yet incompatible)" open firmware of the
8bitworkshop IDE \[8BW], which only finds a cartridge and starts it and
states no licence on the page read. Original-era games call firmware
routines (controller decoding, sound, video helpers, a timer service), so a
start-only stub cannot run the library. The firmware is therefore **required**
and supplied by the user, identified by hash. An own clean-room firmware is a
possible later project (see the plan, D8).

### 1.10 Models, regions, library

| Model | Region | Differences |
|---|---|---|
| ColecoVision (Coleco, 1982) | North America, 60 Hz | reference |
| CBS ColecoVision (1983) | Europe, 50 Hz | TMS9929A, external colour encoder, European firmware |
| Bit Corporation Dina / Telegames Personal Arcade (1986) | clone | second cartridge slot for another system, different controller wiring, reported trouble with the special controllers; out of scope for the first cut |
| ADAM (computer, and Expansion Module #3) | — | out of scope |

Library: about 130 to 145 original-era cartridges (sources disagree: 129,
136 and 145) and a large homebrew scene (one collector database lists about
630 entries, ports and reissues included).

Special hardware per title, approximate counts from \[FAQ] and the vendor's
list: Super Game Module about 35 homebrew titles; Roller Controller 2; Super
Action Controllers about 5; driving module about 5 (not all strictly need
it); Activision EEPROM board 4 known homebrew titles; MegaCart most large
homebrew.

## 2. What TopEmu already has

| Need | Crate | State | Shared exactly |
|---|---|---|---|
| Z80A | `top-z80` | complete, validated by vectors; used by Mega Drive, SMS family, Neo Geo | the whole core; `Z80Config { silicon: Silicon::Nmos, period: 45 ticks }` as on the SG-1000 |
| TMS9928A / TMS9929A | `top-vdp` (`ti` module: `TiVdp`, `TiPart::{Tms9928a, Tms9929a}`, `PortAccess`) | complete for the SG-1000 and SC-3000, with the access-slot and status-race model | the whole chip, both parts; the component output variant is already there |
| SN76489AN | `top-psg` (`Variant::Sn76489A`) | complete; used by the SG-1000 | the whole chip |
| AY-3-8910 | `top-ay` (`AyVariant` with the AY-3-8910 tag) | complete; used by NES expansion audio and others | the whole chip, for the Super Game Module |
| 24C-series EEPROM | `top-cart` (`eeprom` module) | protocol engine exists but its wirings are Mega Drive boards and the engine is crate-private | the engine, once it has a neutral two-line entry point |
| Atari 2600 | `top-a2600`, `top-tia`, `top-riot`, `top-6502` | complete family | the whole machine, for Expansion Module #1 |
| Tick grid | `top-time` | the SG-1000 runs on 161,079,525 ticks/s (15 per video input period, 45 per Z80 clock) | the same grid fits the ColecoVision exactly, both field rates |
| Sound mixing and resampling | `top-audio` (`sms::Board::Sg1000` for PSG levels) | complete | the PSG path; the AY mix is new |

**The SG-1000 itself is not reusable as a machine.** Its assembly lives in
`crates/top-core/src/sms/` with board profiles in `crates/top-sms`: the memory
map, port decode, controller ports and interrupt wiring are Sega's. The two
consoles share three chips and the tick grid, and differ in everything a
machine crate writes: decode, NMI/INT assignment (Sega puts the video
interrupt on INT and Pause on NMI; Coleco puts the video interrupt on NMI and
the spinner on INT), controllers, firmware and expansions.

## 3. What is new

1. Board: memory decode with mirrored RAM, port decode, mode latch, the
   wait-state logic, NMI and INT wiring.
2. Controllers: hand controller with keypad, Super Action Controller, driving
   module, Roller Controller; the spinner quadrature and its interrupt pulse.
3. Cartridge boards: standard, MegaCart, Activision with EEPROM.
4. Super Game Module: RAM overlay, firmware switch, AY wiring and mix.
5. Expansion Module #1: composition with the existing 2600 machine.
6. Firmware handling: required image by hash, regional variants.
7. Keypad overlays (per-game printed cards): a presentation asset supplied by
   the user or drawn generically, never bundled artwork.

## 4. Test ROMs

| Suite | Licence | Use |
|---|---|---|
| Coleco's factory diagnostic cartridge (ROM/RAM, video, sound, controllers) | commercial, by hash only; no hash found yet | smoke test when the owner has it |
| Z80 instruction exercisers (ZEXDOC / ZEXALL) | already covered for `top-z80` through the SingleStepTests vectors; a ColecoVision build was not confirmed | none needed for the CPU |
| TI video test programs for the 9918A family | none confirmed for this console | our own generated tests, as the SG-1000 has |
| Project-authored test cartridges | ours | port decode, mirrors, mode latch, spinner pulse, MegaCart and Activision latches, Super Game Module detection sequence |

No public hardware-verified suite exists for this console. Board-level
behaviour will be pinned by our own cartridges plus a reference emulator.

## 5. Reference emulator candidates (named from their documentation only)

| Emulator | Licence | Trusted for |
|---|---|---|
| Gearcoleco | GPL-3.0-or-later | accuracy-oriented single-system emulator; Super Game Module, MegaCart, the special controllers; same author as the Lynx reference already in use |
| JollyCV (jgemu) | BSD-3-Clause or 0BSD (documentation disagrees) | accuracy-oriented; same author as the 8-bit Sega reference (Cega) |
| openMSX | GPL-2.0-or-later | ColecoVision machine with Super Game Module and MegaCart; strongest TMS9918A timing research |
| MAME (`coleco`) | BSD-3-Clause driver | breadth: clones, driving module, roller |
| blueMSX | GPL-2.0 | historical second voice |
| ColEm | source visible, non-commercial | may be read; no code copied |
| CoolCV | closed | black box only |

Proposed for the CLEAN-ROOM table: **Gearcoleco** as reference, then
JollyCV, openMSX and MAME. Ticket R0 pinned them in
[CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and read them for the answers
marked `consensus` above; the `file:line` citations are in the unknown files.

## 6. Open questions

Filed as unknown files when the code that depends on them is written (phase
3); listed here so the range is planned.

| Id | Question |
|---|---|
| U-4000 | Clock source of the Z80A on the 50 Hz console |
| U-4001 | M1 wait state and the length of the sound-chip READY stall |
| U-4002 | Clock input of the Super Game Module AY-3-8910 and its mix level |
| U-4003 | Reads of a standard cartridge above the end of its ROM |
| U-4004 | MegaCart hot range per ROM size, write triggers, order of select and read |
| U-4005 | Super Game Module latches: power-on values, read-back, RAM persistence |
| U-4006 | Activision board: `$FF80`, EEPROM read bit, parts per title |
| U-4007 | Cartridge header pointer table from a clean source |
| U-4008 | Strobes during interrupt acknowledge; hardware check of undriven reads and the latch at power-on |
| U-4009 | Spinner: pulse width, direction sign, D4/D5/D7 while turning |
| U-4010 | Joystick direction bit order: answered, hardware check only |
| U-4011 | Roller Controller: axis per port and JOYSTICK mode |
| U-4012 | Deferred boards: Super Game Cartridge, battery SRAM prototype |
| U-4013 | Expansion Module #1: Z80 state and clock source while it runs |
| U-4014 | Not filed: the SHA-1 question was answered by ticket R0; the number is free |

## References

- \[TM] Coleco Industries, *ColecoVision Technical Manual* (service manual),
  sections III (theory of operation) and VI (diagnostics).
  <https://cvaddict.com/manuals/Colecovision_Technical_Manual.pdf>
- \[SCH] "Colecovision Logic Blocks", community KiCad redraw of the logic
  board, Rev D.
  <https://colecovisionadam.com/Coleco/adam/Documents/Manual/ConsolePAL-Schematic.pdf>
- \[TI] Texas Instruments, *TMS9918A/TMS9928A/TMS9929A Video Display
  Processors Data Manual*, November 1982.
- \[SN] Texas Instruments, *SN76489A* data sheet.
- \[CG] "ColecoVision Coding Guide", hardware appendix only (extracted from
  the ADAM Technical Reference Manual). **Also contains a firmware listing: evidence to read, never
  to copy; see the provenance note.**
- \[ADAM-IO] "ADAM I/O Port Address Map" v3.2, adamarchive.org.
- \[JT] Jay Tilton, ColecoVision controller notes.
  <https://arcarc.xmission.com/Web%20Archives/Deathskull%20(May-2006)/games/tech/cvcont.html>
- \[M2] Coleco, Expansion Module #2 owner's manual (text transcription).
- \[RC] Coleco, Roller Controller owner's manual (text transcription).
- \[MC] RC2014 MegaCart-compatible board notes.
  <https://github.com/ezod/rc2014-cv-megacart-ram>
- \[USD] Atarimax Ultimate SD cartridge description.
  <https://colecovision.dk/ultimate-sd.htm>
- \[SGM] Super Game Module page relaying Opcode's programming notes.
  <https://colecovision.dk/sem.htm>
- \[EM1] <https://dfarq.homeip.net/coleco-expansion-module-1/> and
  <https://colecovision.dk/atari.htm>
- \[FAQ] ColecoVision FAQ. <https://overclocked.org/emucolecofaq.htm>
- \[W] <https://en.wikipedia.org/wiki/ColecoVision>
- \[GC-doc] Gearcoleco core documentation (firmware identity).
  <https://docs.libretro.com/library/gearcoleco/>
- \[8BW] <https://8bitworkshop.com/docs/platforms/coleco/>
- \[AA-ACT] AtariAge forum topics 327053 and 276616 (excerpts only).
- \[AA-SGM] AtariAge forum topics 203851 and 244875 (excerpts only).
