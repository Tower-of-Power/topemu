# Sega Saturn: hardware research

The [Saturn plan](plan.md) uses the slug `saturn` and reserves U-4800..U-4899.
The chip module headers carry the detailed register rules.

## How to read this page

The [confidence levels](../../process/CLEAN-ROOM.md#confidence-levels)
distinguish manufacturer statements (**official**), measurements on hardware
(**hw-measured**), agreement between independent implementations
(**consensus**), a single implementation or account (**single-source**)
and unsettled behaviour (**unknown**, with a U-number). **Derived** marks
calculations from cited values. **Model** identifies a TopEmu design choice.

Pages use printed numbering unless marked **PDF**. The Japanese SMPC
manual uses named sections on a single HTML page.

## Sources

| Key | Document |
|---|---|
| \[OV] | Sega, [Saturn Overview Manual](https://antime.kapsi.fi/sega/files/ST-103-R1-040194.pdf), ST-103-R1-040194 |
| \[PAL] | Sega, [Service Manual, Sega Saturn (PAL)](https://www.gamesx.com/wiki/lib/exe/fetch.php?media=schematics:sega_service_manual_-_sega_saturn_pal_-_no._013-1_june_1995.pdf), no. 013-1, June 1995. Some scans span two printed pages. |
| \[SCU] | Sega, [SCU User's Manual](https://antime.kapsi.fi/sega/files/ST-097-R5-072694.pdf), ST-097-R5-072694 |
| \[FIX] | Sega, [SCU Final Specifications: Precautions](https://antime.kapsi.fi/sega/files/ST-210-110194.pdf), ST-210-110194 |
| \[V1] | Sega, [VDP1 User's Manual](https://antime.kapsi.fi/sega/files/ST-013-R3-061694.pdf), ST-013-R3-061694 |
| \[V2] | Sega, [VDP2 User's Manual](https://antime.kapsi.fi/sega/files/ST-058-R2-060194.pdf), ST-058-R2-060194 |
| \[SMPC] | Sega, [SMPC User's Manual](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), ST-169-R1-072694 |
| \[JP] | Sega, [Japanese SMPC manual, §3.3](https://www.infochunk.com/saturn/segahtml/hard/smpc/hon/p03_30.htm), device formats including later controllers |
| \[SCSP] | Sega, [Saturn SCSP User's Manual](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf), ST-077-R2-052594 |
| \[ASM] | Sega, [dAsms User's Manual](https://antime.kapsi.fi/sega/files/ST-228-R1-030596.pdf), ST-228-R1-030596 |
| \[CD] | Sega, [System Library User's Guide](https://antime.kapsi.fi/sega/files/ST-162-062094.pdf), ST-162-062094, part 3, *CD Communication Interface User's Manual* |
| \[LIB] | Sega, [Saturn System Library User's Guide](https://antime.kapsi.fi/sega/files/ST-162-R1-092994.pdf), ST-162-R1-092994, *System Program User's Manual* |
| \[DISC] | Sega, [Disc Format Standards Specification Sheet](https://antime.kapsi.fi/sega/files/ST-040-R4-051795.pdf), ST-040-R4-051795 |
| \[DUAL] | Sega, [Sega Saturn Dual CPU User's Guide](https://antime.kapsi.fi/sega/files/ST-202-R1-120994.pdf), ST-202-R1-120994 |
| \[BOOT] | Sega, [Boot ROM User's Manual](https://antime.kapsi.fi/sega/files/ST-079B-R3-011895.pdf), ST-079B-R3-011895 |
| \[TB] | Sega, [Saturn Technical Bulletins](https://antime.kapsi.fi/sega/files/Sattechs.pdf), numbered bulletins with PDF pages in the combined file |
| \[H] | Hitachi, [SH7604 Hardware Manual](https://antime.kapsi.fi/sega/files/sh7604.pdf), ADE-602-085C rev. 4.0 |
| \[P] | Hitachi, [SH-1/SH-2 Programming Manual](https://antime.kapsi.fi/sega/files/h12p0.pdf), September 1996 |
| \[H1] | Renesas, [SH7032, SH7034 Hardware Manual](https://www.renesas.com/en/document/mah/sh7032-sh7034-hardware-manual), REJ09B0272-0700 rev. 7.00 |
| \[MC] | Motorola, [M68000 Family Programmer's Reference Manual](https://antime.kapsi.fi/sega/files/M68000PRM.pdf), 1992, and [M68000 Microprocessors User's Manual](https://www.nxp.com/docs/en/reference-manual/MC68000UM.pdf), 9th edition |
| \[SAT] | [Sega Saturn CD – Cracked after 20 years](https://www.youtube.com/watch?v=jOyfZex7B3E), community interview with James Laird-Wah |

## 1. Processors

| Part | Role and clock | Official evidence |
|---|---|---|
| Two Hitachi SH-2s | Master and slave share the switchable system clock and external bus. TopEmu models both as SH7604. | \[OV] pp. 6, 12, \[SMPC] p. 3, \[DUAL] p. 1. For the instruction sets see \[P] pp. 14–15. |
| Motorola MC68EC000 | Sound CPU at 11.2896 MHz, with access to 512 KiB sound RAM and SCSP registers | \[SCSP] pp. 2–4, 11, \[PAL] pp. 17–18, 55 |
| SH-1 | CD block controller at 20 MHz | \[OV] pp. 10, 12, \[PAL] pp. 63–64 |
| SMPC | Reset, clock selection, peripheral ports and battery-backed clock. X3 is 4 MHz and X4 is 32.768 kHz. | \[SMPC] pp. 2–3, \[PAL] pp. 11, 21, 43 |
| SCU DSP | Half the main CPU frequency, with private program and data RAM and a DMA path to external memory | \[SCU] pp. 2, 77–79, 87–88 |
| SCSP DSP | 128 steps per 44.1 kHz sample, with a ring buffer in sound RAM | \[SCSP] pp. 11, 103, 107 |

### Board part numbers

\[PAL] p. 3 identifies the console as MK-80200-50. The electrical list
on p. 72 calls the main board VA0 USA and includes the PAL IPL ROM.
These **official** part numbers apply to the listed assemblies. Some
positions have several service options.

| Position | Function | Part or marking | \[PAL] page |
|---|---|---|---|
| IC1, IC2 | Master and slave SH-2 | HD6417095F28 (315-0922A) or HD6417095SF28 (315-0998) | 13, 32, 72 |
| IC5 | SCU | 315-5688 | 37, 72 |
| IC9 | SMPC | 315-5744 | 43, 72 |
| IC10 | VDP1 / VDP1 S | 315-5689 / 315-5883 | 44, 72 |
| IC14 | VDP2 / VDP2 S | 315-5690 or 315-5690-02 / 315-5890 | 48, 72 |
| IC17 | Yamaha SCSP | 315-5687 | 52, 72 |
| IC18 | Sound CPU | MC68EC000FN12 (315-0941) | 55, 72 |
| IC20 | PLL | 315-5746 | 56, 72 |
| IC101 | SH-1 / SH-1 A | HD6437097 on the schematic, 315-5785 / 315-5785A in the list | 26, 63, 76 |
| IC103 | CD interface (OCU) | YGR019A (315-5873) | 66, 76 |

The parts list does not establish HD64440 as a VDP1 alias, YMF292-F
as an SCSP alias or the SMPC core type. The SH7034 mask-ROM identification
is **single-source** (\[SAT]). \[H1] pp. 5–7 distinguish the SH7034 family's
ROM options but do not list HD6437097.

The C-bus carries 32 data bits to high work RAM and the SCU. The SCU's
A- and B-bus interfaces each have 16 data lines (\[PAL] pp. 11–14, 38–40).
When both CPUs request external access one waits (\[DUAL] p. 1,
\[H] pp. 201–206). For the two directions of FRT input capture see §2.

The master uses **external vectors**. The SCU supplies vectors 40h–4Dh
and 50h–5Fh (\[SCU] p. 27, \[LIB] p. 1). The SH7604 reads the vector on
D7–D0 during acknowledge (\[H] pp. 83, 96, \[PAL] p. 40, pin 194).
In automatic mode the vector is decimal `64 + floor(level / 2)` (\[H] p. 83).
The slave receives H-blank-in at level 2 (41h) and V-blank-in at level 6
(43h) according to \[LIB] p. 1. See the [timing model](timing.md#blanking-and-interrupts)
for when the levels change.

## 2. Memory map (SH-2 view, 27 address bits, big-endian)

The table gives inclusive physical extents from \[SCU] pp. 4, 6, with the
device manuals below resolving subdivisions. Add `2000_0000h` for the
cache-through alias. A31–A29 select the access mode (\[H] pp. 135–136,
151, 216). The wider decode windows in [the board model](../../../crates/top-saturn/src/map.rs)
include assumed mirrors. U-4801 covers those aliases and undriven reads.

| Range | Device | Evidence or qualification |
|---|---|---|
| 0000_0000–0007_FFFF | Boot ROM | 512 KiB, \[OV] p. 6 |
| 0010_0000–0010_007F | SMPC | Odd bytes, \[SMPC] pp. 5–7 |
| 0018_0000–0018_FFFF | Internal backup RAM | 64 KiB address range, 32 KiB chip. IC8 uses ECD0–7, the odd byte lane (\[PAL] pp. 11, 20). |
| 0020_0000–002F_FFFF | Work RAM low | 1 MiB |
| 0100_0000–0100_0003 | MINIT | Write 16 bits at 2100_0000h to signal the slave, \[DUAL] pp. 1, 4 |
| 0180_0000–0180_0003 | SINIT | Write 16 bits at 2180_0000h to signal the master, \[DUAL] pp. 1, 5 |
| 0200_0000–03FF_FFFF | A-bus CS0 | Cartridge, §9 |
| 0400_0000–04FF_FFFF | A-bus CS1 | Cartridge ID at 04FF_FFFFh, §9 |
| 0500_0000–057F_FFFF | A-bus dummy | \[SCU] p. 62 |
| 0580_0000–058F_FFFF | A-bus CS2 | CD block, see §8 for the register base |
| 05A0_0000–05A7_FFFF | Sound RAM | 512 KiB fitted, \[SCSP] pp. 2–4 |
| 05B0_0000–05B0_0EE3 | SCSP registers | Sound CPU offsets 100000h–100EE3h, \[SCSP] pp. 4, 24 |
| 05C0_0000–05C7_FFFF | VDP1 VRAM | \[V1] p. 18 |
| 05C8_0000–05CB_FFFF | VDP1 draw buffer | Only one of the two buffers is accessible, \[V1] pp. 18–20 |
| 05D0_0000–05D0_0017 | VDP1 registers | \[V1] pp. 23, 34 |
| 05E0_0000–05E7_FFFF | VDP2 VRAM | 512 KiB fitted, \[PAL] p. 12 |
| 05F0_0000–05F0_0FFF | VDP2 colour RAM | 4 KiB, \[V2] p. 3 |
| 05F8_0000–05F8_011F | VDP2 registers | \[SCU] p. 4, \[V2] pp. 3–4 |
| 05FE_0000–05FE_00CF | SCU register block | Includes gaps, \[SCU] p. 7 |
| 0600_0000–060F_FFFF | Work RAM high | 1 MiB SDRAM, \[PAL] pp. 11, 13–14 |

The VDP1 span from 05C0_0000h up to 05CC_0000h is **768 KiB** by
subtraction. The 192 Kbyte label in \[SCU] pp. 4, 6 conflicts with those
endpoints and with \[V1] p. 18. The latter splits it into 512 + 256 KiB.

## 3. Clock tree

\[SMPC] p. 3, table 1.1 gives the four PLL rates and selects 320 mode at
power-on. \[V1] p. 134 agrees for 352 but prints 26.8426 MHz (NTSC) and
26.6564 MHz (PAL) for 320. The [timing model](timing.md#system-clocks)
uses the SMPC rates and holds line duration constant, so the 320 clock
is 1708/1820 = 61/65 of the 352 clock. The exact PLL ratios remain U-4800.

| System clock | Official \[SMPC] p. 3 | Model, MHz |
|---|---:|---:|
| NTSC, 352 dots | 28.6364 MHz | 315/11 |
| NTSC, 320 dots | 26.8741 MHz | 3843/143 |
| PAL, 352 dots | 28.4375 MHz | 28.4375 |
| PAL, 320 dots | 26.6875 MHz | 26.6875 |

The SCU DSP follows the system clock at half rate (\[SCU] p. 2). The SCSP
runs at 22.5792 MHz, or 512 clocks per sample, and the sound CPU at half
that frequency (\[SCSP] p. 11). The model keeps audio and CD rates fixed
across a clock change. Separate rates do not establish separate crystals.
\[PAL] p. 11 shows SCSPCLK among the outputs of IC20.

## 4. Video

VDP1 draws into one frame buffer while VDP2 reads the other as a sprite
layer. VDP2 combines that layer with the scroll screens and produces the
display (\[V1] pp. 2, 18–20, \[V2] pp. 2, 5–9, 200).

### 4.1 Raster timing

\[V1] p. 49, table 4.4 gives 1708 and 1820 raster units and 263 and 313
lines. The [timing model](timing.md#blanking-and-interrupts) counts four
system clocks per normal dot (427 or 455 per line) and two per high-resolution
pixel (854 or 910). The rates below are **derived** from §3. Interlaced
line counts average two alternating fields.

| Standard | Lines per field | Lines/s | Fields/s |
|---|---:|---:|---:|
| NTSC, non-interlaced | 263 | 15,734.27 | 59.83 |
| NTSC, interlaced | 262.5 | 15,734.27 | 59.94 |
| PAL, non-interlaced | 313 | 15,625 | 49.92 |
| PAL, interlaced | 312.5 | 15,625 | 50 |

TVMD selects 320 or 352 active dots (640 or 704 in high resolution)
and 224 or 240 lines, with 256 also available on PAL. Double-density
interlace doubles vertical resolution (\[V2] pp. 16–18). The plan defers
exclusive monitor modes. \[SCU] pp. 29–30 relate blanking requests to
the end of a line or display. The relative positions of interrupts and
status changes remain U-4802.

### 4.2 VDP1

- The 512 KiB VRAM holds commands, patterns, colour lookup tables and
  Gouraud tables. Each 256 KiB frame buffer can hold 512 × 256 pixels at
  16 bits, 1024 × 256 at 8 bits for high resolution or 512 × 512 at 8 bits
  for rotation (\[V1] pp. 18–21, 24–26, 36–37).
- A command occupies 30 bytes with two padding bytes at a 32-byte stride.
  CMDCTRL selects normal, scaled or distorted sprite, polygon, polyline,
  line, user or system clipping, local coordinates or draw end. Its jump
  field controls sequential execution, jump, call, return and skipping.
  CMDLINK supplies the target (\[V1] pp. 66, 70–72, 78). Only one call level
  is specified. See U-4814 for nested calls and U-4813 for the conflicting
  clipping rules on p. 84.
- Drawing distorted sprites and polygons by lines can leave holes. Filling
  them can write pixels twice, changing half-transparency results (\[V1]
  pp. 8–10). Mesh is a separate draw option (p. 85). The exact
  [forward mapping steps](vdp1.md#u-4810-ordered-pixel-visits) remain U-4810.
- Colour modes cover banks of 16, 64, 128 or 256 colours, a 16-colour
  lookup table and 32,768-colour RGB. Calculations include replacement,
  shadow, half luminance, half transparency and Gouraud shading alone or
  in combination (\[V1] pp. 89–96).
- FBCR and TVMR.VBE control automatic one-cycle exchange, manual erase
  and manual exchange. EWLR and EWRR bound the erase rectangle. Erase
  during display and erase during vertical blank have different limits
  (\[V1] pp. 36–42, 46–50, U-4811).
- PTMR controls drawing start. Drawing can overrun a field, and the SCU
  receives the draw-end interrupt (\[V1] pp. 45, 51–56, \[SCU] p. 27).
  See [draw budget and completion](vdp1.md#u-4812-draw-budget-and-completion)
  for U-4812.

### 4.3 VDP2

- The 512 KiB VRAM can be divided into A0, A1, B0 and B1. RAMCTL selects
  how the 4 KiB colour RAM stores 1024 or 2048 15-bit colours or 1024
  24-bit colours (\[PAL] p. 12, \[V2] pp. 29–30, 43–46).
- NBG0–NBG3 support cell maps and mosaic. NBG0 and NBG1 also support
  bitmaps, zoom, line scroll and vertical cell scroll. Rotation uses two
  parameter tables with optional coefficients per line or dot. Displaying
  both RBG0 and RBG1 excludes the normal planes (\[V2] pp. 5–7, 126,
  131–135, 144, 148, 163).
- The cycle patterns CYCA0 through CYCB1 schedule pattern name, character
  or bitmap, vertical cell scroll and CPU accesses. Normal mode uses
  T0–T7. High resolution and exclusive monitor modes use only T0–T3
  (\[V2] pp. 31–40, especially p. 32). Results outside the documented
  access order and timing restrictions remain U-4820.
- Two normal windows support rectangles or per-line boundaries. A sprite
  window can participate in each screen's AND or OR rule (\[V2] pp. 180,
  184, 188–189).
- SPCTL selects one of eight 16-bit and eight 8-bit sprite types. The
  layout determines how palette data shares bits with priority, colour
  calculation and shadow. Mixed palette and RGB mode requires 16-bit
  pixels (\[V2] pp. 200–207).
- Priority runs from 0 (transparent) to 7, with special priority per dot.
  Composition includes the line colour and back screens, weighted or
  additive colour, extended calculation with up to four screens,
  gradation, offsets A/B and shadow (\[V2] pp. 172–175, 225–228,
  234–241, 250–252, 256–258).
- TVSTAT reports blanking and an external latch event. HCNT and VCNT
  hold the captured coordinates (\[V2] pp. 19, 21–24). See U-4822 for
  the interpretation of VCNT bit 0 outside double-density interlace.

## 5. SCU

- **Interrupt controller.** Sources and vectors (\[SCU] p. 27, table 2.1): V-blank-in 40h
  level F, V-blank-out 41h level E, H-blank-in 42h level D, timer 0 43h level
  C, timer 1 44h level B, DSP end 45h level A, sound request 46h level 9,
  system manager 47h level 8, pad 48h level 8, level-2 DMA end 49h level 6,
  level-1 DMA end 4Ah level 6, level-0 DMA end 4Bh level 5, DMA illegal 4Ch
  level 3, sprite draw end 4Dh level 2, and sixteen external (A-bus)
  interrupts 50h–53h at level 7, 54h–57h at 4 and 58h–5Fh at 1.
  IMS masks sources, IST reports status and AIACK controls A-bus
  acknowledgement (\[SCU] pp. 57–61, U-4833).
- **DMA.** Three levels (2 highest, \[SCU] pp. 41, 47–48). Direct and
  indirect (table) modes support address increments. Start factors are
  V-blank-in, V-blank-out, H-blank-in, timer 0, timer 1, sound request,
  sprite draw end or software start (\[SCU] pp. 43–46). All require enable.
  Priority is guaranteed for at most two concurrent channels including
  DSP DMA (\[FIX] p. 7, items 20–21). Direct counts reach 1 MiB at
  level 0 and 4 KiB at
  levels 1 and 2 (\[SCU] p. 42). See the
  [legality and indirect transfer tables](scu.md#dma-legality) for U-4830
  and [duration and bus ownership](scu.md#duration-and-bus-ownership)
  for U-4831.
- **Timers.** V-blank-out clears timer 0. H-blank-in increments it for
  comparison with T0C and loads timer 1 from T1S. Timer 1 counts down
  at about one quarter of the system clock. T1MD selects interrupts
  every line or only on a timer 0 match (\[SCU] pp. 29–31, 55–56).
- **DSP.** 256 words of 32-bit program RAM, four pages of 64 words of data
  RAM, 48-bit accumulator and multiplier result, 8-bit program counter,
  12-bit loop counter, four 6-bit data pointers, a DMA instruction that moves
  between data RAM and the buses (\[SCU] pp. 77–79, 87–88). See the
  [operation flags, RAM conflicts and control-port errata](scu.md#dsp-flags)
  for U-4832.
- **A-bus and B-bus.** The SCU bridges the CPU bus to the A-bus (cartridge,
  CD block) and the B-bus (VDP1, VDP2, SCSP). A-bus timing is set through
  ASR0 / ASR1 / AREF (\[SCU] pp. 2–3, 62–72).

## 6. Audio: SCSP

- Each of 32 slots can play 8- or 16-bit PCM or serve as an FM operator.
  Loop modes are forward, reverse and alternating. Each slot has an
  envelope, LFO and total level. Earlier slot outputs feed modulation
  through the sound stack (\[SCSP] pp. 11, 37–46, 56–59, 66, 72, 77–80).
- The mixer controls direct level and pan and sends slot data to the DSP.
  Each sample allows 128 steps. The DSP has 64 coefficients, 32 memory
  addresses, 128 temporaries, 32 memory inputs, 16 mix inputs, 16 effect
  outputs and two external inputs. CD audio can feed the external pair.
  Delay uses a ring buffer in sound RAM (\[SCSP] pp. 11, 31–33, 85–87,
  103, 107, \[ASM] pp. 15, 22).
- The SCSP has MIDI, three timers and separate interrupt controls for the
  sound CPU and the main system. The SCU calls the latter sound request.
  DMA transfers words between sound RAM and SCSP registers (\[SCSP]
  pp. 12, 89–102, \[SCU] p. 27).
- U-4840–U-4845 cover envelope steps, LFO timing, FM rounding, DSP
  arithmetic, sound CPU waits and mixer rounding. In particular, the
  memory priority order on \[SCSP] p. 20 gives no fixed CPU access cost.

## 7. SMPC

Only byte accesses are defined. Odd offsets from `0010_0000h` are IREG0–6
(01h–0Dh), COMREG (1Fh), OREG0–31 (21h–5Fh), SR (61h), SF (63h), PDR1/2
(75h/77h), DDR1/2 (79h/7Bh), IOSEL (7Dh) and EXLE (7Fh)
(\[SMPC] pp. 5–9).

\[SMPC] p. 12, tables 2.1–2.3 assign MSHON 00h, SSHON 02h, SSHOFF 03h,
SNDON 06h, SNDOFF 07h, CDON 08h, CDOFF 09h, SYSRES 0Dh, CKCHG352 0Eh,
CKCHG320 0Fh, INTBACK 10h, SETTIME 16h, SETSMEM 17h, NMIREQ 18h,
RESENAB 19h and RESDISA 1Ah.

- INTBACK can request status, peripherals or both in that order. Status
  includes the RTC, cartridge and area codes, system flags and four SMEM
  bytes. Peripheral data arrives in passes of up to 32 bytes, each with
  an interrupt. IREG0 selects status, then bit 7 toggles to continue or
  bit 6 requests a break. IREG1 selects port modes and enables collection.
  Bit 1 clear optimises timing. Set IREG2 to F0h (\[SMPC] pp. 36–41,
  50–53, 58–62). Page 36 gives a 320 ms maximum for INTBACK. Exact
  command durations remain U-4850.
- Software calls the boot ROM clock routine. Afterwards the slave is off,
  VDP1, VDP2, SCU and SCSP have power-on settings, the CD block retains
  state and VRAM is lost (\[SMPC] pp. 30–31). Those pages say work RAM
  survives. \[LIB] p. 3 lists SDRAM as unaffected but warns of lost DRAM
  contents. Retention of low work RAM therefore needs verification
  across a clock change (U-4851). The routine takes about 110 ms including
  reset, and the master enters standby (\[LIB] p. 3). The command takes
  100 ms plus an unspecified delay (\[SMPC] p. 12). Neither duration
  locates the NMI edge (U-4851).
  The SH7604 requires a pulse of at least three clocks (\[H] p. 402, U-4852).
- OREG9 reports 1h Japan, 2h Asia NTSC, 4h North America, 5h Central and
  South America NTSC, 6h Korea, Ah Asia PAL, Ch Europe PAL and Dh Central
  and South America PAL (\[SMPC] p. 40). SETTIME's leap-year guarantee
  ends in 2099 (\[SMPC] p. 46, U-4853).
- IOSEL switches each 7-bit port between SMPC collection and SH-2 direct
  I/O through PDR and DDR. EXLE can route bit 6 to the external latch
  (\[SMPC] pp. 3, 7–9).

## 8. CD block

- The SH-1 board connects the double-speed drive to the A-bus through
  the OCU and has a 4 Mbit (512 KiB) RAM at IC102 (\[PAL] pp. 11–12,
  63–66, \[OV] pp. 10, 12). See §1 for the service parts.
- \[CD] pp. 27–31 specify the 16-bit data FIFO, interrupt factors and
  mask, MPEG RGB port and responses. HIRQREQ bits 0–10 are CMOK, DRDY,
  CSCT, BFUL, PEND, DCHG, ESEL, EHST, ECPY, EFLS and SCDQ. Bits 11–13
  are MPEG-related. The response has a status byte and seven report bytes
  (\[CD] pp. 31, 59–60).
- The base `0589_0000h`, four 16-bit command/response registers CR1–CR4
  and the final CR4 write that submits a command come from the
  [host interface model](../../../crates/top-cdblock/src/lib.rs#L22-L60).
  Sega's register list on \[CD] p. 27 omits their addresses and names.
- \[TB] #8, PDF pp. 11–13 corrects \[CD] p. 31. Periodic responses normally
  update every 13.3 ms at single speed, 6.7 ms at double speed and within
  16.7 ms otherwise. Communication delays can extend these intervals.
  Updates pause until the command response has been read (U-4861).
- Drive functions include initialisation, tray opening, play by frame
  address or track, seek, scan and Q or R–W subcode reads (\[CD] pp. 37–40,
  78–85). Seek and command timing remain U-4860.
- The selector routes sectors through 24 filters to 24 partitions sharing
  200 sectors. Filters test frame address range, file, channel, submode and
  coding information (\[CD] pp. 23, 42–44, 87–92). The host can select
  2048, 2336, 2340 or 2352 bytes, retrieve or delete sectors, change
  directory, inspect file information and read files (\[CD] pp. 51–52,
  95–100). U-4862 covers buffer timing.
- The physical disc check and SH-1 firmware extraction are **single-source**
  evidence (\[SAT]). The authentication commands and their results are
  outside the function list in \[CD] pp. 74–75 (U-4863). Separately, the
  boot ROM checks the boot code (\[BOOT] pp. 6–7). The system area holds
  the initial program, including a system ID, security code, area codes
  and application program. The ID includes `SEGA SEGASATURN `, maker
  and product codes, area symbols and peripheral characters (\[DISC]
  pp. 25–31, 33–34).

## 9. Cartridge slot

The [cartridge census (R-12)](cartridges.md) gives the CS0 and CS1
maps, identification bytes, access timing and save formats for CART-01
through CART-05. Read the byte at `24FF_FFFFh` (cache-through). Both an
empty slot and a data ROM return `FFh`, so the byte alone cannot identify
the installed part (consensus, census references M1 and Y1–Y2).

The optional Video CD board has its own connector (\[PAL] p. 12).
The plan defers MPEG support. U-4870 covers backup cartridge writes.

## 10. Controllers and peripherals

An INTBACK **port status** byte gives the multitap ID in the high nibble
and connector count in the low nibble. F0h means empty and F1h means a
directly connected, recognised device. For an unrecognised device connected
directly, the high nibble is its Mega Drive ID and the connector count is
zero. The Saturn six-player tap returns 16h and the Sega Tap returns 04h
(\[SMPC] pp. 61–62, 67–68, 82, 85).

Each device then has a **peripheral ID**. Its high nibble is the type and
the low nibble gives the number of following data bytes for lengths 1–15.
Longer reports use a zero size nibble and an extra length byte. The Saturn
six-player tap limits each connector to 15 bytes (\[SMPC] pp. 65, 69–72,
85). On a tap, FFh marks an empty connector. F0h–FEh identify an
unrecognised device by its Mega Drive ID in the low nibble (\[SMPC]
p. 73). The disc uses separate compatibility characters (\[DISC] p. 28).
Support order is a project choice.

| Peripheral | ID and payload in SMPC control mode | Official source | Order |
|---|---|---|---:|
| Digital pad | 02h, two bytes for 13 switches | \[SMPC] pp. 76, 82, table 3.18 | 1 |
| 3D Control Pad (Multi Controller) | Digital 02h. Analogue 16h, two button bytes then X, Y, right and left triggers | \[JP] [Multi Controller](https://www.infochunk.com/saturn/segahtml/hard/smpc/hon/p03_30.htm#no3_39) | 2 |
| Six-player multitap | **Port status** 16h followed by six connector reports | \[SMPC] pp. 62, 68, 85 | 3 |
| Shuttle Mouse | E3h, flags/buttons and two relative coordinates. 23h describes the generic pointing format. | \[SMPC] pp. 77–78, 82, \[JP] [table 3.16](https://www.infochunk.com/saturn/segahtml/hard/smpc/hon/p03_30.htm#no3_33) | 4 |
| Racing wheel (Arcade Racer) | 13h, two button bytes and one steering axis | \[TB] #38, PDF p. 118 | 5 |
| Mission Stick | 15h, five bytes for three axes. Dual 19h, nine bytes including an expansion byte before the second stick's axes | \[SMPC] p. 83, \[TB] #34, PDF pp. 110–111 | 6 |
| Twin Stick | 02h, two bytes using the pad layout | \[JP] [Twin Stick](https://www.infochunk.com/saturn/segahtml/hard/smpc/hon/p03_30.htm#no3_3a) | 6 |
| Stunner / Virtua Gun | **Port status** A0h. Direct mode ID Ah, buttons via PDR and coordinates via the VDP2 latch | \[TB] #41, PDF pp. 123–126, \[V2] pp. 19, 21–24 | 7 |
| Keyboard | 34h, four bytes including make/break flags and key number | \[SMPC] pp. 83–84 | Later |
| Mega Drive pads via adapter | Three-button E1h, one byte. Six-button E2h, two bytes | \[SMPC] pp. 3, 81 | With pad |

The floppy drive, printer, link cable and modem keyboard are out of scope.

## 11. Firmware

The boot ROM is required by plan D11. It provides startup, disc checks,
memory management, the CD player, system services and the backup library
(\[BOOT] pp. 6–8). After boot the master and slave interrupt vector tables
start in high work RAM at 0600_0000h and 0600_0400h respectively
(\[LIB] p. 1, \[TB] #28, PDF p. 91). The SH-1 firmware is separate.
Only the optional low-level CD block in plan D7 needs it.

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
(single-source, MAME). For Victor, the image identified there has version 1.01 at
offset `0x804`. The two overseas revisions share the same short version at
that offset, so a version string alone cannot identify an image.

For Sega boards the firmware selection rule follows
[Mednafen 1.32.1, ss.cpp:1431–1461, 1476–1479](https://github.com/libretro-mirrors/mednafen-git/blob/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss/ss.cpp#L1431-L1479)
(single-source, plan D1). Japan and Asia NTSC use Japan.
All other jumper settings, including Korea, use
Overseas. The five Sega images also match its SHA-256 records.
[Ymir, ipl_db.cpp:9–18](https://github.com/StrikerX3/Ymir/blob/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core/src/ymir/db/ipl_db.cpp#L9-L18)
classifies 1.003 as a development revision (single-source). We keep it
in the Japanese group as Mednafen does. Ymir lists a distinct Korean
1.02a. Selecting a Samsung
console requires that separate group, for which the owner has supplied no
image. Changing the area jumpers of a Sega board to Korea is a separate choice.
Victor and Hitachi use Japan's area and timing with their own firmware.

## 12. Models, regions, library

- The [firmware manifest](#boot-rom-manifest-r-02) distinguishes Sega,
  Victor, Hitachi and Samsung models. The parts table in §1 covers the
  service manual's hardware only. The plan excludes arcade boards.
- Console profiles specify area and video standard separately (\[SMPC]
  p. 40, \[V2] p. 23, plan D12). Disc compatibility depends on matching
  the area symbol and the area code group (\[DISC] pp. 27–30).
- For games that depend on expansion RAM or a ROM cartridge, see the
  [cartridge census](cartridges.md). Controller support is listed in §10.

## 13. What TopEmu already has

| Crate | Use for the Saturn | Gap found by reading the crate |
|---|---|---|
| `top-sh7604` | Both main processors, unchanged instruction core, cache, DMAC, FRT, WDT, DIVU, SCI, UBC, standby | See the list below |
| `top-sh2-reference`, `top-sh2-lockstep` | The stage-level reference and the lockstep harness stay the proof for the fold | None |
| `top-m68000` | MC68000 instruction compatibility (\[MC] programmer's reference p. 1-1, user's manual p. 1-3) | Verify SCSP bus waits and interrupt acknowledge timing (U-4844). |
| `top-disc` | Disc images, sector and subcode access | Needs the 2x drive timing and the selector on top (new, in `top-saturn`) |
| `top-cart` | The pluggable cartridge model (ADR-0041 pattern) | A Saturn A-bus part family is new |
| `top-mpeg1` | Later, the Video CD card | Out of scope at first |
| `top-bus`, `top-time`, `top-state`, `top-state-derive`, `top-audio` | Bus cycles, time domains, savestates, audio output | Kernel gaps in the plan |
| `top-cheats`, `top-achievements`, `top-host-api`, `top-probe` | Cheats, achievements, debugger | Family debugger extension is new |

**Sound CPU bus.** Motorola's MC68EC000 omits the MC6800 interface
(E, /VPA, /VMA). On the Saturn, MODE is high for a 16-bit data bus and
the SCSP drives /AVEC for automatic vectors (\[SCSP] p. 11, \[PAL] p. 17,
\[MC] user's manual pp. 3-2, 5-1, 5-10, 10-26). This asynchronous input
does not require the [Mega Drive's E-clock wait](../../../crates/top-m68000/src/lib.rs#L24-L26).
The [Saturn sound bus](../../../crates/top-machine-saturn/src/sound.rs#L449-L456)
handles interrupt acknowledge separately. Its [fixed ten clocks](../../../crates/top-machine-saturn/src/sound.rs#L93)
are a model choice (U-4844). See [U-4847](../../unknowns/U-4847-saturn-sound-ipl.md)
for the sampling phase and reset interactions of the interrupt pins.

What the Saturn needs from `top-sh7604` that the 32X did not exercise:

1. **Clock conversion.** The board converts between the Saturn timebase
   and the SH-2 core's ticks ([ADR-0056 §2](../../adr/0056-saturn-family.md)).
   \[SMPC] p. 3 gives the two rates per video standard.
2. **External interrupt vectors.** ICR.VECMD selects the vector source
   (\[H] pp. 83, 96). The master needs external vectors for the SCU (§1).
3. **Master / slave identity.** The boot ROM distinguishes the CPUs
   (\[DUAL] p. 1). BCR1 bit 15 reads 0 for master and 1 for slave
   (\[H] pp. 63, 136).
4. **Bus arbitration.** A peer can delay an external access (\[DUAL] p. 1,
   \[H] pp. 201–206). U-4803 covers the board cost, including SCU DMA.
5. **Slave start and stop.** SSHON starts the slave and SSHOFF stops it
   (\[SMPC] pp. 3, 23–24). For reset retention see \[H] p. 69, table 4.5.
6. **Cache coherence.** The CPUs do not snoop each other's writes. Use a
   cache-through read or invalidate the line before reading shared data
   (\[DUAL] p. 5, \[H] pp. 215–216, 224). U-4804 covers miss timing.
7. **FRT input capture.** Both CPUs can signal the other (§2, \[DUAL] pp. 4–5).
8. **DMA request pins.** \[PAL] p. 13 shows DREQ0 and DREQ1 (pins 70
   and 71) tied to VCC on both IC1 and IC2. This is evidence for that
   schematic only (U-4805).
9. **Serial ports.** \[PAL] pp. 13, 22 route TXD, RXD and SCK separately
   to CN6 pins 5–7 for the master and 9–11 for the slave. The diagram
   shows no direct cross-connection (U-4806).

## 14. Test programs

The [test program census (R-11)](test-programs.md) lists the console
suites, their licences, how to read each result and how to fetch and
build the permitted programs outside the repository. It also records
which reported probes lack a verified public release.

The SH-4 vectors filtered to the SH-2 subset in `top-sh7604` and the
68000 vectors in `top-m68000` check instructions separately. The plan
calls for our own SCU DSP and SCSP DSP vectors from the manuals (D18).

## 15. Reference emulators

[Plan D1](plan.md#decisions) sets the reference roles. The cartridge
census (§9) and firmware manifest (§11) cite readings of Mednafen, Ymir
and MAME. The [timing study](timing.md#sources) also compares the MiSTer
core. The [knowledge policy](../../process/CLEAN-ROOM.md) permits reading
implementations for evidence and prohibits copying or transliterating code.

| Emulator | Licence | Trusted for |
|---|---|---|
| Mednafen (Saturn module) | GPL-2.0-or-later | Contract reference for the model when manuals leave gaps |
| Ymir | GPL-3.0 | Second reference for investigating disagreements |
| Saturn FPGA core (MiSTer) | GPL-3.0 | Timing comparisons |
| Kronos / Yabause family | GPL-2.0-or-later | Wide compatibility notes, the unit test suite |
| MAME | BSD-3-Clause / GPL-2.0-or-later | Component drivers, the arcade sibling, low-level CD block work |
| SSF, Nova | closed | Compatibility lists only |

## 16. SH-2 and video synchronisation: what is documented

- \[SCU] pp. 27, 29–31 give sources, priorities and timer order. See
  [blanking and interrupts](timing.md#blanking-and-interrupts) for the
  competing interpretations of the edges (U-4802).
- \[V2] pp. 16–18, 21–24, 125, 128 cover display settings, flags,
  counter latches and scroll and zoom changes during horizontal retrace.
  The effective instant for each register remains U-4821.
- \[V1] pp. 34–35, 38–45, 49–56 describe register updates, frame exchange,
  erase limits and drawing triggers. They give no complete command cost
  model (U-4812).
- \[H] pp. 161–164, 201–206 describe bus cycles and arbitration. \[SCU]
  pp. 62–72 define programmable A-bus waits. Neither suffices to assign
  boot-time wait settings and access costs to every device (U-4804).
- \[DUAL] pp. 1, 4–5 describe signalling and shared data. Polling loops
  make both arbitration and stale cache lines observable.

## 17. Open questions

The [unknowns ledger](../../unknowns/README.md) tracks the evidence and
implementation choices. This summary covers the Saturn entries in the
reserved range.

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
| U-4813, U-4814 | VDP1 clipping edges and nested calls |
| U-4820 | VDP2 behaviour on illegal or late VRAM cycle patterns |
| U-4821 | Which VDP2 registers latch per line, per field or at once |
| U-4822 | VDP2 vertical counter bit placement |
| U-4830 | SCU DMA legal combinations and the result of illegal ones |
| U-4831 | SCU DMA duration and CPU stall |
| U-4832 | SCU DSP flag rules, errata and control-port writes while running |
| U-4833 | SCU interrupt acknowledgement and equal priority |
| U-4840..U-4843 | SCSP envelope tables, LFO tables, FM rounding, DSP number format |
| U-4844 | Waits of the sound processor and its unmapped addresses |
| U-4845 | SCSP mixer rounding |
| U-4850–U-4852 | SMPC command durations, clock change settling and NMI width |
| U-4853 | SMPC clock: dates that do not exist, years after 2099 |
| U-4860..U-4863 | CD block seek time, report period, buffer fill timing, authentication result details |
| U-4870 | Backup cartridge write lanes and last cell |
