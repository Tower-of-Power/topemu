<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Dreamcast: hardware research

- **Date:** 2026-12-23
- **Status:** research note for a system that has no code yet. The plan built on it is [plan.md](plan.md).
- **Scope:** the Dreamcast console only. The arcade boards built from the same chips (NAOMI, NAOMI 2, Atomiswave and the others) are out of scope by owner decision; the chip crates do not prevent them.
- **Unknown range:** U-5200..U-5299. Sub-ranges: 5200..5219 SH-4, 5220..5249 Holly and PowerVR2, 5250..5259 AICA, 5260..5269 GD-ROM, 5270..5279 Maple and its devices, 5280..5289 boot ROM, flash and board, 5290..5299 network and link.

**Provenance.** Written from documentation-class sources only: the Hitachi / Renesas SH7750 manuals, Sega's developer documentation for the console, the ARM and Sanyo datasheets, public hardware wikis and reverse-engineering write-ups, and the documentation of test programs. The author did not open the source code of any emulator, any vendor source, or a disassembly of any firmware. The run that produced this note was one hour long: most of it was written from the author's recollection of those documents and was not re-read against them in the session. Such claims are marked `recalled`; a later research ticket (group R of the plan) re-reads each table against its document before code depends on it.

**Checked against R3 (2026-12-24).** The full text of R3 was read for the memory map, the CORE, tile accelerator, Maple, GD-ROM and AICA registers and the control pad. The rows marked `official` for R3 agree with it. Corrected in the crates: the boot and flash ROM have no image in the upper half of area 0; the reset values of `SPG_CONTROL`, `Y_COEFF`, `FB_BURSTCTRL` and the three `SDRAM` registers; `SPG_TRIGGER_POS` is read only; the bank bit field of `TEXT_CONTROL` has five bits.

**Checked after writing (2026-12-23).** The following were compared with the public pages of R9 after this note and the skeleton crates were written, and agree: the eight 64 MiB areas and what each holds; the Maple frame header, address bits, command codes 1 to 12 and 14 with the five error replies, the ten function codes, the 112-byte device status block; the controller condition bytes and button bits; the sync totals (H 857 / V 524 for NTSC and VGA, H 863 / V 624 for PAL, as count minus one); the cable select pins on port bits 9 and 8; the 3.3 V serial levels with RTS / CTS. One conflict was found: R9's memory page gives the flash ROM as 256K, where this note says 128 KiB (the size programs see through the five partitions); see U-5282. Not found on the pages read, so still `recalled` and attributed to R11 rather than R9: the flash partition layout, the real-time clock registers and epoch, Maple command 13, the bit positions of the Maple command table entry. R9's GD-ROM page describes the disc areas and their sizes (about 35 MB in 4 minutes, about 1 GB in 112 minutes), no register or command.

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): `official` (manufacturer document), `consensus` (several independent secondary sources agree), `secondary` (one secondary source), `recalled` (see above; the level the document would give is named after it), `unknown`.

## References

