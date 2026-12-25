<!-- SPDX-License-Identifier: MPL-2.0 -->
# Fairchild Channel F: hardware research

- **Date:** 2026-12-23
- **Status:** research for a new system family, slug `channelf`. No issue tree yet; the plan is [plan.md](plan.md).
- **Scope:** Fairchild Channel F (first sold as the Video Entertainment System), Channel F System II, and the PAL consoles built on the same two boards.
- **Unknown range:** U-4060..U-4119.

**Provenance.** Documentation-class sources only: Fairchild manuals and data sheets, the console schematic, a patent, the service manual, the hardware wiki, public write-ups and emulator *documentation*. No emulator source, no vendor source and no firmware listing was opened. The hardware wiki's firmware disassembly pages were not read. Reference emulators are named from their documentation only.

**Confidence tags** (see [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)): **official** (manufacturer document or schematic), **derived** (our reading of the schematic or arithmetic on official figures), **wiki** (hardware wiki or encyclopedia), **secondary** (a single public write-up or database), **unverified** (plausible, no source opened states it). Source keys are listed in [Sources](#sources).

## Summary

The Channel F is the first cartridge console with a microprocessor (1976). It is small: one Fairchild 3850 CPU, two 3851 program storage units holding 2 KiB of firmware, 64 bytes of RAM inside the CPU, a write-only 128×64 frame buffer of 2 bits per pixel built from discrete logic, and a three-tone sound circuit fed by the video counters. The CPU family is the unusual part. The F8 has no address bus: the program counter, the stack register and the data counter live in every memory chip, and the CPU steers them with a 5-bit command bus (ROMC). A cartridge is therefore a set of F8 memory devices on that bus, not a ROM on an address bus.

Nothing in TopEmu models this processor or this video circuit, so the system needs one new chip crate, one hardware crate and one machine crate. Everything else (state, time, audio output, cartridge identification, session, debugger, desktop) is reused.

## Processors

| Item | Value | Confidence |
|---|---|---|
| CPU | Fairchild 3850 (second source Mostek MK3850), 8-bit, part C7 on the first board | official [S1] |
| Memory devices in the console | Two 3851 program storage units (PSU), mask-programmed, 1 KiB each | official [S1][PAT] |
| Address bus | None. 8-bit data bus, 5 ROMC lines, clocks Φ and WRITE, INT REQ | official [UG][VW-PIN] |
| Machine cycle | Short = 4 Φ, long = 6 Φ | official [UG] §2.5 |
| Clock | Φ equals the CPU clock input (1 to 2 MHz); the CPU does not divide it | official [UG] §2.3, [DS] |
| Registers in the CPU | A, W (5 bits), ISAR (6 bits), 64-byte scratchpad, I/O ports 0 and 1 | official [UG][PG] |
| Registers in each memory device | PC0, PC1 (one-level stack), DC0; DC1 only in the 3852/3853 | official [UG] §4.3 |
| Interrupts | One INT REQ line, vector supplied by the interrupting device; priority daisy chain | official [UG] §3.6 |

The complete instruction table (opcode, ROMC state and length of every cycle, status effects), the ROMC table, the interrupt and reset sequences and the port logic are written once, in the header of [`crates/top-f8`](../../../crates/top-f8/src/lib.rs) (phase 3 of this work). They come from [UG] Tables 2-5 to 2-7, [PG] ch. 6 and 8, and [DS] Tables 3 and 5.

Facts that shape the bus model:

1. Every memory device updates its own copy of PC0, PC1 and DC0 on every cycle. A device drives the data bus only when its own copy points into its own address space (official [UG] §4.3).
2. The 3851 has no DC1 and ignores the exchange command; the 3853 has one. After `XDC`, the copies diverge between device kinds (official [UG] §4.3.3). The console PSUs are 3851s, so a cartridge with a 3853 creates exactly this situation.
3. Reading a register back (`LR K,P`, `LR Q,DC`, `LR H,DC`) is answered only by the device whose address space contains the register's value (official [UG] §4.3).
4. I/O ports are addressed by a byte on the data bus, and belong to whichever chip was built for that port number: ports 0 and 1 are in the CPU, the next ones in the PSUs, others in cartridges.
5. Port pins are inverted, and each bit is an open output latch wired with the outside signal: a program writes 0 before reading (official [UG] §2.4.6, [PG] §6.16).

## Clock tree

| Model | Crystal | Φ (CPU clock) | Confidence |
|---|---|---|---|
| NTSC, first board | 3.579545 MHz = 315/88 MHz (Y1) | crystal ÷ 2 = **315/176 MHz** ≈ 1,789,772.7 Hz | official [S2][PAT] |
| NTSC, System II | not found | assumed equal | unverified |
| PAL, first generation | not found (4.000 MHz presumed) | 2,000,000 Hz | wiki [WP][VW-VRAM] |
| PAL, second generation | 8.867238 MHz (twice the PAL subcarrier, 4,433,618.75 Hz) | subcarrier × 4/9 = **17,734,475/9 Hz** ≈ 1,970,497.2 Hz | crystal: secondary [SB2]; ratio: wiki [WP]; the divider itself was not seen |

NTSC video chain, first board (derived from [S2]; the 7/4 ratio is also in [PAT]):

| Quantity | Value |
|---|---|
| Dot clock | crystal × 4/7 = 45/22 MHz ≈ 2,045,454.5 Hz |
| Dots per line | 128 (free-running 7-bit counter) |
| Line | 224 colour clocks = **112 Φ** ≈ 62.58 µs, ≈ 15,980.1 Hz |
| Lines per frame | **264**, not interlaced (66 rows of 4 lines; the row counter resets at 66) |
| Frame | **29,568 Φ**, ≈ 60.53 Hz |
| Common grid | 4 × colour clock = 315/22 MHz: Φ = 8 ticks, dot = 7 ticks, line = 896 ticks, frame = 236,544 ticks |

The line rate is not the broadcast 15,734 Hz: the hardware wiki assumes that figure, the schematic gives 15,980 Hz and matches the patent's "every 63 microseconds". We follow the schematic. The patent says 65 rows where the schematic decodes 66 (open question Q3).

PAL video timing (dots and lines per frame, frame rate) was not found for either generation (Q1). The hardware wiki assumes a 15,625 Hz line.

## Memory map

The CPU has no address bus, so "map" means which device answers which PC0/DC0 value.

| Range | Device | Confidence |
|---|---|---|
| `0000`–`03FF` | First 3851 (firmware; also holds I/O ports 4 and 5) | official for the parts [S1]; unverified for the address |
| `0400`–`07FF` | Second 3851 (firmware; its ports are not connected) | same |
| `0800`–`FFFF` | Cartridge devices | secondary [CHF] |
| — | No system RAM other than the 64-byte scratchpad | wiki [VW-RAM] |
| — | Video RAM is not addressable: write-only through ports, no read-back | wiki [VW-VRAM] |

## I/O ports

Values are in program terms (the pins carry the complement). A pressed switch reads 0.

| Port | Chip | Write | Read | Confidence |
|---|---|---|---|---|
| 0 | CPU | bit 5: video write strobe; bit 6: 1 disables the controller buffers | bits 0–3: the four console buttons (active low); bits 4, 7 not connected | official [S1], wiki [VW-PORT] |
| 1 | CPU | bits 6–7: pixel colour | right hand controller | same |
| 4 | first 3851 | bits 0–6: X, complemented | left hand controller | same |
| 5 | first 3851 | bits 0–5: Y, complemented; bits 6–7: tone select | nothing drawn | same |

| Controller bit | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|---|
| Function | right | left | back | forward | twist counter-clockwise | twist clockwise | pull up | push down |

| Colour value (port 1, bits 7–6) | `00` | `01` | `10` | `11` |
|---|---|---|---|---|
| Pixel | green | red | blue | background |

Quirk (derived [S1]): port 0 bit 6 gates all eight bits of the left controller but only bits 6–7 of the right one; right bits 0–5 pass through plain inverters.

The reset button drives the CPU reset pin, not a port (official [S1]).

## Video

| Item | Value | Confidence |
|---|---|---|
| Frame buffer | 128×64 cells, 2 bits each, in four 4096×1 dynamic RAMs | official [S2] |
| Displayed | about 102×58 cells starting near (4,4); each row is repeated on 4 scanlines (NTSC) | wiki [VW-RES]; row height official [S2] |
| Colours | Three foreground colours (red, green, blue) and one background per row | wiki [VW-VRAM][WP] |
| Row background | Chosen per row by the cells in columns 125 and 126: black, light grey, light green or light blue. On the black background every foreground colour shows white | wiki [WP], official [PAT] |
| Palette encoding and RGB values | Bit 1 of the two cells selects the background; the table and the RGB values are in `top-channelf`, module `video` | consensus of two emulators [EMU], not measured (Q4) |
| Blanking | Dots 112 to 8 of each line are blanked, 104 dots open; sync at dots 112 to 122 | derived [S2] |
| CPU visibility | No blank, sync or counter bit reaches a port or the interrupt line | derived [S1][S2] |

Writing a cell (official [PAT], derived [S2], wiki [VW-VRAM]): the program latches colour, X and Y in ports 1, 4 and 5 and pulses port 0 bit 5. Releasing the bit frees a small sequencer that performs the write at the next horizontal retrace: **one cell per scanline**, up to 112 Φ after the pulse. There is no busy flag. A program that writes again too early loses the cell, which is why the firmware and games use delay loops, and why the 2 MHz PAL console needs longer ones.

## Sound

The tone is a tap of the vertical counter, selected by port 5 bits 7–6 through a multiplexer (official [S1]; frequencies derived for NTSC).

| Bits 7–6 | Source | NTSC result |
|---|---|---|
| `00` | silence | — |
| `01` | 2V: period 16 lines | ≈ 998.8 Hz square |
| `10` | 4V: period 32 lines | ≈ 499.4 Hz square |
| `11` | 8V AND 32V | two 32-line pulses per frame (rows 40–47 and 56–63), repeating at the frame rate; average ≈ 121 Hz |

- The frame has 66 rows, so the first two tones have one stretched phase per frame (derived).
- The output decays to silence in about 50 ms through an RC stage unless the program rewrites the port (wiki [VW-SND]; the capacitor is on [S1]).
- Programs make other pitches by toggling the port between a tone and silence in timed loops (wiki [VW-SND]).
- First model: internal speaker. System II: sound goes to the television (wiki [WP]).
- The hardware wiki lists the taps as 4V/8V/32V and different frequencies; we follow the schematic (Q5).

## Interrupts

The console wires neither PSU's interrupt pins. The CPU's INT REQ line goes only to the cartridge connector, with a pull-up (derived [S1]). The firmware therefore runs without interrupts and times everything with loops. Whether any released cartridge uses the line or a 3853 timer is open (Q6).

## Cartridges

The connector has 22 contacts: the data bus, the five ROMC lines, Φ, WRITE, INT REQ and power. There is no address bus (wiki [VW-PIN]).

| Board | Contents | Confidence |
|---|---|---|
| Standard | Two 3851 PSUs (1 KiB each), up to three in later cartridges | wiki [VW-PIN] |
| Late standard | A 3853 static memory interface with ordinary ROM | wiki [VW-PIN] ("seem to") |
| 1-bit RAM A (Videocart 10) | PSUs plus a 2102 1024×1 static RAM driven bit-serially through ports `24`/`25` | wiki [VW-PORT], secondary [CHF] |
| 1-bit RAM B (Videocart 18) | The same on ports `20`/`21` | same |
| Chess board (SABA cartridge 20) | 3853, 6 KiB ROM at `0800`–`1FFF`, 2 KiB RAM at `2800`–`2FFF`, a light toggled by a write in the `3800` block | secondary [RID][CHF], wiki [VW-SCH] |
| Homebrew multi-cartridge | 256 KiB ROM, bank latch written at `3000`, the chess board's RAM | secondary [RID], wiki [VW-MC] |

The bit assignment of the 2102 address, data and write lines on the two port pairs is not in any document we read. Two emulators agree on it [EMU]; it is tabulated in `top-channelf`, module `ram_board` (U-4100).

Image formats: a raw image that starts at `0800` (`.bin`, `.rom`; unverified that all tools agree), and the `.chf` container [CHF], which has a signature, a hardware type (standard, the two 1-bit RAM boards, ROM+RAM with 3853, chess board, flash cartridge) and typed chip packets (ROM, RAM, light, non-volatile RAM) with load addresses. The specification states no licence; we describe the layout in our own words.

A cartridge on this bus is a set of devices with their own address registers and ports, so the cartridge interface is the ROMC bus, not a memory window (see the plan, D3).

## Firmware

The firmware is required: the console boots into it, it holds two built-in ball-and-paddle games, and cartridges call its routines.

| Part | Role | Size | SHA-1 |
|---|---|---|---|
| SL31253 | First PSU, original model | 1024 | `81193965a374d77b99b4743d317824b53c3e3c78` |
| SL31254 | Second PSU | 1024 | `8f70d1b74483ba3a37e86cf16c849d601a8c3d2c` |
| SL90025 | First PSU of later units, replaces SL31253 | 1024 | `759e2ed31fbde4a2d8daf8b9f3e0dffebc90dae2` |

Hashes are from a public emulator-system database [LRDB] (secondary; the matching MD5 values also appear in two emulators' documentation). No PAL-specific firmware and no statement of which European models carry SL90025 was found (Q8).

No free replacement firmware was found. Writing one is plausible (2 KiB, documented hardware) but cartridges depend on firmware entry points that we may only learn from black-box behaviour; it is a later, optional item.

## Controllers and peripherals

- Two hand controllers, each an eight-way stick whose cap also twists both ways, pulls up and pushes down: eight switches per controller, no analogue part (official [S1], wiki).
- Four console buttons on port 0 plus reset.
- First model: controllers are hard-wired. System II and most PAL units: detachable, 9-pin, with a pinout of its own (wiki [VW-PIN]).
- A keyboard accessory was announced and never sold. A third-party stick added a fire button (wiki). Nothing else is worth supporting.

## Console models and regions

| Model | Region | Board | TV | Confidence |
|---|---|---|---|---|
| Fairchild Video Entertainment System / Channel F (1976) | USA, Japan (1977) | first | NTSC | wiki |
| Channel F System II (1979) | USA | second: two custom chips replace the discrete logic, sound through the TV | NTSC | wiki, secondary [NE] |
| SABA Videoplay; Luxor (early) | Germany, Sweden | first | PAL | wiki |
| SABA Videoplay 2; ITT and Ingelen Telematch Processor; Nordmende Teleplay; Luxor (later); Adman Grandstand | Germany, Austria, Sweden, UK | second | PAL | wiki |
| Barco Challenger; Dumont and Emerson Videoplay | Belgium, Italy | not stated | PAL | wiki |

Mapping "PAL first/second generation clock" to first/second board is an inference (Q2).

## Library

- 26 numbered cartridges in the USA plus a demonstration cartridge; European lines of 14 to 20 cartridges that reuse most of them (wiki). European numbering differs: key cartridges by hash, never by number.
- Special hardware: Videocart 10, Videocart 18, and the SABA chess cartridge.
- A small homebrew scene exists, including games that need the chess board's RAM and the multi-cartridge.

## What TopEmu already has

| Crate | Use |
|---|---|
| `top-state`, `top-state-derive` | State derive, chunk identity, memory blocks |
| `top-time` | Tick grid; needs one new domain id (KERNEL-GAP in the plan) |
| `top-cart` | Cartridge identification and header parsing; gains a `channelf` module |
| `top-audio` | Resampling and output; gains the tone/RC stage wiring |
| `top-core` (kernel), `top-systems`, `top-session`, `top-runtime` | Machine assembly, sessions, savestates, rewind, movies |
| `top-host-api` | Family debugger extension file |
| `top-ui`, desktop | Sidebar entry, controller mapping, options |

No existing chip crate applies: the CPU family is new (`top-6502`, `top-z80`, `top-sm83` share nothing with the ROMC bus), and the video and sound are discrete logic specific to this board.

## What is new

1. `top-f8`: the 3850 CPU, the ROMC bus contract, the per-device address registers, then the 3851 (ports, timer, interrupt logic) and the 3853.
2. `top-channelf`: the video sequencer and frame buffer, the per-row palette, the tone circuit, console and controller ports, the cartridge boards.
3. `top-machine-channelf`: the assembly and its kernel traits.

## Test software

| Item | Licence | Use |
|---|---|---|
| F8 CPU test suite | none exists | We must write our own vectors from the manuals' worked examples and tables |
| Two homebrew diagnostics on the hardware wiki (RAM test, controller test) | none stated: not redistributable | Reference by hash only |
| Fairchild's diagnostic cartridge | never dumped | — |
| DASM assembler (F8 mode) | GPL-2.0-or-later | Build tool for project-authored test ROMs (not linked into the product) |
| `ves.h` definitions header | "do not redistribute" | Not used; we write our own definitions |

## Reference emulator candidates

Named from documentation only.

| Emulator | Licence | Notes |
|---|---|---|
| MAME (`channelf`, `channlf2` and the PAL sets) | BSD-3-Clause for most of the project, GPL-2.0-or-later as a whole | Longest record of fixes verified by a hardware owner; a headless oracle build already exists in the project's tooling |
| BizHawk `ChannelFHawk` | MIT (BizHawk) | Documents both boards, NTSC and PAL, and explicit cartridge mappers |
| FreeChaF (libretro) | GPL-3.0 | No PAL; has a non-hardware "clear screen in one frame" option that must stay off |
| An FPGA core exists | GPL-2.0 | Little activity; comparison only |

Proposed: MAME as the reference, `ChannelFHawk` as the comparison, with the schematic-derived timing above taking precedence where an emulator simplifies (no emulator documents cycle accuracy). The row for `CLEAN-ROOM.md` is added by the plan's first ticket.

## Open questions

The references were read on 2026-12-24 [EMU]. What they add is noted in each row; the unknown files hold the details. A program of ours ran on both sides with the same result: [oracle.md](oracle.md).

| # | Question | Would be settled by |
|---|---|---|
| Q1 | PAL dots per line, lines per frame and frame rate, both generations. References: 312 lines of 64 µs with five lines per row, 2 MHz CPU clock (U-4080) | The two Luxor service manuals linked from the hardware wiki; a capture |
| Q2 | First-generation PAL crystal and divider; System II NTSC crystal; which models carry which clock. References: System II as the first NTSC board; second PAL generation contested (U-4080) | Same manuals; board photos |
| Q3 | 65 rows (patent) or 66 (schematic) per NTSC frame. References: 264 lines, that is 66 rows (U-4083) | A frame-rate measurement on hardware |
| Q4 | Encoding of the row palette bits and the RGB value of each colour. Adopted from the references (U-4081) | Schematic sheet 3 colour circuit; a capture |
| Q5 | Tone taps and waveforms on the second board's custom chip | System II schematic |
| Q6 | Does any released cartridge use INT REQ or a timer | Black-box runs of the library |
| Q7 | Bit assignment and timing of the two 1-bit RAM boards. Adopted from the references (U-4100) | A cartridge schematic or a board trace |
| Q8 | Firmware of the PAL models. MAME lists the same three images for every model, with SL90025 first for the Luxor one | Dump database entries per model |
| Q9 | F8 gaps: undefined opcodes and status after decimal add (adopted from the references), the interrupt freeze cycle, DC0 divergence after `XDC`, power-on contents | Test programs on hardware (unknowns U-4060..U-4064, filed with `top-f8`) |
| Q10 | What the CPU reads from an undriven data bus on this board. Reference: `FF` for empty cartridge space (U-4084) | Hardware test |
| Q11 | What happens when a cell write is requested before the previous one completed, and in which scanline phase the write lands. The references store the cell at once and cannot answer (U-4082) | Schematic study of the write sequencer; hardware test |

## Sources

| Key | Source |
|---|---|
| UG | Fairchild, *F8 User's Guide*, 67095665, 1976. <https://archive.org/details/bitsavers_fairchildf_10195648> |
| PG | Fairchild, *F8 Guide to Programming*, 1977. <https://archive.org/details/bitsavers_fairchildfng1977_5888299> |
| DS | Fairchild, *F3850 Central Processing Unit* data sheet, 1982. <https://archive.org/details/bitsavers_fairchildfralProcessingUnitdatasheet1982_5876308> |
| S1, S2 | Console board schematic FVE100, drawing 06-9002-00 (1977), sheets 1 and 2, community redraw. <https://channelf.se/veswiki/images/3/31/FVE100_schematic_sheet_1of3.gif>, <https://channelf.se/veswiki/images/0/04/FVE_schematic_sheet_2_of_3.png> |
| SB2 | SABA Videoplay 2 schematic. <https://channelf.se/veswiki/images/8/8d/SABA_VideoPlay_2_schematic.jpg> |
| PAT | US patent 4,095,791, detailed description. <https://patents.google.com/patent/US4095791A/en> |
| VW-* | Hardware wiki at <https://channelf.se/veswiki/>, pages `Port`, `Pinouts`, `VRAM`, `Accessing_VRAM`, `RAM`, `Resolution`, `Outputting_Sound`, `Reading_Controllers`, `Schach_RAM`, `Homebrew:Multi-Cart_Menu`, `Schematics` |
| WP | <https://en.wikipedia.org/wiki/Fairchild_Channel_F> and the German article |
| NE | <https://nicole.express/2021/the-most-unfair-child.html> |
| EMU | Emulators read for behaviour only, pinned in `docs/process/CLEAN-ROOM.md`: MAME, ChannelFHawk, FreeChaF |
| RID | Sean Riddle, multi-cartridge notes. <http://seanriddle.com/chanfmulti.html> |
| CHF | Videocart image format description. <https://github.com/ZX-80/Videocart-Image-Format> |
| LRDB | libretro-database `System.dat`, "Fairchild Channel F" entries. <https://github.com/libretro/libretro-database> |
