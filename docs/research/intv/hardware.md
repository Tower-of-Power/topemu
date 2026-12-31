<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mattel Intellivision: hardware research

- **Date:** 2026-12-23
- **Slug:** `intv`. Unknown range U-4300..U-4359.
- **Status:** research. No code. The plan is in [plan.md](plan.md).
- **Scope:** the Master Component and its console variants (Intellivision II,
  the Sears and Tandy models, the INTV Corp. reissues), the Intellivoice and
  the game-relevant half of the Entertainment Computer System (ECS). The ECS
  as a home computer (BASIC, cassette, printer) is out of scope.

**Provenance.** Written from documentation-class sources only: the General
Instrument manuals, hardware wikis and prose reverse-engineering write-ups
listed under [References](#references). The author opened no emulator source,
no vendor source and no firmware disassembly. Candidate reference emulators
are named from their own documentation.

**Limits of this session.** The SDK-1600 documentation site \[5] did not
answer during the session, so the claims that cite only \[5] are written
from the author's prior reading of it and are marked accordingly; they must
be re-read against the documents before the STIC timing tickets close.

**Confidence marks.** Each claim carries one of:

- **official**: a manufacturer document says it.
- **consensus**: two or more independent write-ups agree.
- **single**: one write-up says it.
- **inferred**: follows from marked facts, reasoning given.
- **unknown**: not established. Carries a `U-43xx` number.

Numbers in brackets cite the reference list.

## 1. Inventory

| Part | Device | Notes | Mark |
| --- | --- | --- | --- |
| Processor | General Instrument CP1610 | 16-bit, 10-bit instruction words ("decles"), member of the CP1600 family | official \[1]\[2] |
| Video | GI AY-3-8900 "STIC" (AY-3-8900-1 in later boards) | 20 × 12 background cards, 8 moving objects, shares the CPU bus | official \[3], consensus \[4]\[5] |
| Sound and I/O | GI AY-3-8914 | AY-3-8910 core with a different register order and 6-bit level registers. Its two I/O ports read the hand controllers | official \[6], consensus \[4]\[7] |
| System ROM | Executive ROM, 4096 decles at `$1000` | 10-bit words | consensus \[4]\[8] |
| Character ROM | GROM, 2048 bytes at `$3000` | 256 card pictures of 8 × 8 | consensus \[4]\[5] |
| Character RAM | GRAM, 512 bytes at `$3800` | 64 programmable cards | consensus \[4]\[5] |
| Scratch RAM | 240 bytes at `$0100` | 8 bits wide | consensus \[4]\[8] |
| System RAM | 352 words at `$0200` | 16 bits wide. Holds the background table and the stack | consensus \[4]\[8] |
| Controllers | two hand controllers | 16-direction disc, 12-key pad, three distinct action buttons | consensus \[4]\[9] |

### 1.1 Clock tree

All rates derive from one crystal per television standard.

| Quantity | NTSC | PAL / SECAM | Mark |
| --- | --- | --- | --- |
| Crystal | 3 579 545 Hz = 39 375 000 / 11 Hz | 4 000 000 Hz | consensus \[4]\[5] |
| STIC pixel clock | crystal | crystal | consensus \[5] |
| CP1610 two-phase clock | crystal / 2 | crystal / 2 | consensus \[4] |
| CP1610 machine cycle ("cycle" in all Intellivision timing) | crystal / 4 = 9 843 750 / 11 Hz ≈ 894 886.36 Hz | 1 000 000 Hz | consensus \[4]\[5] |
| PSG clock | crystal / 2 ≈ 1 789 772.7 Hz | 2 000 000 Hz | consensus \[4]\[7] |
| PSG tone frequency for period `P` | PSG clock / (16 · P) ≈ 111 860.8 / P Hz | 125 000 / P Hz | official \[6], inferred |
| Machine cycles per line | 57 | 64 | consensus \[5] |
| Lines per frame (no interlace) | 262 | 312 | consensus \[5] |
| Machine cycles per frame | 14 934 | 19 968 | consensus \[5] |
| Pixel clocks per line / frame | 228 / 59 736 | 256 / 79 872 | inferred from the rows above |
| Frame rate | 39 375 000 / (11 · 59 736) ≈ 59.9227 Hz | 4 000 000 / 79 872 ≈ 50.0801 Hz | inferred |

A PAL console generates its colour subcarrier from a second crystal; the
4 MHz crystal alone sets program timing (single \[4]). The PAL and SECAM line
and frame structure above is less well documented than NTSC: U-4305.

The Intellivoice adds a 3.12 MHz crystal for the SP0256 (official \[10]). It is
asynchronous to the main crystal. Speech samples leave the chip at
3 120 000 / 312 = 10 000 Hz (official \[10]).

**Project time (inferred, a plan decision):** one tick per crystal period.
NTSC runs 39 375 000 / 11 ticks per second, a machine cycle is 4 ticks, a line
228 and a frame 59 736. PAL runs 4 000 000 ticks per second, a line is 256
ticks and a frame 79 872. The speech clock needs its own domain.

## 2. CP1610 processor

Source: the GI CP-1600 microprocessor manual and the CP-1610 data sheet
\[1]\[2] unless a line says otherwise.

- Eight 16-bit registers. R0 to R3 are general. R1 to R3 can also hold a
  data address. R4 and R5 are data addresses that increase after each use.
  R6 is the stack pointer: it increases after a write and decreases before a
  read, so the stack grows upward. R7 is the program counter. (official)
- Status: Sign, Zero, Overflow, Carry, plus the interrupt enable latch and
  the double-byte-data latch set by the `SDBD` prefix for one instruction.
  (official)
- Instruction words are 10 bits. Memory is 16 bits wide on the bus; ROM that
  holds code is commonly 10 bits wide and the upper six bits read as zero.
  (official, consensus \[4])
- 16-bit multiplexed address and data bus. Three outputs, BDIR, BC1 and BC2,
  name the bus phase of every machine cycle. Devices decode the phases
  themselves; the STIC and the PSG are built for this bus. (official)

| BDIR | BC2 | BC1 | Phase | Meaning |
| --- | --- | --- | --- | --- |
| 0 | 0 | 0 | NACT | no action, bus floats |
| 0 | 0 | 1 | ADAR | the addressed device drives data, which becomes the next address (direct addressing) |
| 0 | 1 | 0 | IAB | interrupt address to bus: an external device supplies the vector |
| 0 | 1 | 1 | DTB | data to bus: the addressed device drives, the CPU reads |
| 1 | 0 | 0 | BAR | bus to address register: the CPU drives an address |
| 1 | 0 | 1 | DW | data write, first cycle: the CPU drives data |
| 1 | 1 | 0 | DWS | data write strobe: data still driven, devices latch |
| 1 | 1 | 1 | INTAK | interrupt acknowledge: the CPU drives the stack address |

The phase table is official \[1]; the order of DW and DWS codes agrees with
the AY-3-8910 bus control table \[6] (inferred cross-check).

- Bus requests: `BUSRQ` asks the CPU to release the bus, `BUSAK` grants it.
  The grant can only happen at the end of an interruptible instruction.
  (official)
- Interrupts: `INTRM` is maskable, `INTR` is not. Both are sampled only
  after an interruptible instruction. In the Intellivision the STIC drives
  `INTRM` once per frame and `INTR` is not used. The board supplies `$1000`
  as the reset address and `$1004` as the interrupt address during IAB.
  (official for the mechanism, consensus \[4]\[5] for the wiring)
- Non-interruptible instructions: `SDBD`, `EIS`, `DIS`, `TCI`, `CLRC`,
  `SETC`, every `MVO` form, every shift and rotate, `GSWD`, `RSWD`... the
  exact list is taken from the manual's instruction table during
  implementation (official). A long run of non-interruptible instructions
  delays both the interrupt and the STIC bus request, which software can use
  and abuse (consensus \[4]\[5]).
- Instruction set: 87 basic instructions in the manual's count. The opcode
  map by upper bits (official):

| Decle range | Instructions |
| --- | --- |
| `$000`–`$007` | `HLT`, `SDBD`, `EIS`, `DIS`, jump group (three decles: `J`, `JE`, `JD`, `JSR`, `JSRE`, `JSRD`), `TCI`, `CLRC`, `SETC` |
| `$008`–`$03F` | `INCR`, `DECR`, `COMR`, `NEGR`, `ADCR`, `GSWD`, `NOP`, `SIN`, `RSWD` |
| `$040`–`$07F` | `SWAP`, `SLL`, `RLC`, `SLLC`, `SLR`, `SAR`, `RRC`, `SARC` on R0–R3, by one or two positions |
| `$080`–`$1FF` | `MOVR`, `ADDR`, `SUBR`, `CMPR`, `ANDR`, `XORR` (source and destination register) |
| `$200`–`$23F` | conditional branches, 16 conditions, forward or backward, with the external-condition form `BEXT` |
| `$240`–`$3FF` | `MVO`, `MVI`, `ADD`, `SUB`, `CMP`, `AND`, `XOR` with direct, indirect, auto-increment, stack and immediate modes |

- Timing is fixed per instruction and mode, from 4 to 12 machine cycles, with
  one more when the destination is R6 or R7 for register operations and two
  more for double-byte indirect reads. (official)
- Behaviour the manual leaves open (flags after two-position shifts, `SDBD`
  before instructions that are not memory reads, `HLT` resumption, `SIN`,
  `TCI`): U-4301.

There is no public per-instruction test-vector corpus for this processor
that we know of (unknown; see section 9). The implementation must produce
its own vectors from the manual.

## 3. STIC (AY-3-8900)

Sources: the GI AY-3-8900 data sheet \[3], the Intellivision wiki \[4] and the
prose STIC documentation distributed with the SDK-1600 \[5].

### 3.1 Picture

- Background: 20 columns × 12 rows of 8 × 8 cards = 160 × 96 pixels. Each
  pixel covers two scan lines, so the picture uses 192 lines. The rightmost
  pixel column is not shown: 159 × 96 visible. (consensus \[4]\[5])
- The background table ("BACKTAB") is 240 words of system RAM at
  `$0200`–`$02EF`. The STIC does not read it live: once per card row it takes
  the bus and copies 20 words into an internal row buffer. (consensus)
- 16 colours: eight primaries (indices 0–7) and eight pastels (8–15).
  (official)
- Two background modes, chosen by a handshake during vertical blank
  (section 3.4):
  - **Colour Stack.** Foreground colour per card, background colour from a
    four-entry circular stack that a card can advance. GROM cards 0–255 and
    GRAM cards 0–63. Includes the Coloured Squares sub-mode, which splits a
    card into four 4 × 4 blocks of primary colours.
  - **Foreground/Background.** Both colours per card, foreground limited to
    primaries, only cards 0–63 of either source.
- Eight moving objects ("MOBs"), 8 pixels wide, 8 or 16 rows tall, with
  horizontal doubling, vertical scaling by 1, 2, 4 or 8 from a half-height
  base, mirroring in both axes, a priority bit that puts the object behind
  set background pixels, and a visibility bit separate from collision
  participation. Coordinates place (8, 8) at the first visible pixel.
  (consensus)
- Horizontal and vertical delay registers shift the whole background by 0–7
  pixels for smooth scrolling. Two border-extension bits hide the left
  8 pixels and the top 8 pixels to cover the edge that scrolls in.
  (consensus)

### 3.2 Register map

The STIC has 64 register addresses. Its data path is 14 bits wide.

| Address | Register | Bits | Mark |
| --- | --- | --- | --- |
| `$00`–`$07` | MOB X | 7:0 X position, 8 interaction (collisions) enable, 9 visible, 10 double width | consensus \[4]\[5] |
| `$08`–`$0F` | MOB Y | 6:0 Y position, 7 sixteen rows, 8 double height, 9 quadruple height, 10 mirror X, 11 mirror Y | consensus |
| `$10`–`$17` | MOB attribute | 2:0 foreground colour low bits, 10:3 card number, 11 card from GRAM, 12 foreground colour bit 3, 13 behind background | consensus |
| `$18`–`$1F` | MOB collision | 7:0 hit MOB 0–7, 8 hit background, 9 hit border. Bits stick until the program clears them. A MOB never reports itself | consensus |
| `$20` | Display enable | write strobe, must be repeated every frame | consensus |
| `$21` | Mode select | a read selects Colour Stack, a write selects Foreground/Background (the access is the command, the data is ignored) | consensus \[4] |
| `$28`–`$2B` | Colour stack | 3:0 colour | consensus |
| `$2C` | Border colour | 3:0 colour | consensus |
| `$30` | Horizontal delay | 2:0 | consensus |
| `$31` | Vertical delay | 2:0 | consensus |
| `$32` | Border extension | 0 left column, 1 top row | consensus |
| others | unused | read as all ones in the low 14 bits | single \[5] |

Unimplemented bits of a register read as one within the 14-bit path, bits
15:14 read as zero, and the collision bit of a MOB with itself always reads as
zero (consensus \[15]\[16]). Outside the window of section 3.4 a read at `$00` to
`$7F` returns the address masked with `$0E` (single \[15]). U-4302 holds what
is left.

Background word formats (consensus \[4]\[5]):

| Mode | Bits |
| --- | --- |
| Colour Stack, GROM card | 2:0 foreground, 10:3 card, 11 = 0, 12 = 0, 13 advance the stack before this card |
| Colour Stack, GRAM card | 2:0 foreground low, 8:3 card, 11 = 1, 12 foreground bit 3, 13 advance |
| Coloured Squares (Colour Stack, 11 = 0, 12 = 1) | 2:0, 5:3, 8:6 colours of three blocks; 13, 10, 9 colour of the fourth; colour 7 shows the current stack colour |
| Foreground/Background | 2:0 foreground, 8:3 card, 11 GRAM, background colour from bits 12, 13, 10, 9 (bit 3, bit 2, bits 1:0 in the wiki's ordering; to be confirmed against \[5] at implementation) |

### 3.3 Address space presence

- STIC registers answer at `$0000`–`$003F`, with a read-only repeat at
  `$0040`–`$007F`. Writes also land through write-only aliases at `$4000`,
  `$8000` and `$C000` (+`$00`–`$3F`), because the chip decodes only part of
  the address; the mode-select access at `$4021`, `$8021` and `$C021` works
  in both directions. Cartridges that map ROM there must cope.
  (consensus \[4]\[5])
- GRAM answers at `$3800`–`$39FF` and repeats through `$3FFF` for reads
  and writes; write-only aliases exist at `$7800`–`$7FFF`, `$B800`–`$BFFF`
  and `$F800`–`$FFFF`. (consensus \[4])
- The STIC sits between the CPU bus and the graphics memories. During
  active display the CPU cannot reach GROM or GRAM, and STIC registers
  ignore it. (consensus)

### 3.4 Frame sequence

In machine cycles from the vertical-blank interrupt (NTSC). The structure is
consensus \[4]\[5]\[15]\[16]; the marks give the source of each count.

| Cycle | Event | Mark |
| --- | --- | --- |
| 0 | Interrupt request. The processor enters the handler at `$1004` when its current instruction allows; the acknowledge ends the request | consensus |
| 2 900 | STIC registers close. A write to `$20` before this point turns the picture of this frame on | single \[4]\[15], "about 2 000" from memory in \[5] |
| 2 907 | The request ends if it was not acknowledged | single \[15]; \[16] holds it for 3 790 |
| 3 796 | GROM and GRAM close; a short bus request of 57 cycles | 3 780 to 3 796 consensus; the short request in \[15]\[16] |
| 3 939 + `h`/4 + 114 `v` + 912 `n` | Bus request of card row `n` (0 to 11), 110 cycles; `h` and `v` are the delay registers | \[15]; \[5] starts at 3 933 and \[16] at about 3 891, both with 110 cycles |
| 14 883 | Extra bus request of 44 cycles, only when `v` is zero | \[15]; \[16] uses a full length |
| 14 934 | Next frame (262 lines of 57 cycles) | consensus |

- **Stolen time is the cross-check.** \[5] gives 13 518 cycles per frame left
  to the program with no vertical delay and 13 572 with one, so 1 416 and
  1 362 are lost. The requests of the table add up to 1 421 and 1 377. An earlier version of this
  section had the extra request the wrong way round.
- **No picture.** Without the write to `$20` the frame shows the border
  colour, no bus request happens, and registers and graphics memories stay
  reachable for the whole frame (consensus \[5]\[15]).
- **After a picture** nothing is reachable until the processor acknowledges
  the interrupt (single \[15]).
- **Late grant.** The processor grants only after an interruptible
  instruction, whether or not interrupts are enabled. A grant later than 68
  cycles into the request (\[15]; about 57 in \[4]) does not advance the
  background table, so a row is shown twice and the picture below moves
  down. Software uses this on purpose for effects.

Open details: U-4300.

Collision detection runs as the picture is composed and updates the
collision registers for the next vertical blank (consensus).

### 3.5 Variants

The Intellivision II uses the AY-3-8900-1. Reported differences concern
analogue output and an external video input used by a pass-through
peripheral, not the register model (single \[4]): U-4308.

## 4. Sound: AY-3-8914

- Same generators as the AY-3-8910: three tone channels, one noise source,
  one envelope. TopEmu's `top-ay` implements these. (official \[6])
- Register order differs. At `$01F0`–`$01FF` (consensus \[4]\[7]):

| Address | Register | AY-3-8910 number |
| --- | --- | --- |
| `$01F0`–`$01F2` | tone period low, channels A, B, C | R0, R2, R4 |
| `$01F3` | envelope period low | R11 |
| `$01F4`–`$01F6` | tone period high (4 bits), channels A, B, C | R1, R3, R5 |
| `$01F7` | envelope period high | R12 |
| `$01F8` | enables (tone 2:0, noise 5:3, port directions 7:6) | R7 |
| `$01F9` | noise period (5 bits) | R6 |
| `$01FA` | envelope shape (4 bits) | R13 |
| `$01FB`–`$01FD` | level, channels A, B, C (6 bits) | R8, R9, R10 |
| `$01FE` | I/O port A: right hand controller | R14 |
| `$01FF` | I/O port B: left hand controller | R15 |

- Level registers are 6 bits. Bits 3:0 are the fixed level. Bits 5:4 select
  the envelope: `00` fixed level, `11` the envelope at full scale
  (consensus \[4]\[7]). The settings `01` and `10` are reported to give an
  attenuated envelope (single \[7], not confirmed this session). On some
  chips bit 5 does not read back: programs are told to tolerate `$1F` after
  writing `$3F` (single \[4]). The attenuated settings, the read-back
  masks and the DAC curve of this part: U-4303.
- A tone period of zero behaves as 4096 (single \[4]); `top-ay` currently
  treats zero as one for its other variants, so this is a variant property.
- The chip sits on the CPU bus directly and decodes the bus phases itself;
  only the low 8 bits are connected, the upper bits read as zero
  (consensus \[4]).
- Later boards carry the AY-3-8914A; the ECS adds an AY-3-8917 at
  `$00F0`–`$00FF` with the same register order (consensus \[4]). Electrical
  differences between these parts: U-4303.
- Audio is mono, the three channels summed on the board.

## 5. Memory map

Master Component (consensus \[4]\[8]):

| Range | Width | Device |
| --- | --- | --- |
| `$0000`–`$003F` | 14 | STIC registers |
| `$0080`–`$0081` | 16 | Intellivoice, when attached |
| `$00E0`–`$00E3` | 8 | ECS serial port, when attached |
| `$00F0`–`$00FF` | 8 | ECS sound chip, when attached |
| `$0100`–`$01EF` | 8 | scratch RAM |
| `$01F0`–`$01FF` | 8 | AY-3-8914 |
| `$0200`–`$035F` | 16 | system RAM. `$0200`–`$02EF` background table, stack from `$02F1` by Executive convention |
| `$0400`–`$04FF` | 10 | extra Executive ROM, Intellivision II only |
| `$1000`–`$1FFF` | 10 | Executive ROM |
| `$2000`–`$2FFF` | 10 | ECS ROM segment (paged) |
| `$3000`–`$37FF` | 8 | GROM, through the STIC |
| `$3800`–`$39FF` | 8 | GRAM, through the STIC, repeated to `$3FFF` |
| `$4000`–`$47FF` | 8 | ECS RAM, when attached |
| `$4800`–`$4FFF` | — | cartridge, checked by the Executive at start-up |
| `$5000`–`$6FFF` | 10 or 16 | cartridge, the standard 8K position |
| `$7000`–`$7FFF` | 10 | ECS ROM segment (paged), or cartridge |
| `$8000`–`$FFFF` | — | cartridge space, with the alias holes of section 3.3. `$E000`–`$EFFF` is an ECS ROM segment when attached |

Unmapped addresses read the floating bus. On this bus the value last driven
tends to persist; the standard assumption in the write-ups is `$FFFF`
(single \[4]): part of U-4302.

## 6. Media

### 6.1 Cartridges

- Edge connector carrying the full CPU bus and the phase lines. A cartridge
  may map ROM or RAM anywhere the console does not answer. (consensus \[4])
- Original-era boards (consensus \[4]):
  - plain ROM, 4K to 24K decles in up to three or four segments at fixed
    addresses (`$5000`, `$6000`/`$D000`, `$F000`, `$9000`–`$BFFF`, `$4800`);
  - ROM plus cartridge RAM (8-bit or 16-bit, typically 1K at `$D000` or
    `$8800`), three or four titles;
  - Mattel "page flipping" used by the ECS ROM and late large titles: a
    write of `$xA5p` to address `$xFFF` selects page `p` of the 4K segment
    `x` (consensus \[4]\[5]).
- Later homebrew boards: the Intellicart and Cuttle Cart 3 (RAM-backed,
  16-bit wide, 2K-granular bank switching controlled at `$0040`–`$005F`),
  JLP boards (16-bit RAM at `$8040`–`$9F7F`, multiply and divide
  accelerators, flash save area) and LTO Flash (consensus \[4]\[11]).
  JLP is the one the current homebrew library needs most.
- No copy protection. The Intellivision II Executive adds a check of the
  cartridge header's copyright field that rejects some third-party
  cartridges made before it (consensus \[4]): U-4308 for the exact test.

### 6.2 File formats

| Format | Content | Mark |
| --- | --- | --- |
| `.bin` + `.cfg` | `.bin` holds decles as 16-bit big-endian words, segments concatenated. The text `.cfg` gives the map: `[mapping]` (file offset range = address, optional page), `[memattr]` (RAM ranges and widths), `[preload]`, `[bankswitch]`, `[vars]` (voice, ECS, JLP flags), `[macro]` | consensus \[5]\[11] |
| `.int`, `.itv` | the same raw words with no map. The map comes from a database keyed by content hash, or the default single segment at `$5000` | consensus \[11] |
| `.rom` | Intellicart container: sync byte (`$A8`; `$41` and `$61` for Cuttle Cart 3 variants), segment count and its complement, then per segment a page range, big-endian words and a CRC-16; then a 16-byte attribute table (read, write, narrow, bank-switch per 2K) and a 32-byte fine address table with their CRC | consensus \[5]\[11] |
| `.luigi` | LTO Flash container with feature flags, optionally encrypted to one device | single \[11]; encrypted files are out of scope |

A `.bin` without `.cfg` cannot be mapped reliably without a database. The
project needs its own table of original-era cartridge maps keyed by SHA-1,
compiled from the published per-cartridge memory maps \[4].

## 7. Controllers and peripherals

### 7.1 Hand controller

Eight lines per controller, read through a PSG port, low when a contact
closes (consensus \[4]\[9]). With "1" meaning closed:

| Input | Pattern |
| --- | --- |
| Keypad 1, 2, 3 | `$81`, `$41`, `$21` |
| Keypad 4, 5, 6 | `$82`, `$42`, `$22` |
| Keypad 7, 8, 9 | `$84`, `$44`, `$24` |
| Clear, 0, Enter | `$88`, `$48`, `$28` |
| Action: top (both top buttons are one contact) | `$A0` |
| Action: bottom left | `$60` |
| Action: bottom right | `$C0` |
| Disc N, NNE, NE, ENE | `$04`, `$14`, `$16`, `$06` |
| Disc E, ESE, SE, SSE | `$02`, `$12`, `$13`, `$03` |
| Disc S, SSW, SW, WSW | `$01`, `$11`, `$19`, `$09` |
| Disc W, WNW, NW, NNW | `$08`, `$18`, `$1C`, `$0C` |

The patterns overlap: the port value is the OR of everything pressed, so
disc plus keypad and action plus keypad combinations cannot be told apart,
and two action buttons together look like a keypad key. Games were designed
around this. The emulator must OR the patterns and must not "fix" the
conflicts. (consensus) The electrical behaviour of real membrane contacts
under multiple presses: U-4307.

Each game shipped with two plastic keypad overlays. The desktop should be
able to show an overlay picture supplied by the user; overlays are artwork
and are not shipped.

### 7.2 Intellivoice

- GI SP0256-012 speech processor with a 2K internal ROM of resident phrases,
  plus an SPB640 interface chip with a 64-decle FIFO so that cartridges can
  stream their own speech data. (official \[10], consensus \[4])
- `$0080`: write loads a phrase address (`ALD`); read returns the ready
  status in bit 15. `$0081`: write queues a 10-bit decle in the FIFO, with a
  reset command bit; read returns FIFO-full in bit 15. (consensus \[4]\[5])
- The SP0256 is a 12-pole digital filter driven by a small sequencer that
  reads a serial bit stream. The full specification (registers, bit maps,
  coefficient table, instruction set) is in the header of
  `crates/top-sp0256`. Its main source is General Instrument's own design
  specification of November 1981, found after the first version of this
  document; the community write-up of the instruction set agrees with it
  on every field width. (official, consensus) What stays open: U-4306.
- Five original-era titles use it.

### 7.3 ECS, game-relevant half

- Second sound chip at `$00F0`–`$00FF`; its ports read the ECS keyboard, the
  music keyboard or two more hand controllers.
- 2K of 8-bit RAM at `$4000`–`$47FF`.
- 12K of ROM in three paged segments (`$2000`, `$7000`, `$E000`).
- Serial port at `$00E0`–`$00E3` (cassette and printer): out of scope.
- Six original-era titles need it, mostly for the extra sound
  channels, controllers or the music keyboard. (consensus \[4])

### 7.4 Not planned

The Keyboard Component (a 6502-based computer that takes over the video
path), the PlayCable adapter and the System Changer are out of scope: the
first two are computer or network products, the third is another console.

## 8. Firmware

| Image | Size | Required for | Mark |
| --- | --- | --- | --- |
| Executive ROM | 4096 decles (8192 bytes as big-endian words). Published SHA-1 `5a65b922b562cb1f57dab51b73151283f0e20c7a` \[13]\[16] | every original-era game: games call its routines and use its frame scheduler | consensus \[4]\[8]; hash consensus |
| GROM | 2048 bytes. Published SHA-1 `f9608bb4ad1cfe3640d02844c7ad8e0bcd974917` \[13]\[16] | every game that draws text or the built-in shapes | consensus; hash consensus |
| Intellivision II Executive | 4096 + 256 decles | the Intellivision II model only | consensus \[4] |
| Sears Executive | 4096 decles | the Sears model only (differs in the title screen) | consensus \[4] |
| ECS ROM | 12 288 decles | ECS titles | consensus \[4] |
| Intellivoice resident ROM | 2048 bytes | speech titles (resident phrases and the SP0256 start-up) | consensus \[4] |

Images are identified by SHA-1 only and are never committed. The
values of the other four, which only \[16] publishes, are in
`crates/top-intv/src/profile.rs`. All must be checked against the project's
private firmware pool when the images are added to it (U-4304).

**Free replacement.** A minimal Executive and a minimal GROM written by the
SDK-1600 author exist and are described as original work that boots
homebrew which bypasses the Executive, and not original-era games
(single, forum description; licence not confirmed). No complete free
Executive is known to us. What a complete one would need: the reset entry at `$1000`; the cartridge header walk
(start address, title and year fields, initial GRAM pictures, the flag that
skips the title screen); the interrupt dispatch at `$1004` through the RAM
vector at `$0100`–`$0101`; and, for original-era games, the Executive's
process scheduler, MOB motion and collision dispatch, sound and timer
services, and hand-controller decoding, which games call at fixed addresses
\[8]. Modern homebrew written to bypass the Executive needs only the first
three. A free GROM needs 256 card pictures: a typeface and the documented
set of shapes, drawn from scratch. The project's own boot stub and
card pictures for Executive-independent homebrew (ticket I4) are in
`crates/top-intv/src/open_firmware.rs`; the replacement named above was not
read for them.

## 9. Models, regions, library

| Model | Difference | Mark |
| --- | --- | --- |
| Intellivision Master Component (1979) | baseline, hard-wired controllers | consensus \[4] |
| Sears Super Video Arcade | own Executive variant, detachable controllers | consensus |
| Tandyvision One, INTV System III / Super Pro | baseline electronics. Some late INTV units are reported to carry the larger memory of an unreleased educational model: out of scope | consensus; single for the late units |
| Intellivision II (1982) | Executive variant plus ROM at `$0400`, AY-3-8900-1, detachable controllers | consensus |
| PAL and SECAM models | 4 MHz crystal, 312 lines | consensus, details U-4305 |
| Licensed models in other markets (Japan, Brazil) | NTSC-timed, some with PAL-M colour encoding | single \[4], U-4305 |

Library: 124 original-era cartridges and one compilation between 1979 and
1990, including five that use the Intellivoice and six for the ECS
(consensus \[4]\[14]). A
large modern homebrew library exists, much of it on JLP or LTO Flash boards.

## 10. What TopEmu already has

| Need | Crate | State |
| --- | --- | --- |
| AY sound core | `top-ay` | has AY-3-8910, YM2149F and Sunsoft 5B variants. Needs an AY-3-8914 variant: register order, 6-bit level registers, port read/write hooks |
| Cartridge identification and containers | `top-cart` | reuse the `identify` feature; add the Intellivision formats |
| State and savestate derive | `top-state`, `top-state-derive` | reuse |
| Time base and domains | `top-time` | reuse; needs a domain id for the family (guardian-assigned) |
| Bus, arbitration, observation | `top-bus` | reuse the arbitration vocabulary for `BUSRQ`/`BUSAK` |
| Audio resampling | `top-audio` | reuse |
| Machine kernel, session, desktop | `top-core`, `top-session`, `top-host-api`, `top-ui` | reuse, per the newest family (`top-a8`, `top-machine-a8`) |

New: the CP1610 processor (`top-cp1610`), the STIC (`top-stic`), the SP0256
with its FIFO chip (`top-sp0256`), the board crate (`top-intv`) and the
machine crate (`top-machine-intv`). None of the existing processors is
related to the CP1600 family.

## 11. Test programs

| Suite | Licence | Use |
| --- | --- | --- |
| SDK-1600 example and test programs (assembler `as1600`, examples, STIC and MOB demonstrations) | GPL-2.0-or-later \[5] | run as black-box programs built from source; no code reuse |
| IntyBASIC sample programs | compiler licence permits distributing its output; samples under the author's terms \[12] | smoke programs that bypass most of the Executive |
| Mattel service test cartridge | commercial | by hash only, owner-supplied |
| Our own | MPL-2.0 | CP1610 instruction vectors derived from the manual; STIC window and bus-steal probes |

No processor-level single-step corpus exists (unknown; searched the sources
listed here). This is the largest verification gap.

## 12. Reference emulator candidates

Named from their documentation only.

| Emulator | Licence | Trusted for |
| --- | --- | --- |
| jzIntv (Joe Zbiciak) | GPL-2.0 (as packaged; to confirm from its README) | the community reference for the processor, STIC timing, Intellivoice, ECS, JLP; has a debugger. Proposed contract where hardware knowledge is missing |
| MAME `intv` driver | BSD-3-Clause / GPL-2.0-or-later per file | second opinion; SP0256 device |
| FreeIntv (libretro) | GPL-2.0-or-later \[13] | none beyond convenience; no ECS |
| Bliss | GPL-2.0 | historical |
| MiSTer Intellivision core | GPL | hardware-description view of STIC timing |

Only FreeIntv's licence was confirmed from documentation in this session.
The others are still to be confirmed, for the record. Anyone may read any of these projects, whatever
the licence; no code is copied or transliterated.

## 13. Open questions

| Unknown | Question |
| --- | --- |
| U-4300 | Exact cycle counts of the STIC frame sequence: the extra request, the first row request, the grant deadline, which row repeats, the horizontal delay |
| U-4301 | CP1610 behaviour the manual leaves open (two-position shift flags, `SDBD` before other instructions, `HLT`, `SIN`, `TCI`) |
| U-4302 | STIC read-back masks, bits 15:14, access outside the windows, floating-bus value |
| U-4303 | AY-3-8914 envelope attenuation settings, DAC curve, and differences among the 8914, 8914A and 8917 |
| U-4304 | SHA-1 identities of the six firmware images |
| U-4305 | PAL, SECAM and PAL-M model timing and palette |
| U-4306 | SP0256 filter arithmetic, PWM output stage and FIFO chip edge cases |
| U-4307 | Hand-controller contact behaviour under multiple presses |
| U-4308 | Intellivision II: the cartridge check, the AY-3-8900-1 differences |
| U-4309 | Power-on contents of RAM, GRAM and STIC registers |
| U-4310 | CP1610 |
| U-4311 | STIC background |
| U-4312 | STIC collisions |
| U-4313 | NTSC colour output |

None of these blocks the skeleton. Where knowledge is missing the reference
emulator's documented behaviour is the contract.

## References

1. General Instrument, *CP-1600 Microprocessor Users Manual* (1975):
   architecture, bus control signals, instruction set and timing tables.
2. General Instrument, *CP1610 16-Bit Microprocessor* data sheet, in the
   *GI Microelectronics Data Catalog* (1978–1982).
3. General Instrument, *AY-3-8900/AY-3-8900-1 Standard Television Interface
   Chip* data sheet, same catalog.
4. Intellivision Wiki, <http://wiki.intellivision.us/>: pages "Hardware",
   "Memory Map", "STIC", "PSG", "Hand Controller", "Executive ROM",
   "Intellivoice", "Entertainment Computer System", "Cartridge memory maps".
5. Joseph Zbiciak, SDK-1600 documentation (`doc/` prose files: STIC, programming
   notes, ROM format notes), <http://spatula-city.org/~im14u2c/intv/>.
6. General Instrument, *AY-3-8910/8912 Programmable Sound Generator Data
   Manual*: bus control table, register functions; the AY-3-8914 entry in
   the GI catalog.
7. Intellivision Wiki, "PSG" and "AY-3-8914" pages; community notes on the
   level register envelope bits.
8. *Your Friend the EXEC* (Mattel Electronics programmer's guide to the
   Executive, prose chapters), as archived on the Intellivision Wiki.
9. Intellivision Wiki, "Hand Controller" page: contact matrix and patterns.
10. General Instrument, *SP0256 Narrator Speech Processor* data sheet and
    *SP0256 Applications Manual*; SPB640 notes on the Intellivision Wiki.
11. LTO Flash and jzIntv user documentation (not source): descriptions of
    the `.cfg`, `.rom` and `.luigi` formats and of the JLP feature set.
12. IntyBASIC manual (Oscar Toledo G.), <https://nanochess.org/intybasic.html>.
13. libretro documentation, "FreeIntv" core page (user documentation: required
    firmware files and their checksums, licence),
    <https://docs.libretro.com/library/freeintv/>.
14. Wikipedia, "Intellivision" and "Standard Television Interface Chip"
    (model list, library counts, clock figures).
15. jzIntv release 2020-07-12, `src/stic/stic_timings.h` and
    `src/stic/stic.c`, and 1.0 beta 3, `src/cp1600/cp1600.c`, read for behaviour and constants,
    <http://spatula-city.org/~im14u2c/intv/>.
16. MAME, `src/mame/mattel/stic.{h,cpp}`, `src/mame/mattel/intv.cpp`,
    `src/mame/mattel/intv_m.cpp` and `src/devices/bus/intv/`, read for
    behaviour, constants and firmware hashes.
