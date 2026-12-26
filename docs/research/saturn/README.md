# Sega Saturn: hardware research

Status: phase 1 of the new-system run of 2026-12-23. Slug `saturn`. Unknown
range U-4800..U-4899. The plan that follows from this page is
[plan.md](plan.md).

## How to read this page

Provenance: this page was first written from memory of documentation-class
sources (manufacturer manuals, developer documentation, hardware write-ups).
Page numbers were added later with the documents open; a citation with a page
number has been checked against that page. One without a page number names the
document only, and ticket R-01 of the plan goes on replacing those. The module
headers of the chip crates carry the page-level citations for registers and
rules and win over this page where the two differ.

The confidence levels are:

- **doc**: stated by the manufacturer document named in the row, and a fact
  the author is confident of (register names, bit layouts, address ranges).
- **community**: from a public hardware write-up, single or multiple.
- **unknown**: no documentary answer known; an unknown file is planned.

## Sources

| Key | Document |
|---|---|
| \[OV] | Sega, *Saturn Overview Manual*, ST-103-R1-040194 (system block diagram, clocks) |
| \[SCU] | Sega, *SCU User's Manual*, ST-097-R5-072694 (buses, memory map, DMA, DSP), with *SCU Final Specifications: Precautions*, ST-210-110194 |
| \[V1] | Sega, *VDP1 User's Manual*, ST-013-R3-061694 |
| \[V2] | Sega, *VDP2 User's Manual*, ST-058-R2-060194 |
| \[SMPC] | Sega, *SMPC User's Manual*, ST-169-R1-072694 |
| \[SCSP] | Sega, *SCSP User's Manual*, ST-077-R2-052594 |
| \[CD] | Sega, *System Library User's Guide*, ST-162-062094, part 3, *CD Communication Interface User's Manual* (registers, status and functions; it prints no register address and no command code) |
| \[DISC] | Sega, *Disc Format Standards Specification Sheet*, ST-040-R4-051795 (system area, IP) |
| \[DUAL] | Sega, *Dual CPU User's Guide*, ST-202-R1-120994 (master / slave start, MINIT / SINIT, cache advice) |
| \[BOOT] | Sega, *Boot ROM System User's Manual* and *System Library User's Guide* (BIOS services, backup library) |
| \[TB] | Sega, Saturn *Technical Bulletins* (numbered notes on SCU DMA, VDP1 drawing limits, clock change) |
| \[H] | Hitachi, *SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0 (already reference 2 of `crates/top-sh7604`) |
| \[P] | Hitachi, *SH-1/SH-2 Programming Manual* |
| \[H1] | Hitachi, *SH7032 / SH7034 Hardware Manual* (the CD block's SH-1) |
| \[MC] | Motorola, *M68000 Family Programmer's Reference Manual* and *MC68EC000 Technical Summary* |
| \[CMD] | C. MacDonald, *Sega Saturn hardware notes* (`sattech.txt`) and companion notes on the SCU, VDP1 and SMPC |
| \[SAT] | J. Laird-Wah, public talk and write-ups on the Saturn CD block (the drive authentication, the SH-1 mask ROM dump, the YGR019 interface chip) |
| \[RB] | Red Book (IEC 60908) and Yellow Book (ISO/IEC 10149), CD-DA and CD-ROM sector formats |

## 1. Processors

| Part | Role | Clock | Bus | Confidence |
|---|---|---|---|---|
| Hitachi SH7604 (Sega marking HD6417095), two units | Master and slave main processors | The system clock, section 3 (26.8 or 28.6 MHz, selected at run time) | Both sit on the same CPU bus; one owns it at a time through the SH7604 bus request / grant pins. 32-bit data to work RAM high (SDRAM), 16-bit to the SCU side | doc \[OV]\[H] |
| Motorola MC68EC000 | Sound processor, inside the audio subsystem | 11.2896 MHz (256 x 44,100 Hz) | 16-bit, private bus: 512 KiB sound RAM and the SCSP registers | doc \[SCSP] |
| Hitachi SH7034 (SH-1) with internal mask ROM | CD block controller | 20 MHz | Private; talks to the main side through the YGR019 interface chip | doc \[OV] pp. 6, 12 for the clock; community \[SAT] for the rest |
| Hitachi 4-bit microcontroller (the SMPC, Sega 315-5744) | System manager: reset, power, peripherals, RTC | 4 MHz ceramic, 32.768 kHz for the RTC | Seen by the SH-2 as byte registers | doc \[SMPC] for the registers; the two clocks are a reading (header of `top-smpc`) |
| SCU DSP (inside the SCU) | Programmable fixed-point coprocessor | System clock / 2 (\[SCU] p. 2) | Private program and data RAM; a DMA path to the A-bus, B-bus and work RAM | doc \[SCU] |
| SCSP DSP (inside the YMF292-F) | Effect processor, 128 steps per sample | One pass per 44.1 kHz sample | Reads and writes sound RAM as delay memory | doc \[SCSP] |

The master SH-2 takes its interrupts from the SCU with **external vectors**
(the SCU puts the vector on the bus at acknowledge): the vectors 40h..4Dh do
not follow the SH7604 automatic rule `64 + level / 2` (doc \[SCU] interrupt
table). The slave receives only V-blank-in and H-blank-in on its level pins
(reading of the reference emulator, `crates/top-saturn/src/wiring.rs`). The two processors signal each other through the free-running
timer input capture pin: a write to the 0100_0000h window captures on the
slave, a write to 0180_0000h on the master (doc \[DUAL] p. 1).

## 2. Memory map (SH-2 view, 27 address bits, big-endian)

The upper three address bits select the SH7604 cache mode, as on the 32X
(`crates/top-sh7604/src/cache.rs`). Start and size of each device: doc
\[SCU] pp. 4 and 6. How far each one is mirrored is not in the figure (U-4801).

| Range | Device | Notes |
|---|---|---|
| 0000_0000–000F_FFFF | Boot ROM, 512 KiB, mirrored | |
| 0010_0000–0017_FFFF | SMPC registers, odd bytes, 80h window mirrored | |
| 0018_0000–001F_FFFF | Internal backup RAM, 32 KiB, odd bytes, battery kept | |
| 0020_0000–002F_FFFF | Work RAM low, 1 MiB | What follows up to 00FF_FFFF: U-4801 |
| 0100_0000–017F_FFFF | MINIT: write raises the slave's FRT input capture | \[DUAL] |
| 0180_0000–01FF_FFFF | SINIT: write raises the master's FRT input capture | \[DUAL] |
| 0200_0000–03FF_FFFF | A-bus CS0: cartridge | |
| 0400_0000–04FF_FFFF | A-bus CS1: cartridge; the identification byte is read at 04FF_FFFFh | |
| 0500_0000–057F_FFFF | A-bus dummy | |
| 0580_0000–058F_FFFF | A-bus CS2: CD block registers (at 0589_0000h) | |
| 05A0_0000–05AF_FFFF | B-bus: sound RAM (512 KiB) | |
| 05B0_0000–05BF_FFFF | B-bus: SCSP registers (0000h..0EE3h) | |
| 05C0_0000–05C7_FFFF | B-bus: VDP1 VRAM, 512 KiB | |
| 05C8_0000–05CF_FFFF | B-bus: VDP1 frame buffer (the draw buffer), 256 KiB | |
| 05D0_0000–05D7_FFFF | B-bus: VDP1 registers (00h..17h) | |
| 05E0_0000–05EF_FFFF | B-bus: VDP2 VRAM, 512 KiB | |
| 05F0_0000–05F7_FFFF | B-bus: VDP2 colour RAM, 4 KiB | |
| 05F8_0000–05FB_FFFF | B-bus: VDP2 registers (000h..11Fh) | |
| 05FE_0000–05FE_FFFF | SCU registers (00h..CFh) | |
| 0600_0000–07FF_FFFF | Work RAM high, 1 MiB SDRAM, mirrored | |

What an unmapped or write-only location returns, and the mirror sizes of each
B-bus window, are not in the manuals: unknown U-4801.

## 3. Clock tree

| Clock | Exact value | Derivation | Confidence |
|---|---|---|---|
| NTSC system clock, 352-dot mode | 315/11 MHz = 28.636363… MHz | 8 x colour subcarrier (2 x the 14.31818 MHz crystal) | doc \[SMPC] p. 3 for 28.6364 MHz; the rational follows from NTSC |
| NTSC system clock, 320-dot mode | 3843/143 MHz = 26.874125… MHz | The 352 clock x 61/65 (1708 clocks per line instead of 1820, same line rate) | doc \[SMPC] p. 3 for 26.8741 MHz; the rational is derived, U-4800 |
| PAL system clock, 352-dot mode | 28.4375 MHz | 1820 x 15,625 Hz | doc \[SMPC] p. 3; derivation U-4800 |
| PAL system clock, 320-dot mode | 26.6875 MHz | 1708 x 15,625 Hz | doc \[SMPC] p. 3; derivation U-4800 |
| Dot clock, normal modes | system clock / 4 | 427 dots per line (320 mode), 455 (352 mode) | doc \[V1] p. 49 for 1708 and 1820 clocks per line |
| Dot clock, high resolution | system clock / 2 | 854 or 910 dots per line | follows from the row above |
| SCU DSP | system clock / 2 | | doc \[SCU] p. 2 |
| SCSP master | 22.5792 MHz = 512 x 44,100 Hz | Own crystal | doc \[SCSP] p. 11 for the value |
| 68EC000 | 11.2896 MHz | SCSP master / 2 | doc \[SCSP] p. 11 |
| SMPC | 4 MHz; RTC 32,768 Hz | | reading (header of `top-smpc`) |
| CD block SH-1 | 20 MHz | The drive data rate is up to 2 x 75 sectors/s | doc \[OV] pp. 10, 12 |

After power-on the 320-dot clock is selected (doc \[SMPC] p. 3). The system
clock is produced by a PLL clock generator chip and is **switched
at run time** by the SMPC commands CKCHG352 and CKCHG320 (section 7). How the
PAL clocks relate to the PAL colour crystal (17.734475 MHz), and whether the
NTSC 320 ratio is exactly 61/65, is unknown U-4800.

The audio and CD clocks are independent crystals: the ratio between the
system clock domain and the audio domain is not a small rational and changes
when the clock mode changes.

## 4. Video

Two chips. VDP1 draws sprites and polygons into a frame buffer. VDP2
generates the scroll and rotation planes, reads the VDP1 display buffer as one
more layer, and does priority, colour calculation and output.

### 4.1 Raster timing

| Standard | Lines per field | Line length | Field rate | Confidence |
|---|---|---|---|---|
| NTSC, non-interlaced | 263 | 427 or 455 dots at system clock / 4 (1708 or 1820 clocks) | 15,734.26 / 263 = 59.83 Hz | doc \[V1] p. 49 for the lines and clocks |
| NTSC, interlaced | 262.5 | same | 59.94 Hz | derived |
| PAL, non-interlaced | 313 | same dot counts | 15,625 / 313 = 49.92 Hz | doc \[V1] p. 49 for the lines and clocks |
| PAL, interlaced | 312.5 | same | 50 Hz | derived |

Active area: 320 or 352 dots wide (640 or 704 in high resolution); 224 or 240
lines, and 256 on PAL only (doc \[V2] TVMD). Double-density interlace doubles
the vertical resolution. The "exclusive monitor" 31 kHz modes of TVMD are out
of scope at first. H-blank-in is raised at the end of the active dots and
V-blank-in at the end of the last active line; the exact dot of each flag and
of each SCU interrupt is unknown U-4802.

### 4.2 VDP1 (Sega 315-5883, Hitachi HD64440)

- 512 KiB VRAM for command tables, character patterns, colour lookup tables
  and Gouraud tables; two 256 KiB frame buffers, one drawn and one displayed
  (doc \[V1]).
- Frame buffer shapes: 512 x 256 at 16 bits, 1024 x 256 at 8 bits (high
  resolution), 512 x 512 at 8 bits (rotation), selected by TVMR (doc \[V1]).
- Commands are 32-byte tables chained by a link field with jump, call, return
  and skip modes: normal sprite, scaled sprite, distorted sprite, polygon,
  polyline, line, user clipping, system clipping, local coordinates
  (doc \[V1]).
- Distorted sprites and polygons are drawn by **forward mapping**: the chip
  walks lines between the two long edges and plots texels along each, so
  pixels can be written twice and holes are avoided by an anti-aliasing step.
  Half-transparency on doubly written pixels and the mesh pattern are
  therefore visible artefacts that software relies on (doc \[V1] for the
  principle; the exact edge-stepping rule is community: unknown U-4810).
- Colour modes: 16-colour bank, 16-colour lookup, 64 / 128 / 256-colour bank,
  32,768-colour RGB. Colour calculation: replace, shadow, half luminance,
  half transparency, Gouraud and the Gouraud combinations (doc \[V1]).
- Frame buffer change: automatic one-frame mode (erase and swap each field),
  or manual erase and manual change through FBCR and TVMR.VBE; the erase
  rectangle is set by EWLR / EWRR and runs in the display period or in
  V-blank (doc \[V1]; the exact lines are unknown U-4811).
- Drawing takes real time and can overrun the frame; the draw-end interrupt
  goes to the SCU. The cost per command and per pixel is not documented:
  unknown U-4812.

### 4.3 VDP2 (Sega 315-5690)

- 512 KiB VRAM split in up to four banks (A0, A1, B0, B1), 4 KiB colour RAM
  in three modes (1024 colours of 15 bits, 2048 of 15 bits, 1024 of 24 bits)
  (doc \[V2] RAMCTL).
- Normal scroll planes NBG0..NBG3 (cell or bitmap for NBG0 / NBG1, with zoom
  on NBG0 / NBG1, line scroll, vertical cell scroll, mosaic) and rotation
  planes RBG0 / RBG1 driven by two rotation parameter tables with optional
  per-line or per-dot coefficient tables (doc \[V2]).
- **VRAM access is scheduled by software**: the cycle pattern registers
  CYCA0..CYCB1 assign eight time slots per bank per dot group to pattern
  name, character, vertical-cell-scroll and CPU access. A plane whose slots
  are missing or too late is displayed wrong or shifted, and software relies
  on it (doc \[V2] for the rules; behaviour on illegal patterns is community:
  unknown U-4820).
- Two rectangular windows plus the sprite window, line windows; per-layer
  window logic (doc \[V2]).
- Priority (0..7 per layer, per-pixel special priority), colour calculation
  (ratio or additive, top by second, extended colour calculation with the
  third layer, gradation / blur), colour offset A / B, shadow, line colour
  screen, back screen (doc \[V2]).
- The VDP1 frame buffer is read as the sprite layer: SPCTL selects one of
  sixteen pixel formats that split each word into priority, colour
  calculation ratio, shadow bit and colour code, or passes RGB (doc \[V2]).
- HCNT / VCNT latches (external latch for the light gun), TVSTAT flags.

## 5. SCU (Sega 315-5688)

Sega part numbers in the headings of sections 4 to 7 are community-level
and are checked in R-01.

- **Interrupt controller.** Sources and vectors (doc \[SCU]): V-blank-in 40h
  level F, V-blank-out 41h level E, H-blank-in 42h level D, timer 0 43h level
  C, timer 1 44h level B, DSP end 45h level A, sound request 46h level 9,
  system manager 47h level 8, pad 48h level 8, level-2 DMA end 49h level 6,
  level-1 DMA end 4Ah level 6, level-0 DMA end 4Bh level 5, DMA illegal 4Ch
  level 3, sprite draw end 4Dh level 2, and sixteen external (A-bus)
  interrupts 50h..5Fh at levels 7, 4 and 1. Mask register IMS, status IST,
  A-bus acknowledge AIACK.
- **DMA.** Three levels (0 highest). Direct and indirect (table) modes, read
  and write address increments, start factors: V-blank-in, V-blank-out,
  H-blank-in, timer 0, timer 1, sound request, sprite draw end, or the enable
  bit. Level 0 moves up to 1 MiB, levels 1 and 2 up to 4 KiB per start
  (doc \[SCU]). The legal source / destination combinations, the write-add
  rule on each bus and what an illegal setup does are partly in \[SCU] and
  \[TB] and partly community: unknown U-4830. The CPU is held while a
  transfer owns the CPU bus; the exact stall is unknown U-4831.
- **Timers.** Timer 0 counts H-blank-in and compares with T0C; timer 1 counts
  down from T1S at the dot clock from H-blank-in, on every line or only on
  the timer-0 line (doc \[SCU]).
- **DSP.** 256 words of 32-bit program RAM, four pages of 64 words of data
  RAM, 48-bit accumulator and multiplier result, 8-bit program counter,
  12-bit loop counter, four 6-bit data pointers, a DMA instruction that moves
  between data RAM and the buses (doc \[SCU]). The instruction set (operation,
  load immediate, DMA, jump, loop, end) is fully tabulated in \[SCU]; the
  behaviour of the flags on each ALU operation and of a program-control write
  while running has documented errata in \[TB] and gaps: unknown U-4832.
- **A-bus and B-bus.** The SCU bridges the CPU bus to the A-bus (cartridge,
  CD block) and the B-bus (VDP1, VDP2, SCSP). A-bus timing is set through
  ASR0 / ASR1 / AREF (doc \[SCU]).

## 6. Audio: SCSP (Yamaha YMF292-F, Sega 315-5687)

- 32 slots, each PCM (8 or 16 bit, forward / reverse / alternating loops) or
  FM operator (any slot can phase-modulate through the sound stack), with
  envelope generator, LFO, total level, pan and effect send; 44.1 kHz output
  (doc \[SCSP]).
- DSP: 128-step microprogram, 64 coefficients, 32 memory addresses, 128
  temporaries, 16 mix inputs, 16 effect outputs, 2 external inputs (the CD
  audio); delay memory in sound RAM as ring buffer (doc \[SCSP]).
- Three timers, a MIDI port, DMA inside sound RAM, two interrupt systems (to
  the 68EC000 and, as "sound request", to the SCU) (doc \[SCSP]).
- The envelope and LFO tables, the FM stack rounding and the DSP's floating
  conversion are not fully given by \[SCSP]: unknowns U-4840..U-4843.
- CD audio enters the SCSP as the external input and is mixed there.

## 7. SMPC

Registers at odd byte addresses (doc \[SMPC]): IREG0..6 (01h..0Dh), COMREG
(1Fh), OREG0..31 (21h..5Fh), SR (61h), SF (63h), PDR1 / PDR2 (75h / 77h),
DDR1 / DDR2 (79h / 7Bh), IOSEL (7Dh), EXLE (7Fh).

Commands (doc \[SMPC]): MSHON 00h, SSHON 02h, SSHOFF 03h, SNDON 06h, SNDOFF
07h, CDON 08h, CDOFF 09h, SYSRES 0Dh, CKCHG352 0Eh, CKCHG320 0Fh, INTBACK
10h, SETTIME 16h, SETSMEM 17h, NMIREQ 18h, RESENAB 19h, RESDISA 1Ah.

- INTBACK returns the status block (RTC, cartridge code, area code, system
  flags, four bytes of battery-kept memory) and then the peripheral data in
  one or more 32-byte passes, each ending with the system manager interrupt;
  optimisation and "continue / break" are controlled through IREG0
  (doc \[SMPC]). Command durations are given only as ranges: unknown U-4850.
- The clock change commands stop the slave SH-2, reset VDP1, VDP2, SCU and
  SCSP state as listed in \[SMPC], switch the clock generator and raise NMI on
  the master when the clock is stable (doc \[SMPC]; the settling time is
  unknown U-4851).
- Area codes (doc \[SMPC]): 1 Japan, 2 Asia NTSC, 4 North America, 5 Central /
  South America NTSC, 6 Korea, A Asia PAL, C Europe PAL, D Central / South
  America PAL.
- Peripheral ports: two 7-bit ports, either under SMPC control (the
  peripheral protocol) or driven directly through PDR / DDR (used by the
  light gun and by software that reads the pad by hand).

## 8. CD block

- A double-speed CD drive, its own drive microcontroller, the SH-1 with mask
  ROM firmware, the YGR019 interface chip and 512 KiB class buffer RAM
  (community \[SAT]).
- Host interface (doc \[CD]): a data transfer register, HIRQ and its mask,
  and four 16-bit command / response registers CR1..CR4. A command is written
  to CR1..CR4, the block answers in the same registers and raises HIRQ bits
  (CMOK, DRDY, CSCT, BFUL, PEND, DCHG, ESEL, EHST, ECPY, EFLS, SCDQ, MPED…).
  A periodic status report arrives without a command.
- Functions (doc \[CD]): drive control (init, open, play by frame address or
  track, seek, scan), subcode Q and R–W read, the **selector**: 24 filters
  (by file number, channel, submode, coding information, frame address range)
  that route sectors into 24 buffer partitions out of a pool of 200 sectors,
  sector length settings (2048, 2336, 2340, 2352), data retrieval and
  deletion, a file system layer (change directory, read directory, get file
  info, read file) and the authentication commands. MPEG commands exist only
  with the Video CD card.
- **Copy protection** (community \[SAT]): a wobbled security ring near the
  disc edge that a recorder cannot write; the firmware checks it during
  authentication and reports the disc type. The boot ROM also checks the
  system area (the first sectors hold the "SEGA SEGASATURN " header, maker
  and product codes, area symbols, peripheral list and the initial program)
  and compares a security code block with its own copy (doc \[DISC]\[BOOT]).
- Nobody outside Sega documented the SH-1 firmware in full; the mask ROM has
  been dumped (community \[SAT]). Timing of seeks, of the periodic report and
  of buffer filling comes only from behaviour: unknowns U-4860..U-4863.

## 9. Cartridge slot

One slot on the A-bus (CS0, CS1, and interrupts). The boot ROM identifies the
cartridge by one byte (community \[CMD]; the boot ROM manual does not mention
it):

| Part | Identification | Mapping | Confidence |
|---|---|---|---|
| Backup RAM cartridge, 512 KiB / 1 / 2 / 4 MiB | 21h / 22h / 23h / 24h | CS1, odd bytes | community |
| Extended RAM cartridge, 1 MiB | 5Ah | Two 512 KiB blocks in CS0 (at 0240_0000h and 0260_0000h) | community |
| Extended RAM cartridge, 4 MiB | 5Ch | 0240_0000h..027F_FFFFh in CS0 | community |
| ROM cartridge (two fighting titles) | per title | CS0 from 0200_0000h | community |
| Modem cartridges (Japan and North America) | per part | Out of scope at first | community |

The Video CD (MPEG) card uses a separate internal connector and the CD block
MPEG commands: out of scope at first; `top-mpeg1` exists for later.

## 10. Controllers and peripherals

SMPC peripheral identification (doc \[SMPC] pp. 61 and 62): the port status
byte gives the multitap identifier and the count of connectors, then each
peripheral reports a byte with its type in the high and its data size in the
low half, and its data. The types are 0h for digital devices with 2 data
bytes, 1h for analog devices with 5, 2h for pointing devices with 3 and 3h for
keyboards with 4 (pp. 76 to 78).

| Peripheral | Data | Support order |
|---|---|---|
| Digital control pad | 2 bytes, 13 switches | 1 |
| 3D control pad (analogue stick and two analogue triggers, with a digital switch) | 2 + 4 bytes | 2 |
| Multitap, 6 ports (two give 12 players) | nested reports | 3 |
| Shuttle mouse | 3 bytes, relative | 4 |
| Racing wheel | 2 + 1 bytes | 5 |
| Mission stick (and the dual configuration) | 2 + 3 bytes (2 + 6) | 6 |
| Twin stick | digital, pad-compatible layout | 6 |
| Light gun | direct port mode plus the VDP2 H / V counter latch | 7 |
| Keyboard | make / break codes | later |
| Mega Drive 3- and 6-button pads through the same connector protocol | 1 or 2 bytes | free with the pad |
| Floppy drive, printer, link cable, modem keyboard | | out of scope |

## 11. Firmware

- The boot ROM (512 KiB) is **required**. It holds the start-up animation,
  the CD player and backup manager shell, the disc check and a small set of
  services that games call through vectors in work RAM (doc \[BOOT]).
- A free replacement boot ROM is not known to exist. Some emulators offer a
  high-level boot that skips the ROM; that is not hardware and stays out of
  the Exact profile (community).
- The CD block mask ROM is a second firmware; it is needed only if the block
  is emulated at low level (section 8, decision D7 of the plan).

### Boot ROM manifest (R-02)

Measured on 2026-12-26 from the owner's Saturn firmware pool. The nine
loose 512 KiB files contain eight distinct images. Hashing the eight archive
members individually gave the same set. The two 2 MiB files are outside the
boot ROM size. Each SHA-1 covers the entire image in file order.

| Firmware group | Version | Bytes | SHA-1 |
|---|---|---:|---|
| Japan | 1.00 | 524288 | `2b8cb4f87580683eb4d760e4ed210813d667f0a2` |
| Japan | 1.003 | 524288 | `7b23b53d62de0f29a23e423d0fe751dfb469c2fa` |
| Japan | 1.01 | 524288 | `df94c5b4d47eb3cc404d88b33a8fda237eaf4720` |
| Overseas | 1.00a | 524288 | `3bb41feb82838ab9a35601ac666de5aacfd17a58` |
| Overseas | 1.01a | 524288 | `faa8ea183a6d7bbe5d4e03bb1332519800d3fbc3` |
| V-Saturn | 1.01 | 524288 | `4154e11959f3d5639b11d7902b3a393a99fb5776` |
| Hi-Saturn | 1.01 | 524288 | `49d8493008fa715ca0c94d99817a5439d6f2c796` |
| Hi-Saturn | 1.02 | 524288 | `8a22710e09ce75f39625894366cafe503ed1942d` |

Version labels and manufacturers agree with the digest records in
[MAME, sat_console.cpp:988–1045](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/sega/sat_console.cpp#L988-L1045)
(community). For Victor, the image identified there has version 1.01 at
offset `0x804`. The two overseas revisions share the same short version at
that offset, so a version string alone cannot identify an image.

For Sega boards the firmware selection rule follows Mednafen 1.32.1,
`src/ss/ss.cpp:1431–1461,1476–1479` (single source, plan D1). Japan and
Asia NTSC use Japan. All other jumper settings, including Korea, use
Overseas. The five Sega images also match its SHA-256 records.
[Ymir, ipl_db.cpp:9–18](https://github.com/StrikerX3/Ymir/blob/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core/src/ymir/db/ipl_db.cpp#L9-L18)
classifies 1.003 as a development revision. We keep it in the Japanese group
as Mednafen does. Ymir lists a distinct Korean 1.02a. Selecting a Samsung
console requires that separate group, for which the owner has supplied no
image. Changing the area jumpers of a Sega board to Korea is a separate choice.
Victor and Hitachi use Japan's area and timing with their own firmware.

## 12. Models, regions, library

- Japan HST-3200 / 3210 / 3220, North America MK-80000 / 80000A, Europe
  MK-80200 family; licensee models by Victor (V-Saturn) and Hitachi
  (Hi-Saturn, including a navigation unit) and a Korean model; board
  revisions VA0 to VA15 progressively merge chips without changing the
  programming model (community). The arcade board built from the same chips
  is not a console and is out of scope (owner decision: consoles only).
- Region is the SMPC area code (jumpers) plus the 50 / 60 Hz setting; the
  boot ROM refuses discs whose area symbols do not include the console's.
- Library: about a thousand titles, most of them Japan only (community, an
  order of magnitude only). Titles needing special hardware: the 1 MiB and
  4 MiB RAM cartridges (a few dozen, mostly 2D fighting games), the two ROM
  cartridge titles, the Video CD card (a handful), the modem (a handful per
  region), the light gun, the analogue devices and the multitap.

## 13. What TopEmu already has

| Crate | Use for the Saturn | Gap found by reading the crate |
|---|---|---|
| `top-sh7604` | Both main processors, unchanged instruction core, cache, DMAC, FRT, WDT, DIVU, SCI, UBC, standby | See the list below |
| `top-sh2-reference`, `top-sh2-lockstep` | The stage-level reference and the lockstep harness stay the proof for the fold | None |
| `top-m68000` | The sound processor (a 68EC000 is a 68000 with a narrower address bus option) | Check the address mask and the absence of E / VPA peripherals |
| `top-disc` | Disc images, sector and subcode access | Needs the 2x drive timing and the selector on top (new, in `top-saturn`) |
| `top-cart` | The pluggable cartridge model (ADR-0041 pattern) | A Saturn A-bus part family is new |
| `top-mpeg1` | Later, the Video CD card | Out of scope at first |
| `top-bus`, `top-time`, `top-state`, `top-state-derive`, `top-audio` | Bus cycles, time domains, savestates, audio output | Kernel gaps in the plan |
| `top-cheats`, `top-achievements`, `top-host-api`, `top-probe` | Cheats, achievements, debugger | Family debugger extension is new |

What the Saturn needs from `top-sh7604` that the 32X did not exercise:

1. **The clock is a compile-time constant.** Every module multiplies by
   `top_time::SH2_TICKS` (7 ticks per clock in the Mega Drive timebase). The
   Saturn has two clock rates per video standard, switched at run time, and a
   different timebase. The crate needs the clock period as a property of the
   time domain it is given, not a global constant. This is the largest item
   and it touches the Play engine being tuned today: it must be done as an
   additive parameter with the 32X value as the default, not as a fork.
2. **External interrupt vectors are present but unproven.** `Config` has
   `external_vectors` and the peripheral model has the ICR bit; on the 32X
   the question was left open (U-0031). The Saturn master depends on it for
   every SCU interrupt.
3. **Master / slave identity.** The boot ROM runs on both processors and
   must tell them apart; the documented way is the BCR1 bit that mirrors the
   mode pin (\[H] §7). The crate stores BCR1 but has no board-supplied pin
   level for that bit: to add.
4. **Bus arbitration between the two processors.** On the 32X each SH-2 has
   its own port on the ASIC. On the Saturn they share one bus and one of them
   waits (bus request / grant, \[H] §7.10 class). The crate's `Bus` contract
   and `dma_retains_bus` cover ownership by its own DMAC; a peer owning the
   bus, and the SCU DMA owning it, must stall cycles from outside. The cost
   of a hand-over is unknown U-4803.
5. **Slave start and stop.** SSHON / SSHOFF hold and release the slave's
   reset; the clock change adds standby-like stops. `external_reset_pending`
   and the reset inputs exist; what state survives is \[H] table 4.5 and is
   implemented for the 32X VRES path.
6. **Cache behaviour that software depends on.** Software uses cache-through
   addressing for memory shared between the processors, the data array as
   4 KiB of fast RAM, purges by the CCR bit and by associative purge, and in
   a few cases runs stale lines by accident. The crate implements all of it;
   only the timing of a miss on Saturn SDRAM and on the 16-bit SCU side
   differs from the 32X table and comes from the Saturn bus (unknown U-4804).
7. **FRT input capture as an inter-processor signal.** `frt_capture` exists.
8. **DMAC request pins.** Whether DREQ0 / DREQ1 are wired on the Saturn board
   (unknown U-4805); software mostly uses auto-request.
9. **SCI.** Whether the two serial ports are cross-connected as on the 32X
   (unknown U-4806).

## 14. Test programs

| Suite | Licence | Covers | Confidence |
|---|---|---|---|
| Yabause unit test (`yabauseut`) | GPL-2.0 | SCU interrupts, timers, DMA and DSP; SMPC commands; VDP1 and VDP2 registers; SCSP timers; CD block commands | community |
| The hardware test programs published with the Saturn FPGA core work (SCU, VDP1 drawing, SCSP) | to verify | Chip-level behaviour measured on consoles | community, licence unverified |
| Test programs published by the author of the most accurate software emulator (CD block, SCSP, 68000, VDP2 timing) | to verify | Timing-sensitive behaviour, with console results | community, licence unverified |
| 240p Test Suite, Saturn port | GPL-2.0-or-later | Video output, resolutions, interlace, audio sync | community |
| SH-4 single-step vectors filtered to the SH-2 subset | already used by `top-sh7604` | Instruction results | project |
| 68000 single-step vectors | already used by `top-m68000` | Instruction results | project |
| Open development kits (libyaul, MIT; Jo Engine, MIT; SGL-free samples) | per kit | Smoke programs that we can build and whose source we can read | community |

No public single-step set exists for the SCU DSP or the SCSP DSP; the plan
includes writing them from the manuals.

## 15. Reference emulator candidates

Named from their documentation only.

| Emulator | Licence | Trusted for |
|---|---|---|
| Mednafen (Saturn module) | GPL-2.0-or-later | The accuracy baseline of the last decade: software-exact VDP1 / VDP2, SCSP, CD block command model with timing; proposed **contract reference** |
| Ymir | GPL-3.0 | Recent, accuracy-first, optional SH-2 cache emulation, low-level CD block option; proposed **second reference** and divergence arbiter |
| Saturn FPGA core (MiSTer) | GPL-3.0 | Cycle-level chip behaviour measured against consoles; timing evidence |
| Kronos / Yabause family | GPL-2.0-or-later | Wide compatibility notes, the unit test suite |
| MAME | BSD-3-Clause / GPL-2.0-or-later | Component drivers, the arcade sibling, low-level CD block work |
| SSF, Nova | closed | Compatibility lists only |

This run only names them. Any of them may be read later to learn how the
hardware behaves, by the same person who implements it; code is never copied
([knowledge policy](../../process/CLEAN-ROOM.md)).

## 16. SH-2 and video synchronisation: what is documented

- \[SCU] gives the interrupt sources and their priority but not the dot at
  which each is raised (U-4802).
- \[V2] gives the scan timing figures, the TVSTAT flags and the rule that
  register writes are latched per line for some registers and per field for
  others; which is which is only partly stated (unknown U-4821).
- \[V1] gives the frame buffer change and erase rules per field and the
  plot trigger modes, not the drawing speed (U-4812).
- \[H] gives bus cycle lengths; \[OV] and \[TB] give the wait settings the
  boot ROM programs; the per-device access cost on the B-bus is partly
  documented (U-4804).
- \[DUAL] gives the inter-processor signalling and warns about cache
  coherence; software that polls shared memory in tight loops makes the
  relative speed of the two processors observable.
- Known sensitive areas reported by emulator documentation and compatibility
  notes: SCU DMA duration against V-blank work, the SCU timers against line
  effects, the moment VDP1 finishes drawing against a manual frame buffer
  change, CD block report timing against streaming code, SCSP timers against
  sound drivers, and the SH-2 cache in a few titles.

## 17. Open questions

Planned unknown files (range U-4800..U-4899); only those that the skeleton
PRs touch are filed in this run.

| Number | Question |
|---|---|
| U-4800 | Exact rationals of the four system clocks and the PLL arrangement |
| U-4801 | Unmapped reads, write-only reads and mirror extents on the A-bus and B-bus |
| U-4802 | The dot and line of each blanking flag and SCU interrupt |
| U-4803 | Cost of a CPU bus hand-over between the SH-2s and to the SCU |
| U-4804 | Per-device access time on the Saturn bus, including a cache line fill |
| U-4805 | SH-2 DMAC request pin wiring |
| U-4806 | SH-2 serial port wiring |
| U-4810 | VDP1 edge stepping and anti-aliasing rule for forward-mapped shapes |
| U-4811 | VDP1 erase and change timing by line |
| U-4812 | VDP1 drawing cost per command and per pixel |
| U-4820 | VDP2 behaviour on illegal or late VRAM cycle patterns |
| U-4821 | Which VDP2 registers latch per line, per field or at once |
| U-4830 | SCU DMA legal combinations and the result of illegal ones |
| U-4831 | SCU DMA duration and CPU stall |
| U-4832 | SCU DSP flag rules, errata and control-port writes while running |
| U-4840..U-4843 | SCSP envelope tables, LFO tables, FM rounding, DSP number format |
| U-4844 | Waits of the sound processor and its unmapped addresses |
| U-4850, U-4851 | SMPC command durations; clock change settling |
| U-4853 | SMPC clock: dates that do not exist, years after 2099 |
| U-4860..U-4863 | CD block seek time, report period, buffer fill timing, authentication result details |
