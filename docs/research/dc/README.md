<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Dreamcast: hardware research

See [Play cost per field](performance.md) for the boot and retail replay
measurements, field hashes and remaining interpreter and renderer costs.

- **Date:** 2026-12-23
- **Status:** Hardware survey for the [Dreamcast plan](plan.md). R-01 reviewed the provisional tables on 2026-12-26.
- **Scope:** the Dreamcast console only. The arcade boards built from the same chips (NAOMI, NAOMI 2, Atomiswave and the others) are out of scope by owner decision; the chip crates do not prevent them.
- **Unknown range:** U-5200..U-5299. Sub-ranges: 5200..5219 SH-4, 5220..5249 Holly and PowerVR2, 5250..5259 AICA, 5260..5269 GD-ROM, 5270..5279 Maple and its devices, 5280..5289 boot ROM, flash and board, 5290..5299 network and link.

The original survey used documentation and marked facts written from memory.
R-01 checked those entries against the editions below. The SH-4 and AICA
manuals describe the chips. Sega's system manual and board drawings identify
which features the console uses. Where software supplies evidence, the
references name the revision. No console measurements were made in this review.

The [earlier R3 review](https://github.com/Tower-of-Power/topemu/pull/3863)
corrected the ROM mapping, reset values for `SPG_CONTROL`, `Y_COEFF`,
`FB_BURSTCTRL` and three SDRAM registers, read-only `SPG_TRIGGER_POS`
and the five-bit bank field in `TEXT_CONTROL`.

[Confidence](../../process/CLEAN-ROOM.md) is `official` for manufacturer
documentation, `consensus` for independent agreement, `single-source` for
one software reference and `unknown` for open questions. Older survey entries
use `secondary` for a single secondary account. `Inferred` marks a deduction.

## References

| # | Source |
| --- | --- |
| R1 | Renesas, *SH7750, SH7750S, SH7750R Group User’s Manual: Hardware*, R01UH0456EJ0702 rev. 7.02, 2013 ([H in R-02](sh4.md)). Use the original SH7750 columns. |
| R2 | Renesas, *SH-4 Software Manual*, REJ09B0318-0600 rev. 6.00, 2006 ([S in R-02](sh4.md)). |
| R3 | Sega, *Dreamcast / Dev.Box System Architecture*, preliminary, 2 September 1999. Ch. 2 covers mapping, SH-4 setup, DMA and interrupts, ch. 3 graphics, ch. 4 G1 and G2, ch. 5 Maple and ch. 8 the register lists. |
| R4 | Sega, *Maple Bus 1.0 Standard Specification* rev. 0.82 and *Function Type Specifications* FT0–FT9, respectively rev. 0.90, 0.80, 0.81, 0.80, 1.00, 0.75, 0.90, 0.85, 0.80 and 0.91. |
| R5 | Sega, *GD-ROM Protocol SPI (Sega Packet Interface) Specifications*, version 1.30, 12 January 1999, <https://segaretro.org/images/7/72/Cdif131e.pdf> (read in full 2026-12-24), and *GD-ROM Format Basic Specifications*, developer documentation. |
| R6 | *AICA (FQ8005) Sound-block User’s Manual*, version 1.00, “Overview of AICA”, “Register Map”, “DSP” and revision history. |
| R7 | ARM Ltd, *ARM7DI Data Sheet* (ARM DDI 0027): programmer's model (26-bit modes absent, 32-bit program and data space, `ARMv3` instruction set), signal and cycle descriptions. |
| R8 | Sanyo, *LC86K87 / LC868700 series* 8-bit microcontroller datasheet and instruction manual (the processor of the Visual Memory unit). |
| R9 | Marcus Comstedt, "Dreamcast Programming" pages, <https://mc.pp.se/dc/>: memory map, Maple bus, serial port, GD-ROM and IP.BIN, VMU hardware and flash layout, video cable sensing, MIL-CD scrambling. |
| R10 | Sega Retro, "Sega Dreamcast/Technical specifications", "Sega Dreamcast/Hardware revisions", "GD-ROM", "MIL-CD", "Visual Memory Unit"; Wikipedia, "Dreamcast", "GD-ROM", "PowerVR", "AICA"; dreamcast.wiki hardware pages. |
| R11 | [KallistiOS](https://github.com/KallistiOS/KallistiOS/tree/bc311e9a9c470a6c61df24e86e1465867d629c6d/kernel/arch/dreamcast), paths under `kernel/arch/dreamcast/`. Video modes in `hardware/video.c:41–103,199–223,345–407`, clock in `hardware/rtc.c:17–77,119–154`, partitions and settings in `include/dc/flashrom.h:42–70` and `hardware/flashrom.c:197–220,393–411`, Maple in `include/dc/maple.h:134–181,269–275`. |
| R12 | Realtek, *RTL8139C(L) datasheet*; Conexant / Rockwell *RCVDL56ACF / L3x* soft-modem data pump documentation; Fujitsu *MB86967* datasheet (Japanese 10 Mbit LAN adapter). |
| R13 | ECMA-130 (CD-ROM), IEC 60908 (CD-DA and subcode), ISO 9660. |
| R14 | Redump "Dreamcast dumping guide" and the MAME CHD metadata documentation (image formats that keep the high-density area). |
| R15 | [The NGPC to Dreamcast link cable note](../ngp-dreamcast-link.md) of this repository. |
| R16 | Flycast, WashingtonDC, MAME, Deecy and redream user documentation and compatibility notes. |
| R17 | Sega, Dreamcast service drawings, clock diagram p. 7-2 and VA0 CPU and DRAM schematic, IC101. [Document archive](https://github.com/luckyseoul/dreamcast-docs/tree/95e615b18bea66a909ffce52f30a5f56adc4b02c/files) under `service/`, R3 and R6 under `official/`, R4 under `kochise/CONTROLR/DOCS/`. |

## Processor

[R-02](sh4.md) pairs the [234 instruction forms and timings](sh4-timing.tsv)
with the decoder and records [exception priorities](sh4-exceptions.tsv).
The notes identify the manual editions, the two extra decoder entries and
the limits of the guarantees for undefined FPU words.

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Hitachi SH7091 (HD6417091), an SH-4 of the SH7750 group in a Sega-specific package. Little-endian on this board. | R3 ch. 1, R10 | `consensus` |
| Clocks, as printed: CPU core 200 MHz, bus 100 MHz, peripheral module clock 50 MHz (the manual's frequency mode with ratios 1 : 1/2 : 1/4). | R1 s. 10, R3 ch. 2 | `official` |
| The model uses 199.5 MHz. The 13.5 MHz crystal feeds a generator whose CPU output is labelled 33.3 MHz. The SH-4 multiplies that input by six. The exact generator ratio remains open. | R17 p. 7-2, R3 §2.2.3 and fig. 8-12, [ADR-0060 §2](../../adr/0060-dreamcast-family.md) | `inferred`, [U-5280](../../unknowns/U-5280-dc-board-oscillators.md) |
| Two-way issue with five or six basic stages and 16-bit instructions. | R2 §7.1 p143, [R-02](sh4.md) H §8.1 pp231–232 | `official` |
| Register model: R0..R15 with R0..R7 banked twice (SR.RB), SR, SSR, SPC, GBR, VBR, SGR, DBR, MACH, MACL, PR, PC; FPU with FPSCR, FPUL and two banks of 16 single registers (FR / XF) that pair into 8 doubles (DR / XD) each; FPSCR.FR swaps the banks, FPSCR.SZ selects 64-bit FMOV, FPSCR.PR selects precision. | R1 s. 2, R2 s. 2 | `official` |
| FIPR computes a four-element inner product and FTRV multiplies a 4×4 matrix by a vector. FSCA and FSRRA are absent from the editions checked in R-02. | R2 §§9.31, 9.47 pp270, 306, [R-02](sh4.md) | `official` for FIPR and FTRV, exact results open in U-5205. FSCA and FSRRA remain U-5201 and U-5203. |
| MMU: 64-entry fully associative unified TLB and 4-entry instruction TLB, page sizes 1 KiB, 4 KiB, 64 KiB, 1 MiB, address-space identifier of 8 bits, single and multiple virtual memory modes. | R1 s. 3 | `official` |
| Caches: 8 KiB instruction, 16 KiB operand, direct mapped, 32-byte lines; operand cache index mode and RAM mode; two 32-byte store queues at 0xE0000000..0xE3FFFFFF written back by PREF, with the target area taken from QACR0 / QACR1. | R1 s. 4 | `official` |
| Exceptions: reset vector 0xA0000000; general exceptions at VBR + 0x100, TLB misses at VBR + 0x400, interrupts at VBR + 0x600; cause codes in EXPEVT and INTEVT; TRAPA code in TRA. | R1 s. 5 | `official` |
| On-chip modules include the clock generator and watchdog, RTC, TMU, BSC, DMAC, SCI, SCIF, I/O ports, INTC and UBC. The BSC handles SDRAM refresh. Sega prohibits watchdog resets because they reset only the SH-4. | R1 §§10–16, 18–20, R3 §§2.2.3, 2.3.1 | `official` |
| The three 32-bit TMU down counters can use the peripheral clock divided by 4, 16, 64, 256 or 1024. The chip also accepts TCLK and RTC output. On Dreamcast TCLK is pulled high and software must stop the SH-4 RTC, ruling out both sources and channel 2 input capture. | R1 §12.1.1 p. 337, R3 §2.2.3, [U-5287](../../unknowns/U-5287-dc-processor-mode-pins-and-rtc-crystal.md) | `official` |
| Holly uses DMAC channel 0 for on-demand transfers to and from system RAM. Software must leave it alone. Channel 2 works with Holly in 32-byte bursts for polygon parameters, YUV conversion or direct texture writes. Channels 1 and 3 allow automatic or SCIF requests. | R1 §14.1, R3 §§2.2.3, 2.3.1, 2.6.4.1 fig. 2-3 | `official` |
| The console uses the FIFO serial interface (SCIF) for external I/O and leaves SCI unused. | R3 §§1.3, 2.2.3, [R9 serial connector](https://mc.pp.se/dc/serifc.html) | `official` for interface, `secondary` for pinout |
| Renesas specifies instruction-set compatibility with SH-2. SH-4 also supports floating point, banked registers, LDTLB, PREF, MOVCA.L, cache-block operations and SHAD / SHLD. Privilege, exception and timing rules must be checked separately. | R2 §1.1 table 1.1, §§2, 5, 7 and appendix A | `official` |

### What `top-sh7604` can share, and what it cannot

- **Can share:** the 16-bit encoding and the field extraction helpers (`n`, `m`, `d4`, `d8`, `d12`, `i8`); the semantics of the integer subset (about 140 encodings: moves, arithmetic, logic, shifts, branches with delay slots, MAC with saturation, DIV0S / DIV0U / DIV1, TAS, the T-bit rules); the disassembler mnemonics of that subset; the test-vector format of the SH-2 lockstep tools.
- **Cannot share:** the pipeline and timing model (SH-2: five stages, one instruction at a time, bus-cycle exact against a 32X; SH-4: two-way superscalar with issue groups); exceptions (SH-2 stacks PC and SR and reads a vector table; SH-4 saves into SSR / SPC / SGR and jumps to fixed offsets from VBR); the privileged state and register banks; the FPU; the MMU, caches and store queues; the on-chip modules (the SH7604's FRT, WDT, DIVU, DMAC and SCI are different blocks from the SH7750's TMU, DMAC, SCIF and INTC).
- **Recommendation:** a new crate for the SH-4. The integer semantics move to a small shared module only if it can be done without changing `top-sh7604` behaviour or speed (the 32X speed work depends on that crate's exact shape); otherwise the SH-4 crate carries its own copy written from R2. Decision D2 of the plan.

## Holly: PowerVR2 CORE and tile accelerator

[R-03](pvr2.md) compares the pinned offline renderer with Sega's rules and
TopEmu's software renderer. It also covers Flycast's render timer and GL
write path. Its source reading is separate from the original survey.

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Holly is the system ASIC: the NEC / VideoLogic PowerVR2 (CLX2) core, the tile accelerator, the sync generator, and the system bus logic (interrupt controller, DMA controllers, Maple, G1, G2). | R3 ch. 1 | `official` |
| Texture / frame memory: 8 MiB, seen at 0x04000000 (64-bit interleaved path) and 0x05000000 (32-bit path): the two paths address the same memory with different address interleaving. | R3 ch. 2 | `official` |
| The tile accelerator takes 32-byte and 64-byte parameters written through the store queues to 0x10000000..0x107FFFFF, and sorts them into per-tile object lists (tiles of 32 x 32 pixels) for five list types: opaque, opaque modifier volume, translucent, translucent modifier volume, punch-through. Each list ends with an end-of-list parameter that raises its own interrupt. | R3 ch. 3 | `official` |
| The CORE renders one tile at a time from the region array: per tile, the ISP does hidden-surface removal with a 32-bit floating depth (1/w), then the TSP textures and shades only the visible fragments. Translucent polygons are sorted per pixel when the region entry asks for it ("auto sort"), otherwise drawn in submission order. | R3 ch. 3 | `official` |
| Modifier volumes are closed volumes submitted as triangles; a polygon flagged for them takes its second parameter set (or its shadow intensity, in the cheap mode selected by FPU_SHAD_SCALE) where a pixel is inside a volume. | R3 ch. 3 | `official` |
| Textures: 8 to 1024 texels per side, formats ARGB1555, RGB565, ARGB4444, YUV422, bump map, 4-bit and 8-bit palette (palette RAM of 1024 entries with a global format), twiddled (Morton order) or not, optional vector quantisation (a 256-entry code book of 2x2 texel blocks), optional mip maps, "stride" rectangles. A YUV converter at 0x10800000 turns macroblocks into YUV422 textures. | R3 ch. 3 | `official` |
| Shading: flat or Gouraud, base and offset (specular) colour, four texture-shading modes (decal, modulate, decal alpha, modulate alpha), eight source and eight destination blend factors, two accumulation buffers, colour clamp, fog by table (128 entries indexed by depth through FOG_DENSITY), by vertex, or none; point, bilinear and two-pass trilinear filtering; punch-through alpha reference in PT_ALPHA_REF. | R3 ch. 3 | `official` |
| The frame buffer is written in RGB555, RGB565, ARGB4444, ARGB1555, RGB888 or ARGB8888 with optional dithering; the display reads RGB555, RGB565, RGB888 or RGB0888. Render-to-texture is a frame-buffer write address inside texture memory. | R3 ch. 3 | `official` |
| In automatic translucent sorting and punch-through, the first of two equal-depth fragments is behind the second. Mip levels start at the offsets in U-5222. Internal precision, level selection and some output rounding remain open. | R3 §§3.4.2–3, 3.6.2.4, [R-03](pvr2.md) | `official` for ties and layout, `unknown` for U-5223, U-5227, U-5239 |
| The register block is at 0x005F8000 (documented offsets: identification, reset, start render, parameter and region bases, frame-buffer read and write control, clipping, culling and perpendicular thresholds, background plane, fog, sync generator, video output, scaler, palette control, tile accelerator bases, limits, allocation control and list initialisation), the fog table at +0x200, the object-list pointer table at +0x600 and the palette RAM at +0x1000. | R3 ch. 3 | `official` |

### Frame-buffer scaling (PVR-22)

R3 §§3.4.11–12 and §8.4.2 (pp. 127–131, 361) settle the filter weights left open in U-5227. `Y_COEFF` gives the two outer lines a common weight and the centre line its own. The example `0x8040` means 1/4, 1/2, 1/4. The scaler works on writes, including writes to a texture. Interlaced display reads either alternate lines from one filtered image (type A) or a compact field drawn at half height (type B). Confidence is high for the registers and field selection. For type A, figure 3-34 shows 479 complete lines from 480 at step `0x401`, while the text rounds to 480. The [renderer](../../../crates/top-pvr2/src/scale.rs) follows the figure (medium confidence).

### Video timing

Sega gives these example settings in R3 §3.5.1 p. 135 (`official`).
`SPG_LOAD` holds the horizontal count in bits 9–0 and the vertical count in
bits 25–16. Add one to each count to get the totals below. The PAL column
with 313 lines is headed “Interlace”, but bit 4 of `SPG_CONTROL` is clear
(`0x180`, versus `0x190` for 625 lines). The mode here follows that bit.

| Mode | SPG_LOAD | Pixel clock | Clocks per line | Lines per frame | Fields/s | Frames/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| NTSC interlaced | `020C0359` | 13.5 MHz | 858 | 525 | 59.94 | 29.97 |
| NTSC progressive | `01060359` | 13.5 MHz | 858 | 263 | — | 59.83 |
| PAL interlaced | `0270035F` | 13.5 MHz | 864 | 625 | 50 | 25 |
| PAL progressive | `0138035F` | 13.5 MHz | 864 | 313 | — | 49.92 |
| VGA progressive | `020C0359` | 27 MHz | 858 | 525 | — | 59.94 |

R3 §8.4.2 gives the divider in `FB_R_CTRL` bit 23 (half rate for TV,
full rate for VGA). The calculated rates use the 27 MHz base in
[ADR-0060 §2](../../adr/0060-dreamcast-family.md). Divide the pixel clock
by both totals for frames per second.
Interlace gives two fields per frame. R3 fig. 8-12 and R17 p. 7-2 label
the encoder path 27/54 MHz. The table counts pixel periods.

The interlace wording for `vcount` in R3 §8.4.2 conflicts with the examples.
[R9](https://mc.pp.se/dc/pvr.html) and R11 agree with the full-frame totals
above for interlace. The exact counter transition between fields remains
[U-5229](../../unknowns/U-5229-dc-spg-event-positions.md). Blanking and
interrupt positions have separate programmable registers.

R3 §6.1 pp. 255–256 gives the cable codes on port bits 9–8 (`official`).
VGA reads 0, RGB reads 2 and composite / S-video reads 3. R3 calls the
port PB. [R9](https://mc.pp.se/dc/vgabox.html) identifies the two select
pins. R11 reads them at `0xFF800030` (`single-source`), which R1 §18.2.2
and appendix A identify as PDTRA.

## System bus

| Block | Address | Notes | Confidence |
| --- | --- | --- | --- |
| Boot ROM | 0x00000000, 2 MiB | Mask ROM. | `consensus` R3, R9 |
| Flash ROM | 0x00200000, 128 KiB | Five partitions, including an 8 KiB protected area. See [layout](#boot-rom-and-flash-rom). | `official` R3 table 2-1 and §4.1.3 for sizes, `consensus` R11 and U-5282 for partitions |
| System bus registers | 0x005F6800 | Channel-2 DMA and sort DMA; interrupt status at +0x100 (normal, external, error) and three mask sets for SH-4 interrupt levels 2, 4 and 6. | `official` R3 ch. 2 |
| Maple | 0x005F6C00 | DMA command table address, trigger select (software or V-blank), enable, start, system control (timeout, clock). | `official` R3 ch. 2 |
| G1: GD-ROM | 0x005F7000 | ATA task file at +0x80..+0x9C, alternate status at +0x18; G1 DMA registers and the ROM / flash access timing at +0x400. | `official` R3, R5 |
| G2 control | 0x005F7800 | Four DMA channels (AICA, external 1, external 2, device), suspend, trigger select, timing. | `official` R3 ch. 2 |
| PowerVR DMA control | 0x005F7C00 | | `official` R3 |
| CORE | 0x005F8000 | See above. | `official` R3 |
| Modem | 0x00600000 | On G2. | `consensus` R9 |
| AICA registers | 0x00700000 | RTC at 0x00710000. The console has 2 MiB of wave memory in the 8 MiB window starting at 0x00800000. | `official` R3 table 2-1 and §4.2, R17 |
| G2 expansion | 0x01000000, 0x14000000 | The broadband adapter's bridge appears at 0x01001400. | `consensus` R9, R11 |
| Texture memory | 0x04000000 / 0x05000000 | 8 MiB. | `official` R3 |
| Main RAM | 0x0C000000 | 16 MiB, mirrored through 0x0FFFFFFF. | `official` R3 |
| Tile accelerator | 0x10000000 | Parameter input, YUV converter at +0x800000, direct texture path at 0x11000000. | `official` R3 |

R3 table 2-1 excludes both ROMs from the upper half of area 0.
It marks `0x02000000..0x023FFFFF` unused even though table 2-3 lists
cache attributes for ROM images there. Repetition of wave RAM within its
window and the result of an unmapped read remain [U-5283](../../unknowns/U-5283-dc-area-images-and-open-bus.md).

Interrupts: Holly presents three encoded levels to the SH-4's IRL pins. A normal, external or error source reaches a level when its bit is set in that level's mask: level 6 arrives as INTEVT 0x320, level 4 as 0x360, level 2 as 0x3A0 (`official`: R1 s. 19 for the codes, R3 §2.7.1 for the levels). The normal sources include: end of render (video, ISP, TSP), V-blank in and out, H-blank, end of YUV conversion, end of each of the five lists, Maple DMA end and V-blank overrun, GD-ROM DMA end, AICA DMA end, the two external G2 DMA ends, device DMA end, channel-2 DMA end, sort DMA end. The external sources are the GD-ROM drive, the AICA, the modem and the expansion device. Error sources include illegal parameter, object-list and ISP limit overruns, and DMA illegal-address and overrun conditions.

## AICA

[AICA sound and ARM7DI interface](aica.md) (R-04, #2869) compares the
register tables with pinned sources and specifies a frame of sound,
including the mixer and DSP. Its source review and confidence levels
apply to that follow-up, separately from the original survey above.

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Yamaha AICA: 64 channels, each 16-bit PCM, 8-bit PCM or 4-bit Yamaha ADPCM (also a long-stream ADPCM mode), with loop, pitch (octave and 10-bit fraction), a four-phase envelope, a low-pass filter envelope, LFO for pitch and amplitude, pan and two send levels; output at 44 100 Hz. | R6 | `official` |
| The DSP runs 128 steps per sample. It has 128 coefficients, 64 address entries, 16 mix inputs, two external inputs, 16 effect outputs and a ring buffer in wave RAM. The AICA manual identifies the SCSP as the predecessor. | R6 overview, DSP register map and revision history, R3 §§8.1.1.8, 8.4.5 | `official` |
| The SH-4 can hold the ARM7DI sound processor in reset through `ARMRST`. The core uses `ARMv3` with a 32-bit address space, no Thumb and no long multiply. | R3 §§4.2.2, 8.4.5, R6 ARMRST, R7 | `official` |
| The ARM sees the console’s 2 MiB of wave RAM at 0x00000000 and the AICA register window at 0x00800000. Only the SH-4 map includes the RTC. | R3 §4.2.2.1 table 4-8, R6 register map | `official` |
| The 33.8688 MHz input gives 768 periods per output sample. The ARM comparison budget is 512 cycles per sample. | [R-04 clocks](aica.md#arm-clock-and-address-decode) | Input `official`, ARM budget `single-source (F)`, physical rate `unknown` (U-5250) |
| Three timers, independent ARM and SH-4 interrupts, digital CD-DA input and MIDI pins. The ARM takes FIQ and reads a three-bit level. | R6, [R-04 interrupts](aica.md#interrupt-service) | `official` for registers, `consensus` for FIQ |
| Only the SH-4 can access the battery-backed AICA seconds counter. Use 32-bit accesses at 0x00710000 (upper 16 bits), +4 (lower 16) and +8 (write enable, bit 0). Enable writes, write low to clear the subsecond count, then high to restore protection. | R3 §4.2.3 p. 232 | `official` |
| KallistiOS interprets zero as midnight on 1950-01-01. The hardware counts seconds without assigning a calendar date. | R11 RTC and settings | `single-source` for epoch |

The [ARM7DI configuration](../../../crates/top-arm/src/arm7di.rs) uses
the little-endian ARMv3 core. Its 32-bit configuration excludes 26-bit
address exceptions. Whether the board asserts abort on an out-of-range
access remains open (U-5251).

## GD-ROM

**R-05 (#2880).** The [drive specification](../../../crates/top-gdrom/src/lib.rs)
supersedes the original survey below for command behaviour. It checks
Sega's SPI manual against Flycast, MAME and WashingtonDC at the revisions
listed there. See the [ATA task file](../../../crates/top-gdrom/src/regs.rs)
and [packet and reply layouts](../../../crates/top-gdrom/src/packet.rs).

| Fact | Evidence | Confidence |
| --- | --- | --- |
| A GD-ROM has three areas: a single-density area readable by any CD drive (session 1: one data track with a warning, one audio track), a security ring, and a high-density area that starts at logical block 45 000 (frame address 45 150) and holds about 1 GB (up to 549 150 frames). The high-density area has its own table of contents: track 3 is data, further tracks are data or CD-DA, the last track is data. | R5, R9, R10 | `consensus` |
| The boot sector ("IP.BIN") is the first 16 sectors of the first high-density data track: a header with hardware and maker identifiers, product number and version, area symbols (J, U, E), peripheral support flags, the boot file name, followed by the licence screen code and bootstrap. | R5, R9 | `consensus` |
| The drive is an ATA packet device with its own 12-byte packet set (Sega Packet Interface): test unit, request status, request mode, set mode, request error, get TOC (selecting the single- or high-density area), request session, open tray, play, seek, scan, read (by frame address or MSF, with sector-type and header / subheader / data / error-field selection), read with pre-seek, get subcode. | R5 pp. 39–75 | `official` |
| The boot ROM issues `70` and `71` for the disc check. | [Boot ROM 1.01d observation](../../unknowns/U-5260-dc-gdrom-disc-check-packets.md) | `single-source` for this revision, hardware payload `unknown` |
| Data moves by PIO or G1 DMA. The drive raises an external interrupt. Sega specifies 4× in the normal area, 6–12× at 2,000 rpm in the high-density area and at most 250 ms for one-third-stroke access. | R3 §4.1.1, R5 | `official`, seek curve and spin-up time `unknown` (U-5261) |
| The GD-ROM drive sends 44.1 kHz CD-DA to AICA over a digital link clocked at 48 times the sample rate. The drive also supplies the 33.8688 MHz audio clock. | R3 §4.1.1 p. 218, R17 p. 7-2 | `official` |
| MIL-CD: a multi-session CD-ROM XA disc whose second session holds a data track with a boot sector; consoles made before the last boot ROM revisions boot it, descrambling the boot file from a documented pseudo-random block permutation. It is the format homebrew uses. | R9, R10 | `consensus` |
| Image formats that keep the high-density area: GDI (a text track list with per-track raw 2352-byte or 2048-byte files), CHD with the GD-ROM track metadata, and the Redump multi-file cue sheet with its area remarks. CDI (and plain cue / bin, or CCD) holds MIL-CD and other CD-R images. | R14 | `consensus` |

`top-disc` models a disc as one timeline of 75 Hz frames with sessions, tracks and indices. To add: (1) a density-area notion (an area has its own TOC, lead-in and lead-out; frame numbering continues at 45 150), so the layout becomes areas containing sessions; (2) the length limit must admit 549 150 frames; (3) a media-kind tag (CD, GD-ROM) because the drive reports it; (4) the GDI, GD-ROM CHD and CDI importers on the host side; (5) sector evidence for the security ring is not needed: no image format carries it and the drive model answers the check at command level. Plan group GD.

## Boot ROM and flash ROM

Both are required. The boot ROM (2 MiB) holds the start-up animation, the system menu, the disc check and the system calls that programs reach through vectors in low RAM (GD-ROM, flash, font, miscellaneous). No free replacement of it exists that boots retail discs; the emulators that run without it replace the system calls with host code, which the owner's rule excludes. The family generates the flash image for the selected region (plan D11).

R9 lists 256K for flash. R3 §4.1.3 specifies the 128 KiB visible to
software. [U-5282](../../unknowns/U-5282-dc-flash-factory-partition.md)
records the upper-half mapping of a 256 KiB part and the layout check
against one image. In address order the partitions are as follows
(R11 for IDs and sizes, [flash image layout](../../../crates/top-dc/src/flash_image.rs)
and U-5282 for offsets, `consensus`).

| Offset | ID | KiB | Use |
| --- | ---: | ---: | --- |
| `00000` | 4 | 64 | Block storage |
| `10000` | 3 | 32 | Game settings |
| `18000` | 1 | 8 | Reserved |
| `1A000` | 0 | 8 | Factory records including region, language and broadcast standard |
| `1C000` | 2 | 16 | Block storage including system settings (block 5) and network settings |

Known boot ROM revisions (`consensus`, R10): 1.004 (first Japanese consoles), 1.01c, 1.01d (the common one, all regions), 1.01e, 1.022 (last consoles, without MIL-CD boot). Region is not in the boot ROM but in the flash. The SHA-1 of a revision is pinned in `crates/top-dc/src/firmware.rs` once an image of it was identified in the project's firmware pool. That is 1.01d so far; the others stay open in U-5281.

## Maple bus and its devices

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Four ports, each with two half-duplex signal lines, up to 2 Mbit/s. Software or V-blank starts DMA from a table in system RAM. | R3 §5.1.1 pp. 242–243 | `official` |
| The DMA instruction uses bit 31 for end, 17–16 for port, 10–8 for pattern and 7–0 for frame words minus one. A normal entry (0) has a receive address and the frame. Gun (2), reset (3), gun return (4) and wait (7) ignore length. Gun requires end. | R3 §5.1.1 | `official` |
| The four header bytes in SH-4 memory are command, destination, source and payload word count (0–255). Addresses use bits 7–6 for port, bit 5 for the main device and bits 4–0 for expansion sockets. The host clears all six low bits. | R4 §§3.2.1–4, FT0 §5.1 | `official` |
| Codes 1–4 request status, request all status, reset and shut down. Replies 5–8 carry status, all status, acknowledgement or data. Codes 9–14 get condition, get media info, read a block, write a block, get last error and set condition. | R4 §6.1 | `official` |
| Command 13 (`0D`, called block sync in R11) checks the preceding storage operation at the given partition and block. The reply is acknowledgement or file error. [R9](https://mc.pp.se/dc/maplebus.html) skips 13. | R4 §6.1.13 and FT1 §4.1.4 | `official` |
| Error codes `FE`, `FD`, `FC`, `FB` mean unsupported function, unknown command, resend and file error. Holly stores `FFFFFFFF` on timeout and `FFFFFF00` on parity failure. Neither word is a peripheral reply. | R4 §6.2, R3 §5.1.1 | `official` |
| Function bits 0–9 select controller, storage, LCD, timer, audio input, AR gun, keyboard, light gun, vibration and pointing. The individual FT7–FT9 specifications assign bits still reserved in rev. 0.82 fig. 3-15. | R4 §3.6 and FT0–FT9 device IDs | `official` |
| Fixed status is 112 bytes. A 32-bit mask and three definition words (highest function bit first) precede the area and direction bytes, 30-byte name, 60-byte licence and two 16-bit currents in 0.1 mA units. | R4 §§6.1.5–6, 7.2 | `official` for layout, current byte order open in U-5274 |
| The standard controller: digital pad, A B X Y Start (C, Z, D and a second pad exist in the condition format), two analogue triggers and one analogue stick, two expansion sockets. | R4 | `official` |
| The light gun does not report a position through Maple: Holly latches the beam position (SPG_TRIGGER_POS) when the gun's light sensor fires. | R3, R4 | `official` |

Devices by priority: (1) controller; (2) Visual Memory as storage + LCD + clock; (3) vibration pack; (4) keyboard; (5) mouse; (6) light gun; (7) arcade stick and the twin stick (controller function with other masks); (8) fishing controller and maracas controller (controller function with analogue axes used differently; the maracas' position sensor bar is part of the condition data; details `unknown`, U-5272); (9) microphone, racing wheel, camera (later).

### Visual Memory unit

A small computer of its own: a Sanyo LC86K87 8-bit processor (the LC86000 instruction set) with a 16 KiB internal program ROM, 128 KiB of flash (256 blocks of 512 bytes, 200 for files), a 48 x 32 monochrome LCD with four icons, a piezo sounder, eight buttons, a 32.768 kHz watch crystal plus an RC oscillator and, when docked, a faster ceramic clock; two CR2032 cells (`consensus`, R8, R9). Docked in a controller it answers the Maple storage, LCD and timer functions; undocked it runs the mini-game stored in its flash, and two units connect head to head through the same connector.

Plan: the Maple-side device (storage, LCD image, clock, beeper) is modelled first at the protocol level, because every save needs it and its replies are documented in R4. The standalone computer (processor, its ROM by SHA-1, the LCD as a second screen, buttons, the unit-to-unit link) is a later part that plugs into the same flash image. Whether the docked replies come from the unit's own firmware (so that a protocol-level model can differ from a real unit in timing or corner cases) is `unknown`, U-5270.

## Modem, broadband adapter, serial port

- **Modem** (33.6 kbit/s in Japan and PAL regions, 56 kbit/s in North America): a removable module on the G2 bus at 0x00600000 with a Rockwell / Conexant data pump whose registers are documented by its maker (R12) (`consensus`). Modelling it needs a line peer; plan group NET, late.
- **Broadband adapter** (10/100 Mbit, Realtek RTL8139C behind a small PCI bridge at 0x01001400) and the Japanese **LAN adapter** (10 Mbit, Fujitsu MB86967) (`consensus`, R11, R12). Late; a frame-level host bridge.
- **Serial port:** the rear connector carries the SH-4's SCIF (transmit, receive, RTS, CTS, 3.3 V levels) (`consensus`, R9, R15). This is where the console-to-console cable and the handheld link cable of R15 attach. The handheld side of that cable is already specified in this repository as a serial endpoint at 19 200 bit/s 8N1 with RTS / CTS; the mid-cable box only shifts levels. So the link is: SCIF pins of `top-sh7750` → a serial connection point on the Dreamcast board → the bench (ADR-0040) → the other machine's serial endpoint. No Maple involvement. Plan group LINK.

## Windows CE titles

A Windows CE title carries the operating system on its disc and boots like any other: the boot file is an SH-4 program (`consensus`, R10). They are ordinary programs in every respect but one: they use the MMU fully (address translation with TLB-miss exceptions, several address spaces), which most other titles do not. So they need no special support, only a complete MMU in the Exact engine and a translation-aware block cache in the fast engines. About 50 to 80 retail titles (`secondary`).

## Models, regions and library

- Consoles: HKT-3000 (Japan), HKT-3020 (North America), HKT-3030 (PAL). Board revisions VA0, VA1 (the common one), VA2 (late; different flash and no MIL-CD boot on the last units) (`consensus`, R10). Development units and the arcade relatives are out of scope.
- Region: area symbols J, U, E checked by the boot ROM against the flash; broadcast standard NTSC or PAL (several PAL variants) in the flash.
- Library: about 620 retail titles in all regions together (`secondary`, R10), plus a large homebrew library on MIL-CD.
- Special hardware some titles need: light gun, keyboard, mouse, microphone, maracas, fishing controller, twin stick, racing wheel, arcade stick, vibration pack, modem or broadband adapter, VGA cable (and titles that refuse it), the handheld link cable, the console-to-console serial cable, a camera (Japan), more than one Visual Memory.

## What TopEmu already has

| Crate | Use for this system |
| --- | --- |
| `top-sh7604` | Reference for crate shape; candidate donor of the integer-subset semantics and the lockstep tools (`top-sh2-lockstep`, `top-sh2-reference`). Not the processor. |
| `top-arm` (`armv3` module) | The AICA's ARM7DI as a little-endian `ARMv3` variant. |
| `top-disc` | Disc timeline, sessions, tracks, Mode 1 checks, ISO 9660. Needs the GD-ROM additions above. |
| `top-state`, `top-state-derive` | Savestate structures. |
| `top-time`, `top-bus` | Time domains and the bus contract. |
| `top-audio`, `top-gfx`, `top-gfx-gl`, `top-shader` | Audio output; presentation; the 3D draw path contract and the frame comparison tool. |
| `top-gfx-metal` | PowerVR2 pictures on a Metal device, equal to `top-pvr2`. |
| `top-cart` | Not used (no cartridge), unless the flash and VMU images are treated as media parts there. |
| `top-ngp` serial endpoint (#1194) | The other end of the handheld link. |
| `top-host-api`, `top-session`, `top-machine-a8` (pattern) | Machine assembly and debugger extension pattern. |

New: the SH-4, Holly (CORE, tile accelerator, system bus), the AICA, the GD-ROM drive, Maple and its devices, the Visual Memory processor, the flash ROM, the modem and network adapters.

## Test programs

The [Dreamcast test program census](test-programs.md) (R-08, #2930) lists
the pinned sources, licences, build steps and evidence to record for each
test. It distinguishes SH-4 vectors generated by an emulator, programs with
built-in checks and demonstrations that need a console capture.

## Reference emulator candidates

The original survey used documentation. [R-03](pvr2.md) records the source revisions used for pictures and timing under [ADR-0060](../../adr/0060-dreamcast-family.md).

| Emulator | Licence | Trusted for |
| --- | --- | --- |
| Flycast | GPL-2.0 | Compatibility, Windows CE titles, peripherals and timing. The picture reference is `refsw-offline` with precedence given to R3. |
| MAME (console driver) | BSD-3-Clause / GPL-2.0+ per file | Low-level modelling of the drive and the AICA; slow; the second opinion. |
| WashingtonDC | GPL-3.0 | Written for low-level accuracy with hardware tests; development stopped; divergence arbiter where it runs the title. |
| Deecy | MIT (to verify) | Recent, with an SH-4 recompiler and a modern GPU renderer; a design reference for the fast engines. |
| redream, Demul | closed | Behavioural comparison only (pictures, compatibility lists). |

## Open questions

Each has an unknown file in U-5200..U-5299 unless the item says otherwise.

1. Bit results of FSCA and FSRRA (U-5201); of FIPR, FTRV and denormal handling (U-5205); undefined FPU encodings (U-5202); the state after an exception raised while exceptions are blocked (U-5200); the SH7091's version register and its differences from the SH7750 (U-5203).
2. SH-4 timing detail a game can observe: cache-miss and store-queue timing, the bus cost of each area as configured by the boot ROM (U-5204).
3. Open PowerVR2 questions include the internal precision of depth and colour (U-5223), mip level selection and bump maps (U-5239), exclusion volumes and depth after sorting (U-5240), fog interpolation, the dither pattern, scaler rounding and the last-tile artefact (U-5227), and reset values and reserved bits of the register block (U-5220).
4. Tile accelerator limits: illegal parameters and object-list overflow (U-5224), an undocumented object-list entry code (U-5225), the timing of the channel-2 and sort DMA (U-5226).
5. Render time: how long a render takes, which decides when the end-of-render interrupts arrive (U-5228).
6. The ARM7DI clock and the instruction timing as seen through the AICA (U-5250).
7. AICA envelope and filter curves and the ADPCM step rule beyond the register description (U-5252).
8. Disc-check flags and reply variability (U-5260), drive timing (U-5261), identity and session replies (U-5262), unit attention and refusals (U-5263), PIO block boundaries (U-5264) and Mode 2 padding (U-5265).
9. Whether a protocol-level Visual Memory is indistinguishable from the docked unit (U-5270); Maple frame timing and V-blank overrun (U-5271); the special controllers' condition formats (U-5272).
10. The exact ratio of the clock generator that makes the processor clock (U-5280).
11. The hashes of the boot ROM revisions other than 1.01d (U-5281); the flash factory partition fields beyond region, language and broadcast (U-5282); the extent of the area images and unmapped reads (U-5283).
12. The modem line model and what a title needs from a network peer (U-5290, not filed yet: no code meets it).