| # | Source |
| --- | --- |
| R1 | Hitachi / Renesas, *SH7750, SH7750S, SH7750R Group Hardware Manual* (REJ09B0366): sections 2 (programming model), 3 (MMU), 4 (caches and store queues), 5 (exceptions), 6 (FPU), 10 (clock oscillation circuits), 12 (TMU), 13 (BSC), 14 (DMAC), 15 (SCI), 16 (SCIF), 19 (INTC), appendix A (address list). |
| R2 | Hitachi / Renesas, *SH-4 Software Manual* (REJ09B0318, earlier ADE-602-156): sections 7 (instruction set), 8 (pipelining, issue rates and latencies), 9 (instruction descriptions). |
| R3 | Sega, *Dreamcast / Dev.Box System Architecture* (developer documentation, 1999): chapter 2 (system mapping, interrupts, DMA, Maple, G1, G2), chapter 3 (CORE, tile accelerator, parameter formats, registers), chapter 4 (peripheral device specification). |
| R4 | Sega, *Maple Bus Specification* and the per-function device specifications (controller, storage, LCD, timer, vibration, keyboard, pointing, gun), developer documentation. |
| R5 | Sega, *GD-ROM Protocol SPI (Sega Packet Interface) Specifications*, version 1.30, 12 January 1999, <https://segaretro.org/images/7/72/Cdif131e.pdf> (read in full 2026-12-24), and *GD-ROM Format Basic Specifications*, developer documentation. |
| R6 | Yamaha, *AICA (XG) sound LSI specification* as distributed in Sega's developer documentation: register map, slot parameters, DSP, timers and interrupts. |
| R7 | ARM Ltd, *ARM7DI Data Sheet* (ARM DDI 0027): programmer's model (26-bit modes absent, 32-bit program and data space, `ARMv3` instruction set), signal and cycle descriptions. |
| R8 | Sanyo, *LC86K87 / LC868700 series* 8-bit microcontroller datasheet and instruction manual (the processor of the Visual Memory unit). |
| R9 | Marcus Comstedt, "Dreamcast Programming" pages, <https://mc.pp.se/dc/>: memory map, Maple bus, serial port, GD-ROM and IP.BIN, VMU hardware and flash layout, video cable sensing, MIL-CD scrambling. |
| R10 | Sega Retro, "Sega Dreamcast/Technical specifications", "Sega Dreamcast/Hardware revisions", "GD-ROM", "MIL-CD", "Visual Memory Unit"; Wikipedia, "Dreamcast", "GD-ROM", "PowerVR", "AICA"; dreamcast.wiki hardware pages. |
| R11 | KallistiOS documentation (the homebrew system library's manual and hardware notes; documentation, not an emulator). |
| R12 | Realtek, *RTL8139C(L) datasheet*; Conexant / Rockwell *RCVDL56ACF / L3x* soft-modem data pump documentation; Fujitsu *MB86967* datasheet (Japanese 10 Mbit LAN adapter). |
| R13 | ECMA-130 (CD-ROM), IEC 60908 (CD-DA and subcode), ISO 9660. |
| R14 | Redump "Dreamcast dumping guide" and the MAME CHD metadata documentation (image formats that keep the high-density area). |
| R15 | [The NGPC to Dreamcast link cable note](../ngp-dreamcast-link.md) of this repository. |
| R16 | Flycast, WashingtonDC, MAME, Deecy and redream user documentation and compatibility notes (named as references only; no source read). |

## Processor

[R-02](sh4.md) pairs the [234 instruction forms and timings](sh4-timing.tsv)
with the decoder and records [exception priorities](sh4-exceptions.tsv).
The notes identify the manual editions, the two extra decoder entries and
the limits of the guarantees for undefined FPU words.

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Hitachi SH7091 (HD6417091), an SH-4 of the SH7750 group in a Sega-specific package. Little-endian on this board. | R3 ch. 1, R10 | `consensus` |
| Clocks, as printed: CPU core 200 MHz, bus 100 MHz, peripheral module clock 50 MHz (the manual's frequency mode with ratios 1 : 1/2 : 1/4). | R1 s. 10, R3 ch. 2 | `official` |
| The CPU core runs at 199.5 MHz ([ADR-0060](../../adr/0060-dreamcast-family.md) §2): a clock generator makes its input clock from a 13.5 MHz crystal, and the processor multiplies it by 6. | service manual (crystal), two measurements on consoles (rate) | `inferred`; U-5280 |
| Two-way issue with five or six basic stages and 16-bit instructions. | R2 §7.1 p143, [R-02](sh4.md) H §8.1 pp231–232 | `official` |
| Register model: R0..R15 with R0..R7 banked twice (SR.RB), SR, SSR, SPC, GBR, VBR, SGR, DBR, MACH, MACL, PR, PC; FPU with FPSCR, FPUL and two banks of 16 single registers (FR / XF) that pair into 8 doubles (DR / XD) each; FPSCR.FR swaps the banks, FPSCR.SZ selects 64-bit FMOV, FPSCR.PR selects precision. | R1 s. 2, R2 s. 2 | `official` |
| FIPR computes a four-element inner product and FTRV multiplies a 4×4 matrix by a vector. FSCA and FSRRA are absent from the editions checked in R-02. | R2 §§9.31, 9.47 pp270, 306, [R-02](sh4.md) | `official` for FIPR and FTRV, exact results open in U-5205. FSCA and FSRRA remain U-5201 and U-5203. |
| MMU: 64-entry fully associative unified TLB and 4-entry instruction TLB, page sizes 1 KiB, 4 KiB, 64 KiB, 1 MiB, address-space identifier of 8 bits, single and multiple virtual memory modes. | R1 s. 3 | `official` |
| Caches: 8 KiB instruction, 16 KiB operand, direct mapped, 32-byte lines; operand cache index mode and RAM mode; two 32-byte store queues at 0xE0000000..0xE3FFFFFF written back by PREF, with the target area taken from QACR0 / QACR1. | R1 s. 4 | `official` |
| Exceptions: reset vector 0xA0000000; general exceptions at VBR + 0x100, TLB misses at VBR + 0x400, interrupts at VBR + 0x600; cause codes in EXPEVT and INTEVT; TRAPA code in TRA. | R1 s. 5 | `official` |
| On-chip modules used by the console: TMU (three 32-bit down counters on the module clock divided by 4, 16, 64, 256 or 1024), DMAC (four channels; channel 2 is tied to the tile accelerator path, channel 0 to nothing visible), SCIF (rear serial connector), SCI (unused pins), INTC, RTC (not battery-backed on this board; the console clock is in the AICA), BSC (area wait and refresh settings; PDTRA general port reads the video cable), UBC, CPG / watchdog. | R1, R3 ch. 2, R9 | `recalled` (`official` for modules, `consensus` for wiring) |
| The SH-4 instruction set contains every SH-2 instruction with the same encoding; SH-4 adds the FPU set, the banked-register and MMU control forms, PREF, MOVCA.L, the cache-block operations, SHAD / SHLD, and removes nothing. | R2 s. 7 | `recalled` (`official`) |

### What `top-sh7604` can share, and what it cannot

- **Can share:** the 16-bit encoding and the field extraction helpers (`n`, `m`, `d4`, `d8`, `d12`, `i8`); the semantics of the integer subset (about 140 encodings: moves, arithmetic, logic, shifts, branches with delay slots, MAC with saturation, DIV0S / DIV0U / DIV1, TAS, the T-bit rules); the disassembler mnemonics of that subset; the test-vector format of the SH-2 lockstep tools.
- **Cannot share:** the pipeline and timing model (SH-2: five stages, one instruction at a time, bus-cycle exact against a 32X; SH-4: two-way superscalar with issue groups); exceptions (SH-2 stacks PC and SR and reads a vector table; SH-4 saves into SSR / SPC / SGR and jumps to fixed offsets from VBR); the privileged state and register banks; the FPU; the MMU, caches and store queues; the on-chip modules (the SH7604's FRT, WDT, DIVU, DMAC and SCI are different blocks from the SH7750's TMU, DMAC, SCIF and INTC).
- **Recommendation:** a new crate for the SH-4. The integer semantics move to a small shared module only if it can be done without changing `top-sh7604` behaviour or speed (the 32X speed work depends on that crate's exact shape); otherwise the SH-4 crate carries its own copy written from R2. Decision D2 of the plan.

## Holly: PowerVR2 CORE and tile accelerator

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
| The documents give formulas for the pipeline but not every rounding step: texel address rounding, filter weights, the precision of colour interpolation and of 1/w, the order of the per-pixel translucent sort for equal depths, and the fog table interpolation are not fully specified. | R3 ch. 3 | `unknown`: U-5222, U-5223, U-5227; the reference renderer is the contract (owner rule) |
| The register block is at 0x005F8000 (documented offsets: identification, reset, start render, parameter and region bases, frame-buffer read and write control, clipping, culling and perpendicular thresholds, background plane, fog, sync generator, video output, scaler, palette control, tile accelerator bases, limits, allocation control and list initialisation), the fog table at +0x200, the object-list pointer table at +0x600 and the palette RAM at +0x1000. | R3 ch. 3 | `official` |

### Frame-buffer scaling (PVR-22)

R3 §§3.4.11–12 and §8.4.2 (pp. 127–131, 361) settle the filter weights left open in U-5227. `Y_COEFF` gives the two outer lines a common weight and the centre line its own. The example `0x8040` means 1/4, 1/2, 1/4. The scaler works on writes, including writes to a texture. Interlaced display reads either alternate lines from one filtered image (type A) or a compact field drawn at half height (type B). Confidence is high for the registers and field selection. For type A, figure 3-34 shows 479 complete lines from 480 at step `0x401`, while the text rounds to 480. The [renderer](../../../crates/top-pvr2/src/scale.rs) follows the figure (medium confidence).

### Video timing

All three outputs derive from a 27 MHz video clock; the pixel clock is 13.5 MHz for 15 kHz modes and 27 MHz for the 31 kHz mode (`recalled`, R3 ch. 3 and R9; the divider wiring is `consensus`).

| Mode | Pixel clock | Clocks per line | Line rate | Lines per frame | Field / frame rate |
| --- | --- | --- | --- | --- | --- |
| NTSC interlaced | 13.5 MHz | 858 | 15 734.27 Hz (13 500 000 / 858) | 525 (262.5 per field) | 59.94 Hz (exactly 13 500 000 / (858 x 262.5)) |
| NTSC non-interlaced | 13.5 MHz | 858 | same | 263 per field as programmed (SPG_LOAD) | about 59.83 Hz |
| PAL interlaced | 13.5 MHz | 864 | 15 625 Hz | 625 (312.5 per field) | 50 Hz |
| VGA (31 kHz, progressive) | 27 MHz | 858 | 31 468.53 Hz | 525 | 59.94 Hz |

The line and frame totals are register values (SPG_LOAD, SPG_HBLANK, SPG_VBLANK, SPG_WIDTH, SPG_CONTROL), so the table is the boot ROM's programming, not a hardware limit (`official`, R3 s. 3.1.3). The interrupt positions (SPG_HBLANK_INT, SPG_VBLANK_INT) are programmable. The cable type is read by the program from two bits of the SH-4 general port (PDTRA bits 9..8: 0 = VGA, 2 = RGB, 3 = composite / S-video) (`consensus`, R9). PAL consoles offer a 60 Hz option per title. Some titles refuse the VGA cable.

## System bus

| Block | Address | Notes | Confidence |
| --- | --- | --- | --- |
| Boot ROM | 0x00000000, 2 MiB | Mask ROM. | `consensus` R3, R9 |
| Flash ROM | 0x00200000, 128 KiB | Five partitions: factory (region, language, broadcast standard, serial), reserved, game settings, system settings (date offset, language, audio), block-allocated settings (network provider data). JEDEC command sequences for program and erase. | `consensus` R9, R11 |
| System bus registers | 0x005F6800 | Channel-2 DMA and sort DMA; interrupt status at +0x100 (normal, external, error) and three mask sets for SH-4 interrupt levels 2, 4 and 6. | `official` R3 ch. 2 |
| Maple | 0x005F6C00 | DMA command table address, trigger select (software or V-blank), enable, start, system control (timeout, clock). | `official` R3 ch. 2 |
| G1: GD-ROM | 0x005F7000 | ATA task file at +0x80..+0x9C, alternate status at +0x18; G1 DMA registers and the ROM / flash access timing at +0x400. | `official` R3, R5 |
| G2 control | 0x005F7800 | Four DMA channels (AICA, external 1, external 2, device), suspend, trigger select, timing. | `official` R3 ch. 2 |
| PowerVR DMA control | 0x005F7C00 | | `official` R3 |
| CORE | 0x005F8000 | See above. | `official` R3 |
| Modem | 0x00600000 | On G2. | `consensus` R9 |
| AICA registers | 0x00700000 | RTC at 0x00710000; wave memory 2 MiB at 0x00800000. | `official` R3, R6 |
| G2 expansion | 0x01000000, 0x14000000 | The broadband adapter's bridge appears at 0x01001400. | `consensus` R9, R11 |
| Texture memory | 0x04000000 / 0x05000000 | 8 MiB. | `official` R3 |
| Main RAM | 0x0C000000 | 16 MiB, mirrored through 0x0FFFFFFF. | `official` R3 |
| Tile accelerator | 0x10000000 | Parameter input, YUV converter at +0x800000, direct texture path at 0x11000000. | `official` R3 |

Interrupts: Holly presents three encoded levels to the SH-4's IRL pins. A normal, external or error source reaches a level when its bit is set in that level's mask: level 6 arrives as INTEVT 0x320, level 4 as 0x360, level 2 as 0x3A0 (`official`: R1 s. 19 for the codes, R3 s. 2.2.3 for the levels). The normal sources include: end of render (video, ISP, TSP), V-blank in and out, H-blank, end of YUV conversion, end of each of the five lists, Maple DMA end and V-blank overrun, GD-ROM DMA end, AICA DMA end, the two external G2 DMA ends, device DMA end, channel-2 DMA end, sort DMA end. The external sources are the GD-ROM drive, the AICA, the modem and the expansion device. Error sources include illegal parameter, object-list and ISP limit overruns, and DMA illegal-address and overrun conditions.

## AICA

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Yamaha AICA: 64 channels, each 16-bit PCM, 8-bit PCM or 4-bit Yamaha ADPCM (also a long-stream ADPCM mode), with loop, pitch (octave and 10-bit fraction), a four-phase envelope, a low-pass filter envelope, LFO for pitch and amplitude, pan and two send levels; output at 44 100 Hz. | R6 | `official` |
| A DSP with a 128-step microprogram, coefficient and address tables, 16 mix inputs and 16 effect outputs, working on a ring buffer in wave memory. It descends from the Saturn sound chip's DSP with differences in the tables. | R6 | `official` for the sizes; the descent `recalled` |
| Sound processor: an ARM7DI core (`ARMv3` instruction set: no Thumb, no long multiply; 32-bit address space; little-endian here) with 2 MiB of wave memory as its whole address space plus the AICA registers at 0x00800000 of its own map. Held in reset by a register bit the SH-4 controls. | R6, R7 | `consensus`; the core variant is `official` in R7 |
| Clock: the audio master clock is 33.8688 MHz (768 x 44 100 Hz). The ARM clock derived from it is not stated in the documents read. | R6, R10 | 33.8688 MHz `consensus`; ARM rate `unknown`, U-5250 |
| Three timers, interrupt registers for the ARM (level-encoded FIQ with a cause code) and for the SH-4 (the external interrupt above), the CD-DA input mix from the GD-ROM drive (digital), and the MIDI pins. | R6 | `official` |
| Real-time clock: a 32-bit seconds counter (two 16-bit halves and a write-enable register) at 0x00710000, battery-backed, counting from 1950-01-01. | R9 | `consensus` |

`top-arm` today holds the ARM7TDMI-S (`ARMv4T`) and the `armv3` module of the 3DO's ARM60 (big-endian). The ARM7DI is `ARMv3` and little-endian, the same shape as the little-endian `ARMv3` variant that module already reserves for another user. So the sound processor is a variant of the existing `armv3` module, not a new core. To check when implementing: the ARM7DI has the debug and ICE extensions (D, I) that no program can see; data-abort and address-exception behaviour on this board (no MMU, nothing aborts) is unknown U-5251.

## GD-ROM

| Fact | Evidence | Confidence |
| --- | --- | --- |
| A GD-ROM has three areas: a single-density area readable by any CD drive (session 1: one data track with a warning, one audio track), a security ring, and a high-density area that starts at logical block 45 000 (frame address 45 150) and holds about 1 GB (up to 549 150 frames). The high-density area has its own table of contents: track 3 is data, further tracks are data or CD-DA, the last track is data. | R5, R9, R10 | `consensus` |
| The boot sector ("IP.BIN") is the first 16 sectors of the first high-density data track: a header with hardware and maker identifiers, product number and version, area symbols (J, U, E), peripheral support flags, the boot file name, followed by the licence screen code and bootstrap. | R5, R9 | `consensus` |
| The drive is an ATA packet device with its own 12-byte packet set (Sega Packet Interface): test unit, request status, request mode, set mode, request error, get TOC (selecting the single- or high-density area), request session, open tray, play, seek, scan, read (by frame address or MSF, with sector-type and header / subheader / data / error-field selection), read with pre-seek, get subcode. A further vendor command pair is used by the boot ROM's disc check. | R5 | `official`; the check commands are `unknown`, U-5260 |
| Data moves by PIO through the data register or by G1 DMA into main memory; the drive raises the external interrupt. Constant angular velocity, nominally 12x at the edge. Seek and spin-up times are not documented. | R5, R10 | `consensus`; timing `unknown`, U-5261 |
| CD-DA is delivered digitally to the AICA. | R6 | `recalled` |
| MIL-CD: a multi-session CD-ROM XA disc whose second session holds a data track with a boot sector; consoles made before the last boot ROM revisions boot it, descrambling the boot file from a documented pseudo-random block permutation. It is the format homebrew uses. | R9, R10 | `consensus` |
| Image formats that keep the high-density area: GDI (a text track list with per-track raw 2352-byte or 2048-byte files), CHD with the GD-ROM track metadata, and the Redump multi-file cue sheet with its area remarks. CDI (and plain cue / bin, or CCD) holds MIL-CD and other CD-R images. | R14 | `consensus` |

`top-disc` models a disc as one timeline of 75 Hz frames with sessions, tracks and indices. To add: (1) a density-area notion (an area has its own TOC, lead-in and lead-out; frame numbering continues at 45 150), so the layout becomes areas containing sessions; (2) the length limit must admit 549 150 frames; (3) a media-kind tag (CD, GD-ROM) because the drive reports it; (4) the GDI, GD-ROM CHD and CDI importers on the host side; (5) sector evidence for the security ring is not needed: no image format carries it and the drive model answers the check at command level. Plan group GD.

## Boot ROM and flash ROM

Both are required. The boot ROM (2 MiB) holds the start-up animation, the system menu, the disc check and the system calls that programs reach through vectors in low RAM (GD-ROM, flash, font, miscellaneous). No free replacement of it exists that boots retail discs; the emulators that run without it replace the system calls with host code, which the owner's rule excludes. The flash ROM (128 KiB) holds the console region, language and broadcast standard in its factory partition and the user's settings; a blank image is not accepted by the boot ROM, so the family builds a valid image for the chosen region (its layout is documented in R9 and R11) instead of asking for a dump. Decision D11 of the plan.

Known boot ROM revisions (`consensus`, R10): 1.004 (first Japanese consoles), 1.01c, 1.01d (the common one, all regions), 1.01e, 1.022 (last consoles, without MIL-CD boot). Region is not in the boot ROM but in the flash. The SHA-1 of a revision is pinned in `crates/top-dc/src/firmware.rs` once an image of it was identified in the project's firmware pool. That is 1.01d so far; the others stay open in U-5281.

## Maple bus and its devices

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Four ports. A serial two-wire bus at about 2 Mbit/s; Holly sends and receives whole frames by DMA from a command table in main memory, triggered by software or at V-blank. | R3 ch. 2, R4 | `official` |
| A frame is a 4-byte header (command, recipient address, sender address, count of additional 32-bit words) and the payload. An address has the port in bits 7..6, the main device in bit 5 and up to five expansion sockets in bits 4..0. | R4 | `official` |
| Commands: device request, all status request, reset, shutdown, device status (reply), all status (reply), acknowledge, data transfer, get condition, get media information, block read, block write, get last error, set condition, and the negative replies (no response, function not supported, unknown command, request resend, file error). | R4 | `recalled` (`official`) |
| Function codes are single bits of a 32-bit word: controller, storage, LCD, timer, audio input, AR gun, keyboard, gun, vibration, pointing; the device status carries three function definition words, the area code, the connector direction, two 30-character strings and the standby and maximum current. | R4 | `recalled` (`official`) |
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
| `top-audio`, `top-gfx`, `top-gfx-gl`, `top-shader` | Audio output; presentation. A Metal backend and a 3D draw path do not exist (KERNEL-GAP). |
| `top-cart` | Not used (no cartridge), unless the flash and VMU images are treated as media parts there. |
| `top-ngp` serial endpoint (#1194) | The other end of the handheld link. |
| `top-host-api`, `top-session`, `top-machine-a8` (pattern) | Machine assembly and debugger extension pattern. |

New: the SH-4, Holly (CORE, tile accelerator, system bus), the AICA, the GD-ROM drive, Maple and its devices, the Visual Memory processor, the flash ROM, the modem and network adapters.

## Test programs

| Suite | What it covers | Licence | Confidence |
| --- | --- | --- | --- |
| SingleStepTests `sh4` | Per-instruction JSON vectors for the SH-4 (state before and after, bus activity). | MIT (its `LICENSE`). Made with the interpreter of an emulator, not on a console; no exceptions, no MACL, MACH or PREF. | `secondary` |
| `arm7wrestler` Dreamcast port | The ARM instruction test run on the AICA's processor. | To verify. | `secondary` |
| KallistiOS examples and tests | PowerVR lists, modifier volumes, texture formats, Maple devices, the sound driver, network. Programs, not pass / fail suites: each needs a reference picture. | KOS licence (BSD-like) for the library and its own examples. | `consensus` |
| 240p Test Suite, Dreamcast version | Video modes, cable types, geometry, audio sync. | GPL-2.0. | `consensus` |
| Hardware test programs published with emulator projects (timer, interrupt, cache, store-queue and tile accelerator probes) | Named in the projects' documentation; results recorded from real consoles exist for some. | Per project; to verify before use, never committed. | `secondary` |
| Our own | SH-4 decode and FPU vectors derived from R2; tile accelerator and region array fixtures built from R3; AICA slot fixtures from R6. | MPL-2.0 (ours). | n/a |

## Reference emulator candidates

Named from their documentation; no source was read for this note. Anyone may read them, implementers included; no code is copied or transliterated.

| Emulator | Licence | Trusted for |
| --- | --- | --- |
| Flycast | GPL-2.0 | Compatibility across the whole library; its documentation describes an exact software renderer kept as the picture reference beside the GPU renderers; Windows CE titles; the peripherals. The contract candidate. |
| MAME (console driver) | BSD-3-Clause / GPL-2.0+ per file | Low-level modelling of the drive and the AICA; slow; the second opinion. |
| WashingtonDC | GPL-3.0 | Written for low-level accuracy with hardware tests; development stopped; divergence arbiter where it runs the title. |
| Deecy | MIT (to verify) | Recent, with an SH-4 recompiler and a modern GPU renderer; a design reference for the fast engines. |
| redream, Demul | closed | Behavioural comparison only (pictures, compatibility lists). |

## Open questions

Each has an unknown file in U-5200..U-5299 unless the item says otherwise.

1. Bit results of FSCA and FSRRA (U-5201); of FIPR, FTRV and denormal handling (U-5205); undefined FPU encodings (U-5202); the state after an exception raised while exceptions are blocked (U-5200); the SH7091's version register and its differences from the SH7750 (U-5203).
2. SH-4 timing detail a game can observe: cache-miss and store-queue timing, the bus cost of each area as configured by the boot ROM (U-5204).
3. PowerVR2 arithmetic: the internal precision of depth and colour (U-5223); mip-map level offsets (U-5222); the order of the per-pixel sort for equal depths, fog interpolation, the dither pattern, scaler rounding and the last-tile artefact (U-5227); reset values and reserved bits of the register block (U-5220).
4. Tile accelerator limits: illegal parameters and object-list overflow (U-5224), an undocumented object-list entry code (U-5225), the timing of the channel-2 and sort DMA (U-5226).
5. Render time: how long a render takes, which decides when the end-of-render interrupts arrive (U-5228).
6. The ARM7DI clock and the instruction timing as seen through the AICA (U-5250).
7. AICA envelope and filter curves and the ADPCM step rule beyond the register description (U-5252).
8. The disc check command pair (U-5260), drive timing (U-5261), the status, mode and error reply blocks (U-5262).
9. Whether a protocol-level Visual Memory is indistinguishable from the docked unit (U-5270); Maple frame timing and V-blank overrun (U-5271); the special controllers' condition formats (U-5272).
10. The exact ratio of the clock generator that makes the processor clock (U-5280).
11. The hashes of the boot ROM revisions other than 1.01d (U-5281); the flash factory partition fields beyond region, language and broadcast (U-5282); the extent of the area images and unmapped reads (U-5283).
12. The modem line model and what a title needs from a network peer (U-5290, not filed yet: no code meets it).
