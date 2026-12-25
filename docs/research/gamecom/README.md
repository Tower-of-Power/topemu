<!-- SPDX-License-Identifier: MPL-2.0 -->
# Tiger Game.com and Pocket Pro: hardware research

- Date: 2026-12-23
- Slug: `gamecom`
- Unknown range: U-4420..U-4479 (numbers below are planned; a file is written when code needs it)
- Recommendation: **implementable with a reference emulator as the contract; the hardware record is thin**
- Scope: the original two-slot console (1997) and the one-slot Pocket Pro (1999). The modem, the
  Internet cartridge service and the PC score-upload service are out of scope beyond the serial
  port model.

This note follows the citation and confidence rules in [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).
It was written from documents only. No emulator source, vendor source or firmware disassembly was
opened. The plan is in [plan.md](plan.md).

## Confidence tags

| Tag | Meaning |
|---|---|
| `official` | A Sharp document states it for this part. |
| `official (family)` | A Sharp document states it for the sibling SM8502..SM8506 parts, which share the SM85CPU core. It holds for the core. For a peripheral it is a lead only. |
| `single-source` | One community document. |
| `second-hand` | A third-party page that says it summarises an emulator driver. A lead, to be confirmed. |
| `inferred` | Our arithmetic or reading. Never a contract. |

## What was read and what was not

Read: the Sharp 1996 Microcomputer Data Book, SM8502..SM8506 chapter \[1]; the opcode notes of a
homebrew kit \[2]; a sound-tracker manual page for the chip's sound generator \[3]; a fan archive
that reproduces Tiger's product text \[4]; a flash-cartridge README \[5]; a key-generator README
\[6]; two encyclopedic summaries \[7]\[8]; a reverse-engineering summary page \[9]; a firmware
listing \[10].

**Not read, and they matter most:**

- The **Sharp SM8521 data sheet** (56 pages, SHA-1
  `ddc2db232633a036daf5c2937f2ec6a848435a94`) \[11] and the sibling **Sharp SM8504/SM8506 data
  sheet** (76 pages, SHA-1 `1b5948e0e4a1fcc40839332567b98bd7c2f0ab18`) \[12] were read in full.
  The register map and the behaviour of the peripherals are in the header of
  `crates/top-sm8521/src/lib.rs`, with page numbers, and take precedence over this note.
- The **Sharp SM8500 series instruction manual** (and any standalone **SM8521 User's Manual**,
  issued December 1996) with the official opcode map and cycle counts. Not found. Both data
  sheets \[11]\[12] and the data book \[1] give the instruction list and the addressing modes,
  not the encodings or cycle counts. On 2026-12-25 web searches in English and Japanese and
  direct checks of `jp.sharp/ic/datasheet/micon/pdf/` found only \[11] and \[12] (the sibling
  part PDFs `sm8501`..`sm8523` returned 404). `perfectkiosk.net` and `git.kodewerx.org` were
  not reachable from the research environment.
- The 2006 community hardware notes for this console. The site is offline.
- The owner manual and the manuals of the two serial kits.

The first ticket of the plan is to obtain the first two documents. Until then the peripheral
register map comes from the reference emulator's behaviour, as the project policy allows.

## 1. Processor

**Part.** Sharp SM8521, an 8-bit single-chip microcomputer with the SM85CPU core. The chip holds
ROM, RAM, an MMU, an LCD controller, a DMA unit, a sound generator, timers, a UART and parallel
ports, and it has an external address bus with chip-enable lines for ROM, flash and SRAM.
`official` \[11] pp. 2..5.

**Core.** `official (family)` \[1] pp. 75..85, unless marked.

