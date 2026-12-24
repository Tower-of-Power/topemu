<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC-FXGA feasibility (phase G of M-PCFX)

- **Date:** 2026-12-21
- **Tracking:** GitHub [#668](https://github.com/Tower-of-Power/topemu/issues/668), epic [#856](https://github.com/Tower-of-Power/topemu/issues/856). Decides [#728](https://github.com/Tower-of-Power/topemu/issues/728).
- **Status:** research note. No implementation.
- **Policy:** [CLEAN-ROOM.md](../process/CLEAN-ROOM.md). Numbers in square brackets refer to [References](#references).

**Recommendation: GO.** Phase G is feasible as a model of the card alone, without emulating the host PC. Start it after #712, and claim compatibility only, not hardware accuracy.

The card is the PC-FX chipset plus one graphics chip, the HuC6273, on a board with its own V810, BIOS and CD path [1][3]. The two retail discs carry the console's CD boot header. The host PC matters only to programs that are uploaded or fed data at run time. A direct program loader covers the first kind. The second kind stays unsupported.

The main limit is evidence. Only one emulator draws anything with this chip, and it fits several behaviours to particular titles [2]. Mednafen has a non-working stub that is switched off [4]. NEC's device manuals are detailed and independent [3], so a specification can rest on them. No FXGA board is available to the project.

## Which software runs with a card-level model

SHA-1 values are the hash recorded in each CHD header.

| Software | How it starts | Needs the host | Verdict | Confidence |
| --- | --- | --- | --- | --- |
| *Same Game FX* (`940b7c0400fa617794764aa9d6dee60e002337be`) | CD boot | no | in scope | `single-source`: [2] reaches its 3D title screen |
| *N-nyuu*, disc 1 (`ebafc3236d5085d5b293805e0b33f6706b47979c`) | CD boot | no | in scope | `single-source`: [2] reaches its title screen |
| `GAME1/JUMP.EX` on *Amateur Teikyou CD-ROM* | host loads and runs one HuEXE [6] | upload only | in scope through a direct loader; not yet seen running anywhere | `unknown` |
| `GAME2/GAME2.EX` (*Kenbu*, two-player fighter) on the same disc | host loads and runs one HuEXE [6] | upload only | as above | `unknown` |
| `AFMPLAY.EX`, `AGCVIEW.EX` viewers on the same disc | host loads the program, then data | yes | out | `unknown` |
| `MIXPLAY` movies and images, the DogaGenie editor | a PC program drives the card | yes | out | `official` [6] |

- The two retail discs carry the string `PC-FX:Hu_CD` near the start of the data track. A scan for upper-immediate loads of `0x8050` finds 82 sites in *Same Game FX* and 75 in *N-nyuu*, so both are built to address the HuC6273. This is a byte-pattern scan of our own, not a trace.
- One hobbyist reports that both discs boot on a plain console, play sound and show a black screen [5]. That fits a program that needs the chip. Confidence `single-source`.
- The two *Amateur Teikyou CD-ROM* editions (`ce2f6509a2bebcd36a1063ca6233d3d6150b7419` and, for DOS/V, `30f21880f75ee3be6c9dd1b747c5e2df2ba582ca`) are PC file-system discs, not card boot discs. They hold a parallel-port driver, programs and their batch files [6].
- One reference's disc table lists a second *N-nyuu* disc that holds only data [2]. The maintainer set checked here has disc 1 only (U-1758).
- Other homebrew is distributed as HuEXE files, sometimes with a data segment in a second file [2]. The loader must accept several images.

## BIOS

| Image | SHA-1 | Role |
| --- | --- | --- |
| PC-FXGA BIOS, 1 MiB | `a9372202a5db302064c994fcda9b24d29bb1b41c` | the card's own ROM; use it for the card composition |

- The manual calls the ROM region a debugger ROM and maps a 1 MiB image repeatedly from `0xF0000000` [3].
- [2] also boots both discs with the console BIOS. That is convenient for tests but is not a board that existed. Require the card BIOS in the product.
- With the card BIOS, the disc path stops at a prompt for RUN [2]. Confidence `single-source`.
- The card BIOS drives a parallel I/O block that [2] models in the range `0xF8000000`-`0xFFEFFFFF`, inside the manual's ROM mirror [2][3]. Its full behaviour with no host attached is unknown (U-1754).
- [CLEAN-ROOM.md](../process/CLEAN-ROOM.md) lists this hash as "feasibility study only". Phase G must change that row first.

## Host-visible registers

The chip decodes I/O `0x00500000`-`0x005FFFFF`, also visible in memory space at `0x80500000` [3]. Confidence `official` for the window.

| Offset | Function |
| --- | --- |
| `0x00000` | write: command FIFO; read: free words (the FIFO is 32 words) |
| `0x00004` | FIFO control |
| `0x00006`, `0x00008`, `0x0000A` | command-macro bank, start, byte count; writing the count starts the macro |
| `0x0000C`, `0x0000E`, `0x00010` | interrupt mask, clear, status |
| `0x00012` | read-back value |
| `0x00014`, `0x00016` | horizontal and vertical timing |
| `0x00018`, `0x0001A` | sprite table address, sprite control (starts drawing) |
| `0x0001C`-`0x00026` | collision results, sprite window |
| `0x00028` | miscellaneous status; bit 15 selects the chip as video source |
| `0x0002A`, `0x0002C` | error status, display control |
| `0x0002E` | write: software restart; read: configuration |
| `0x0003C` | raster hit |
| `0x00060`-`0x0007E` | sixteen result registers |
| `0x10000`-`0x1FFFF` | texture memory, packed window |
| `0x20000`-`0x3FFFF` | texture memory, unpacked window |

The register set is described by the manual [3]. The exact offsets above come from [2] and are `single-source`; S-HuC6273 must check them against the manual's figures. Offsets `0x30`, `0x32`, `0x40` and `0x42` are test registers.

Interrupt status bit 0 of the board's interrupt controller belongs to the HuC6273 [3][4]. [2] latches the chip's causes but never raises that line.

[2] treats a 32-bit write to the FIFO or a texture window as the upper halfword first, which is the reverse of the usual V810 halfword order. Confidence `single-source` (U-1753).

## Video path

This is the finding that matters most for the console core.

The HuC6273 does not paint over the finished picture. It takes the place of the lower HuC6270 at the HuC6261 input, selected by bit 15 of the miscellaneous status register [3]. The selection is off after power-on and reset. Software then turns off the HuC6270 output, keeps that HuC6261 layer's enables, palette offset, priority and cellophane fields, and they apply to the 3D picture [3]. In 9-bit mode the chip sends an intensity-and-colour palette index, and a low nibble of zero is transparent [3]. Confidence `official`.

[2] instead stores final host pixels and overlays them after composition [2]. Do not adopt that. How 12-bit mode reaches the HuC6261 is not clear from the text (U-1752).

## Upload and reset

Two ways to start a program:

1. **CD boot** by the card BIOS.
2. **Host upload.** A PC driver moves data over a parallel interface, and a second driver over SCSI [6]. A debugger or runner tool then loads one or more HuEXE images and starts execution [6]. [2] replaces all of this: it waits for the BIOS to start, copies the segments into main memory, sets the stack pointer and jumps [2]. The wait it uses is a fitted frame count.

Recommended: a deterministic loader inside the product that takes HuEXE files as content and applies them at a fixed emulated point. Do not model the PC side of either bus. The loaded images, their order and the start point are part of the session identity (movies, netplay, achievements).

Reset: after power-on or hard reset the chip selects the lower HuC6270, masks its interrupts, and leaves many transformation registers undefined [3]. A software restart through `0x0002E` resets execution state but not every register [3]. The board sets the KING memory mode to 4 Mbit DRAM in its boot ROM [3], unlike a bare reset. Main memory and video memory sizes on the card need confirmation (U-1755).

## Required HuC6273 features

From the manual [3]. [2] implements most of them in some form; the last column lists what it omits or approximates [2].

| Area | Contents | Gap in [2] |
| --- | --- | --- |
| Command stream | 32-word FIFO, length and `0xBEEF` terminator, sync and overflow errors, command macros in texture memory | parser drops stray NOP-class words to resynchronise |
| Transform | 4x4 and 3x3 fixed-point matrix operations (1.0.15 and 1.8.7), projection, window clip and scale, Z clip, vertex test, result registers | floating point in the lighting path |
| Lighting | ambient plus two directional white lights, specular, flat and pseudo-Gouraud | response curve and specular exponent fitted |
| Primitives | triangle strip and list, poly line, line list, in all colour, texture and normal layouts | some layouts routed by title |
| Pixel engine | Z buffer, I-C and index colour, texture banks, mask, put/read/fill, overlay plane and its LUT, shadow, fog, dither, flash, mesh | mask, shadow, fog, dither, flash, overlay not modelled |
| Buffers | two 256x256 display buffers, 256x240 and 320x200, swap with vertical sync, auto clear, clear-with-texture, display-to-texture, hidden clear | display buffer is not stored as 16-bit words |
| Sprites | control tables, scaling, rotation, parameter tables, Z priority, collision | partial |
| Timing | about 100,000 triangles and 5 to 10 million pixels per second | lit-vertex cost fitted to videos |

Index colour, transparency and the display-buffer word format matter because guests can read pixels back.

## Effort by cut

Sizes are relative. [2] puts its whole chip in one file of about 3,600 lines; a faithful model with tests is likely two to three times that. The estimate is ours and rough.

| Cut | Contents | Size |
| --- | --- | --- |
| S-HuC6273 | specification in the header of a new chip crate | M |
| G1 | card board identity, BIOS, register window, FIFO, texture memory, interrupt | M |
| G2 | transform engine: matrices, projection, clipping, lighting | L |
| G3 | pixel engine: rasteriser, Z, textures, colour formats, lines, image commands | L |
| G4 | video: source selection, swap and clear modes, overlay | M |
| G5 | sprite engine | M |
| G6 | command macros, busy flags and completion timing | M |
| G7 | HuEXE loader, content identification, frontend row | M |
| G8 | debugger views for commands, registers and buffers | M |

G1 to G4 and G6 are the minimum for the two retail discs, plus G5 where they draw sprites. G7 adds the uploaded programs.

## What the console core must leave open

Phase G should add a board part, not edit the console's behaviour. These seams belong in #671, #680, #682 and #687.

1. **Video source seam.** The HuC6261 input fed by the lower HuC6270 must accept another per-pixel palette-index source, chosen at run time, with the same priority, offset and cellophane handling.
2. **I/O window.** `0x00500000`-`0x005FFFFF` and its memory alias stay unmapped on the console and can be claimed by a board part.
3. **Access width.** A 32-bit access must reach that part as one access, so it can choose the halfword order itself.
4. **Interrupt input.** Keep the HuC6273 line in the interrupt controller, with its level and mask bits.
5. **ROM region.** The card can decode a device inside the BIOS mirror, so the mirror must be a board decision.
6. **Board identity.** BIOS hash, main memory, KING memory size and mode are board parameters. The card gets its own composition and state chunks; console state identities do not change.
7. **Time.** The chip schedules completions on the machine timeline, so the scheduler must accept one more event source.
8. **Load path.** Direct program loading happens at a session boundary.

## Facts S-HuC6273 must establish

1. Every register offset, bit field, access width and reset value, checked against the manual's figures.
2. FIFO rules: depth, free count, halfword order for 32-bit writes, header and terminator, error and restart behaviour.
3. Each command's packet layout, including all vertex layouts.
4. Fixed-point formats, matrix operand order, rounding, saturation, projection and clip rules.
5. Lighting equations, intensity quantisation and the specular curve.
6. Rasteriser rules: pixel coverage, interpolation, Z scale and compare, texture wrapping and transparency.
7. The display-buffer word, the texture-memory layout in both windows, and 320x200 address conversion.
8. The output to the HuC6261 in 9-bit and 12-bit modes, the source switch and the display timing.
9. Swap, stall and clear ordering, including the manual's dummy-swap sequence.
10. Sprite control tables and collision groups.
11. Completion and busy timing, and which events raise the interrupt line.
12. Card memory map differences from the console: memory sizes, gate-array version value, the parallel block, and what the BIOS needs from it.
13. The HuEXE format, the start state a loader must produce, and multi-file programs.
14. Which of the above the in-scope software actually uses, recorded by the oracle.

Items with no settling source become unknowns. Where the manual and [2] disagree, the manual wins.

## Risks

- **No accurate reference.** Validation rests on the manual, on [2] as a lead and on video of real hardware. Do not describe the result as verified.
- **Title-fitted code in the only emulator.** A spec written from the manual avoids inheriting it.
- **Small library.** Two retail discs and a handful of programs, for a cost comparable to a small system. This affects priority, not feasibility.

## Unknowns

U-1752 to U-1759 in [the index](../unknowns/INDEX.md).

## Provenance

This note's author read the PC-FXGA and HuC6273 parts of PCFXemu and looked at Mednafen's stub. Under [CLEAN-ROOM.md](../process/CLEAN-ROOM.md) the author may also implement the HuC6273, the card board or the loader. No source text, pseudo-code or identifiers from either emulator appear here. Disc and BIOS images were read for headers, file lists, batch files, bundled text and the byte-pattern scan; none of their content is in the repository. No emulator was built or run.

## References

1. NEC Home Electronics / Hudson, *PC-FXGA Board Device Reference* and *Gate Array* notes, GMAKER Starter Kit 1.0, 1995-11-10, read in the English translation at [pcfx_toolchain@0ba9e98](https://github.com/gameblabla/pcfx_toolchain/tree/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/DOCUMENTATION/ENGLISH_TRANSLATION): `FXGABOAD/FXGABOAD.md:30-60` and its address-map figures; `FXGA_GA/FXGA_GA.md`.
2. [PCFXemu@46e0973](https://github.com/gameblabla/pcfxemu/tree/46e09734a9204c0bee09736bc54c68ba358abf55): `docs/FXGA_RENDER_NOTES.md:1-41`; `mednafen/pcfx/huc6273/huc6273.c:146-181,3182-3447`; `mednafen/pcfx/mem-handler.inc:7-40,354`; `mednafen/pcfx/king.c:6026-6034`; `mednafen/pcfx/gamedb.inc:963,1212`; `shell/emu/core.cpp:121,1042-1090`; `headless/pcfx_headless.c:363-385`; `tests/official_games_test.py:20-21`; `tests/fxga_bullyoff_gameover_test.py:1-15`.
3. Same kit and translation as [1]: `C6273_1/C6273_1.md:216-260`; `C6273_3/C6273_3.md:8-135`; `C6273_4/C6273_4.md:90-240`; `C6273_5/C6273_5.md:20-82`; `C6273_A/C6273_A.md:1-150`; `C6261/C6261.md:519-558`; `C6272_1/C6272_1.md:1237`; `FXGABOAD/FXGABOAD.md:54`; `FXGA_GA/FXGA_GA.md` chapters 1, 3 and 4.
4. Mednafen 1.32.1: `src/pcfx/huc6273.cpp`; `src/pcfx/pcfx.cpp:591-594`; `src/pcfx/interrupt.cpp:208`.
5. cdromrom, ["HuC6273 (Aurora)"](https://cdromrom.wordpress.com/pc-fxga-wip/huc6273-aurora/) and the related software and history pages.
6. Text and batch files on the *Amateur Teikyou CD-ROM* discs named above: `PCFXPIO.TXT` and `TGFX.TXT` (NEC Home Electronics, 1996-05-30), `GAME1/GAME1.BAT`, `GAME2/GAME2.BAT`, `GAME2/GAME.GO`, the game read-me files.