| Item | Value |
|---|---|
| General registers | R0..R15, eight bits each. They are **not** flip-flops: they are a 16-byte window of internal RAM. R0..R7 pair into RR0, RR2, RR4, RR6. R8..R15 are used only as the pairs RR8, RR10, RR12, RR14. R0 and RR0 cannot index. |
| Register pointer | PS0 bits 7..3 (RP). The window starts at `RP * 8` inside `0000h..00FFh`. |
| Interrupt mask | PS0 bits 2..0 (IM). Selects how many maskable levels are recognised (table in the data book; its printed rows have typesetting errors, see U-4425). |
| Flags | PS1: bit 7 C carry, 6 Z zero, 5 S sign, 4 V overflow, 3 D last operation was a subtract, 2 H half carry, 1 B result of the last bit instruction, 0 I master interrupt enable. |
| SYS | Bit 6 SPC: stack pointer is 8 bits (SPL only) when 0, 16 bits (SPH:SPL) when 1. Bits 2..0 MCNF: external memory mode. |
| Stack pointer | SPH, SPL, in the register file. |
| Program counter | 16 bits. **1020h after reset.** |
| Address space | 64 KiB. Register file `0000h..007Fh`; RAM follows; ROM area starts at `1000h`. |
| Data types | Bit, 4-bit BCD, byte, word. Word data in the register file must be at an even address. |
| Instructions | 67 mnemonics in 7 groups (the text says 68, the table totals 67). |
| Addressing modes | 23: `r`, `rr`, `@r`, `(r)+`, `-(r)`, `@rr`, `(rr)+`, `-(rr)`, `n(r)`, `nn(rr)`, `R`, `RR`, `p` (ports `0010h..0017h`), `DA`, `DAs` (`1000h..1FFFh`), `DAp` (`FF00h..FFFFh`), `@nn(r)`, `@DA`, `RA` (PC-128..PC+127), `b`, `IM`, `IML`, implied. Whether `n(r)` wraps to `0000h..00FFh` (`official` \[11] pp. 9, 54) or may reach `0100h..01FEh` (`single-source (MAME)`) is recorded in U-4423 (issue #4347). |
| Non-maskable | Two sources on the family parts: watchdog and illegal-instruction trap. |
| Reset state | R0..R15, SP, PS0 and PS1 (except I) undefined. I = 0. IE0 and IE1 cleared. Peripherals stopped. |
| Standby | HALT and STOP instructions. |

**Core registers in the register file** `official` \[11] pp. 20..21 (matching \[1] and \[12] p. 26):
IE0 `0010h`, IE1 `0011h`, interrupt flags IR0 `0012h` and IR1 `0013h`, P0..P3 `0014h..0017h`,
SYS `0019h`, clock register CKC `001Ah`, SPH `001Ch`, SPL `001Dh`, PS0 `001Eh`, PS1 `001Fh`.
The port addressing mode `p` covers `0010h..0017h`, which spans `IE0..IR1` and `P0..P3` on the
SM8521 \[11] pp. 9, 21. Write-only and reserved register readback remains open (U-4426).

**Interrupt entry** `official (family)` \[1] pp. 79, 135: the core pushes PC (two bytes) and
then PS1, so PS1 is on top of the stack. PS0 is not saved. IRET pops PS1 and then PC. The stack
grows downwards: PUSH decrements SP and then stores. Vectors are two bytes each, in a table at
`1000h..101Fh`, 16 entries, the last two for the watchdog and the illegal-instruction trap; the
reset entry `1020h` follows the table.

**Clock register** `official (family)` \[1] p. 87: bit 7 enables a speed change, bit 6 stops
the main clock, bits 5..3 select `000` main/32, `001` main/16, `010` main/8, `011` main/4,
`100` main/2, `111` sub/2 (`101` and `110` not allowed), bits 1..0 select the warm-up after STOP
(2^18, 2^17, 2^16 or 2^15 main-clock periods).

**Instruction list** \[1] Table 1: load `CLR MOV MOVM MOVW POP POPW PUSH PUSHW`; arithmetic
`ADC ADCW ADD ADDW CMP CMPW DA DEC DECW DIV EXTS INC INCW MULT NEG SBC SBCW SUB SUBW`; logic
`AND ANDW COM OR ORW XOR XORW`; control `BBC BBS BR CALL CALS DBNZ IRET JMP RET`; bit
`BAND BCLR BCMP BMOV BOR BTST BSET BXOR`; shift `RL RLC RR RRC SLL SRA SRL SWAP`; CPU
`COMC CLRC DI EI HALT NOP SETC STOP`. Multiply is 8 x 8 to 16 bits, divide is 16 by 16 with a
16-bit quotient and an 8-bit remainder, both unsigned.

**Opcode map.** `single-source` \[2], homebrew notes, with gaps its authors list. The first byte
selects the form. Rows `00..0F` are one-operand register-file forms; `10..17`, `20..27`,
`30..37`, `40..47` and `50..57` are the eight ALU operations `CMP ADD SUB ADC SBC AND OR XOR`
over five operand shapes; `60..6F` are the word ALU forms; `70..77` DBNZ; `78..7F` MOVW
immediate to a pair; `80..8F` BBC and BBS; `90..9F` JMP on 16 conditions; `A0..AF` BCLR and
BSET; `B0..BF` MOV between `r` and `R`; `C0..C7` MOV immediate to `r`; `C8..CF` MOV immediate
to a port; `D0..DF` BR on 16 conditions; `E0..EF` CALS into `1000h..1FFFh`; `F0` STOP, `F1`
HALT, `F8` RET, `F9` IRET, `FA` CLRC, `FB` COMC, `FC` SETC, `FD` EI, `FE` DI, `FF` NOP. The
condition order is `F LT LE ULE OV MI Z C T GE GT UGT NOV PL NZ NC`. Not settled by \[2]: the
operands of BBC and BBS, the sub-decode of `4E` and `4F` (the bit-transfer and bit-logic
group), `1A`/`1B` (indirect one-operand forms), `2D`/`3D`, and whether `59..5B` and `F2..F7`
trap. The notes also print `A8`/`A9` as BCLR, which contradicts the row pattern. **U-4422.**

**Timing.** `official (family)` \[1] p. 83: the system clock is the main clock divided by 2, 4,
8, 16 or 32, or the sub-clock divided by 2, chosen by three bits of the clock register. After
reset it is main/32. An internal or external memory access takes 2 system-clock cycles. The core
fetches the next opcode during the execute cycle of the current instruction; the worked example
is a 2-byte register-file move in 4 cycles. A cycle table per instruction was not found:
**U-4421.**

## 2. Clock tree

| Item | Value | Confidence |
|---|---|---|
| Main oscillator range | 1.5 to 12 MHz | `official (family)` \[1] |
| Sub oscillator | 32,768 Hz | `official (family)` \[1] |
| Main crystal fitted | **not known.** The data book uses 11,059,200 Hz as its worked example for the family. One summary says "10 MHz" \[7]. | U-4420 |
| System clock | main / {2, 4, 8, 16, 32} or sub / 2 | `official (family)` \[1] |
| Peripheral prescaler | fed by main / 2 | `official (family)` \[1] |
| Reset warm-up | 2^18 main-clock periods, in HALT | `official (family)` \[1] |

If the crystal is 11,059,200 Hz, the fastest system clock is 5,529,600 Hz, which would also
explain a "5.5 MHz" figure seen in a listing. That is `inferred`. The rationals wait for U-4420;
the plan carries the crystal as one named constant.

## 3. Video

| Item | Value | Confidence |
|---|---|---|
| Panel | 200 x 160, four grey levels, reflective. No light on the first model. | `single-source` x3 \[4]\[7]\[8] |
| Controller | Inside the SM8521, with a DMA unit beside it. | `official` \[11] |
| Depth | 2 bits per pixel. | `inferred` from four levels |
| Video RAM | `A000h..DFFFh`, 16 KiB. | `second-hand` \[9] |
| Pages | A frame is 8,000 bytes, so 16 KiB fits two. | `inferred` |
| Lines, fields, refresh | **not known.** There is no NTSC or PAL: one panel, one rate. | U-4430 |
| Byte order, orientation, bit order | **not known.** | U-4431 |
| How grey is made (stable levels or frame modulation), `GRAD`/`NORWH` polarity, contrast wheel | **not known.** Data sheet p. 37 (`official` \[11]) and MAME (`single-source (MAME)`) disagree on pixel polarity and `NORWH`; steady levels kept. | U-4432 (issue #4346) |
| DMA modes | **not known.** | U-4433 |

## 4. Audio

Mono. Two wave channels that play 4-bit samples from waveform memory, one noise channel, and a
register the program writes samples to (a software-driven DAC). 5-bit volume and 12-bit pitch
per wave channel. Most titles use the DAC register for everything. `single-source` \[3], agreed
in outline by \[4]\[7]. One fan page says both wave channels share one waveform; the tracker
manual reads as one waveform each. The family data book names the waveform memory
`WGM00..WGM1F` (32 entries) for its own parts \[1]. The frequency formula, the noise generator,
the mixer and the output filter are **U-4440..U-4442**. Speaker and 3.5 mm headphone jack, with
an analogue volume control \[7].

## 5. Memory map

| Range | Content | Confidence |
|---|---|---|
| `0000h..007Fh` | Register file: general-register window, control and peripheral registers. | `official` \[11] pp. 20..22 |
| `0080h..03FFh` | Internal RAM (1,024 bytes total, overlapping `0000h..007Fh`). `0400h..0FFFh` reserved. | `official` \[11] pp. 2, 20 |
| `1000h..1FFFh` | Internal mask ROM, 4,096 bytes. Reset enters at `1020h`. | `official` \[11] pp. 2, 20, 23 |
| `2000h..9FFFh` | Four 8 KiB windows, each banked by its own MMU register onto the external bus. | `official` \[11] pp. 20, 45..46 |
| `A000h..DFFFh` | Video RAM, 16 KiB (write only during CPU access). | `official` \[11] pp. 20, 34 |
| `E000h..FFFFh` | Extended I/O and RAM (example system shows up to 8 KiB SRAM). | `official` \[11] pp. 20, 46, 55 |

## 6. Interrupts

The family parts have 2 non-maskable and 14 maskable sources (10 internal, 4 external), enable
registers IE0 and IE1, and a level mask in PS0 \[1]. The SM8521 has different peripherals, so
its source list, priority order and vector addresses are **not known** from the documents read:
**U-4425**. An interrupt pushes PS1 and PC \[1].

## 7. Media

- Cartridge: plain ROM on a card edge with 21 address lines (2 MiB). Sizes from 32 KiB to
  2 MiB. A ROM smaller than 2 MiB is mirrored. The smallest retail card connects 15 address
  lines. `single-source` \[5], sizes agreed by \[4].
- The system reads a header from the cartridge. One flash-cartridge author found it looks at
  offset `40000h`. `single-source`, called a guess by its author \[5]. The header carries an icon
  that the launcher shows when both slots are full \[4].
- The firmware validates a cartridge before it starts it \[6]. The check is **not documented**:
  **U-4450**.
- No cartridge with save memory or extra chips was found. The two serial kits ship a cartridge
  each; whether those hold more than ROM is not known. U-4452.
- Save data (high scores, phone book, calendar) lives in the console's RAM, kept by a lithium
  cell \[7]\[8]. Size and mapping: **U-4451**.
- Dump file extensions seen: `.bin`, `.tgc`.
- Two slots on the first model, one on the Pocket Pro. How a slot is selected: U-4450.

## 8. Controls

- Eight-way pad, A, B, C, D, Menu, Sound, Pause, a reset button on the underside, a power
  switch, a volume wheel and a contrast wheel \[7].
- Resistive touch panel over the screen, read as a grid of **12 x 10** zones, used with a
  stylus. `single-source` x3 \[4]\[7]\[8]. No document gives the scan method, the port lines or
  what happens with two zones pressed: **U-4445**.
- Port and bit of each key: **U-4446**.

## 9. Serial port

The chip has a UART \[11]. The console's port serves three cables: a two-console link cable, a
cable to an external modem (the kit asks for 14,400 bit/s or faster and ships a cartridge), and
a cable to a PC (a second kit with its own cartridge) \[4]\[7]. Both services are gone. Baud
rate, framing and every protocol: **U-4455**. A third-party summary says the reference
emulator's serial port is unresolved \[9]. The Pocket Pro keeps the port, and link play on it is
reported unreliable \[4].

## 10. Firmware

Both images are required. No free replacement exists, and most system calls are undocumented
\[6], so a high-level replacement is not realistic now.

| Image | Size | SHA-1 | Confidence |
|---|---|---|---|
| Internal MCU ROM | 4 KiB | `03368237e8fed4a8724f3b4a1596cf4b17c96d33` | `single-source` listing \[10], not checked against a dump |
| External system ROM | 256 KiB | `97f782e72d738f4d7b861363266bf46b438d9b50` | same |

The external ROM holds the launcher and the built-in applications (card game, phone book,
calendar, calculator, high scores). Whether the Pocket Pro has a different image: **U-4465**.

## 11. Models and regions

| Model | Date | Slots | Cells | Screen | Notes |
|---|---|---|---|---|---|
| Game.com | 1997-09 (US), late 1997 (UK) | 2 | 4 x AA, optional 9 V adapter | 3.5 in, unlit | serial port, headphone jack |
| Pocket Pro (lit) | mid 1999 (US) | 1 | 2 x AA | 2.8 in, front light sold as "backlit" | serial port present |
| Pocket Pro (unlit) | 1999 | 1 | 2 x AA | 2.8 in | several shell colours |

`single-source` \[4]\[7]\[8]. No region lock and no regional hardware variant was found.
Electrical differences between the models (board, MCU mask, crystal): **U-4460**. Product
decision implied: one machine with a model option that changes the slot count only, until
U-4460 says more.

## 12. Library

Twenty retail game cartridges plus the two serial-kit cartridges, and one built-in game.
Nineteen announced titles were not released; one prototype was dumped in 2022. No title is
known to need hardware beyond ROM, the touch panel and the serial port. `single-source`
\[4]\[7].

## 13. What TopEmu already has

| Crate | Use here |
|---|---|
| `top-state`, `top-state-derive` | State structs and snapshots for the CPU, the MCU peripherals and the machine. |
| `top-time` | Clock domain and rational accumulator. A new domain id is needed (assigned by the guardian). |
| `top-bus` | Bus-cycle and observer types for debugger access. |
| `top-cart` | Cartridge identification by hash. |
| `top-audio` | Board mix and the canonical sample grid for the mono output. |
| `top-io` | The pointer structure used by the light guns (`x`, `y`, `offscreen`, `buttons`) is the shape the touch panel needs. See the KERNEL-GAP in the plan. |
| `top-core`, `top-systems`, `top-session`, `top-host-api` | Kernel, facade, session and debugger contracts, as for every family. |
| `top-sm83` | **Not reusable.** Same vendor, unrelated architecture. It is the model for the crate layout only. |

Nothing else is shared: no existing chip crate matches the LCD controller, the sound generator
or the MMU.

## 14. What is new

- `top-sm85`: the SM85CPU core. Register window in RAM, 23 addressing modes, 67 instructions.
- `top-sm8521`: the on-chip peripherals: MMU, LCD controller, DMA, timers, sound generator,
  UART, ports, interrupt controller, clock control.
- `top-gamecom`: the board: slots, external ROM, keys, touch grid, serial connector, battery RAM.
- `top-machine-gamecom`: the machine assembly.

## 15. Test ROMs

**None found.** No hardware test suite and no accuracy ROM exists for this console or for the
SM85CPU. Homebrew exists: a development kit with examples (MIT) \[2], a few demos, and an open
flash cartridge (GPL-3.0) \[5]. The project will have to write its own instruction tests and,
later, run them on a console through a flash cartridge.

## 16. Reference emulator candidates

| Emulator | Licence | Trusted for | Notes |
|---|---|---|---|
| MAME (`gamecom` driver) | BSD-3-Clause and GPL-2.0-or-later per file (not checked for this driver) | The only maintained emulator of this console. | A third-party summary says its CPU timing, sound and serial port are marked unresolved \[9]. |

A historical emulator by the author of the 2006 notes exists and is not maintained. The vendor
had an internal emulator that was never released. The reference is therefore MAME, as
`single-source (MAME)`. Whoever reads it may also implement; no code is copied from it.

## 17. Open questions that need a hardware owner

1. The marking of the main crystal, and whether a 32,768 Hz crystal is fitted (U-4420).
2. The clock divider the firmware selects, measured on a pin (U-4420).
3. The LCD frame rate, and whether grey levels flicker (U-4430, U-4432).
4. The touch grid: real zone count, and the reading with two zones pressed (U-4445).
5. The key matrix, and which of Power, Reset, Sound, Volume and Contrast reach the MCU (U-4446).
6. The size of the battery RAM and whether the Pocket Pro has it (U-4451).
7. The cartridge connector pinout, the slot select, and the header check (U-4450).
8. Pocket Pro: same external ROM? Is the light visible to software? (U-4460, U-4465)
9. The link-cable wiring and the UART settings a title uses (U-4455).
10. The audio path: level at the DAC pin, filter, speaker against headphone (U-4442).
11. Cycle counts of each instruction, by a timer-based test program (U-4421).

## References

1. Sharp, *1996 Microcomputer Data Book*, chapter "SM8502/SM8503/SM8504/SM8505/SM8506", printed
   pp. 64..90 (core description pp. 75..85). Bitsavers, `components/sharp/_dataBooks/`.
2. Blitpost, *Game.com assembly hexcode documentation V1*, in the GameComHDK repository (MIT),
   <https://github.com/Tpot-SSL/GameComHDK>. Only this text file and the README were read.
3. Furnace manual, "Sharp SM8521", <https://tildearrow.org/furnace/doc/v0.6/7-systems/sm8521.html>.
4. *The End of the Game.com* fan archive, system, Internet, Web Link and icon pages,
   <https://www.diskman.com/presents/gamecom/>. Two pages reproduce Tiger's 1997 product text.
5. game.flash README (GPL-3.0), <https://github.com/zwenergy/game.flash>.
6. gc95 README (MIT), <https://github.com/simontime/gc95>.
7. Wikipedia, "Game.com", <https://en.wikipedia.org/wiki/Game.com>.
8. Racketboy, "Tiger Game.com 101",
   <https://www.racketboy.com/retro/tiger-game-com-101-a-beginners-guide>.
9. Retro Reversing, "Game.com", <https://www.retroreversing.com/gamecom>. Says it summarises an
   emulator driver.
10. Retrobios firmware listing, <https://abdess.github.io/retrobios/emulators/mame-files-2/>.
11. Sharp, *SM8521 8-Bit Single-Chip Microcomputer* data sheet, 56 pages, 1997,
    <https://jp.sharp/ic/datasheet/micon/pdf/sm8521.pdf>. SHA-1
    `ddc2db232633a036daf5c2937f2ec6a848435a94`.
12. Sharp, *SM8504/SM8506 8-Bit Single-Chip Microcomputers* data sheet, 76 pages,
    <https://jp.sharp/ic/datasheet/micon/pdf/sm8500.pdf>. SHA-1
    `1b5948e0e4a1fcc40839332567b98bd7c2f0ab18`.
