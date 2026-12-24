<!-- SPDX-License-Identifier: MPL-2.0 -->
# Commodore Amiga CD32: hardware research

- **Date:** 2026-12-23
- **Status:** research note for a system that has no code yet. The plan built on it is [plan.md](plan.md).
- **Scope:** the CD32 console only. The Amiga computers are out of scope by owner decision, although the CD32 is electrically close to an Amiga 1200. The CDTV is discussed in [its own section](#cdtv).
- **Unknown range:** U-4900..U-4999.

**Provenance.** Written from documentation-class sources only: the Amiga Hardware Reference Manual, the AGA chipset register guide, Motorola manuals, developer documentation, hardware wikis and forum write-ups, and the documentation of test programs. The author did not open the source code of any emulator, any vendor source, or a disassembly of the firmware. Much of this note was written from the author's recollection of those documents inside a time-boxed session; a row marked `recalled` has a named source but was not re-read against it in this session and must be checked before code depends on it.

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): `official` (manufacturer document), `consensus` (several independent secondary sources agree), `secondary` (one secondary source), `recalled` (see above), `unknown`.

## References

| # | Source |
| --- | --- |
| R1 | Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd edition (Addison-Wesley, 1991). Chapters 2 (Copper), 3 (Playfields), 4 (Sprites), 5 (Audio), 6 (Blitter), 7 (System control), 8 (Interface hardware); appendices A (register summary), B (register map by address), C (custom chip pin allocation), F (8520 CIA). Online copy: <https://amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node0000.html> |
| R2 | Commodore, *AGA.guide* / "AA chip set register specification" (the AGA register additions: `BPLCON2`..`BPLCON4`, `FMODE`, `CLXCON2`, 24-bit colour loading, sprite resolution and width). Hosted copies exist on hardware wikis; title cited because URLs move. |
| R3 | Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual* (M68020UM/AD Rev. 2): sections 1 (overview), 5 (bus operation, dynamic bus sizing), 6 (exception processing, stack frames), 8 (instruction execution timing), 4 (on-chip cache). |
| R4 | Motorola, *M68000 Family Programmer's Reference Manual* (M68000PM/AD Rev. 1): instruction encodings and the per-processor instruction set table. |
| R5 | Commodore, *Amiga CD32 developer notes* and the `lowlevel.library` / `nonvolatile.library` autodocs (Amiga Developer CD 2.1): controller port reading, NVRAM. |
| R6 | Wikipedia, "Amiga CD32", "Amiga Advanced Graphics Architecture", "Akiko (Amiga)", "Kickstart (Amiga)", "CDTV". |
| R7 | The Big Book of Amiga Hardware, CD32 and FMV module entries: <https://bigbookofamigahardware.com/> |
| R8 | English Amiga Board forum threads on DMA slot allocation, copper and blitter cycle diagrams ("Agnus DMA cycle diagrams"); community diagrams are documentation, cited per claim when used. |
| R9 | MOS Technology / Commodore, *8520 Complex Interface Adapter* datasheet (also R1 appendix F). |
| R10 | C-Cube Microsystems, *CL450 MPEG Video Decoder User's Manual*; LSI Logic, *L64111 MPEG Audio Decoder* datasheet. |
| R11 | ECMA-130 (CD-ROM), IEC 60908 (CD-DA, subcode), ISO 9660. |
| R12 | Xicor / Atmel 24C08-class I²C serial EEPROM datasheets. |
| R13 | Gerd Kautzmann, "CD32 Gamepad" pin and shift-register description, mirrored at <https://www.mrdictionary.net/PSCD32/diary/sites/CD32Gamepad_gerdkautzmann_de.html>. |
| R14 | Commodore, *Amiga Developer CD 2.1*, `CD32/CD32_Support/doc/WriteChunkyPixels.doc` (the converter contract) and `CD32/CD32_Support/notes/AppDeveloper.spec` (boot trademark rule). |
| R15 | FS-UAE documentation, "Kickstart ROMs" (firmware names and SHA-1 values): <https://fs-uae.net/docs/kickstart-roms/>. |
| R16 | Amiga Hardware Database, CD32 FMV module entry: <https://amiga.resource.cx/exp/fmv>. |

## Hardware inventory

### Processor

| Item | Value | Confidence |
| --- | --- | --- |
| Part | Motorola MC68EC020, 16 MHz rated part clocked from the system clock | consensus [R6][R7] |
| Clock | Master crystal / 2: 14.187580 MHz (PAL), 14.318182 MHz (NTSC) | consensus [R6]; rationals below |
| Address bus | 24 bits (`A23..A0`): the EC020 drops `A31..A24` | official [R3 §1] |
| Data bus | 32 bits with dynamic bus sizing (`DSACK1/DSACK0`); 8, 16 and 32-bit ports | official [R3 §5] |
| Cache | 256-byte instruction cache: 64 long-word entries, direct mapped, controlled by `CACR` (enable, freeze, clear entry, clear) | official [R3 §4] |
| MMU / FPU | No on-chip MMU. The coprocessor interface exists (F-line protocol); the console board carries no FPU | official [R3]; board: consensus [R7] |
| New over the 68000 | Registers `VBR`, `SFC`, `DFC`, `CACR`, `CAAR`, `MSP`/`ISP` split, `T0` and `M` in `SR`; scaled index and memory-indirect addressing with full extension words; bit-field instructions; 32-bit `MULU/MULS/DIVU/DIVS` with 64-bit forms; `CAS`, `CAS2`, `CHK2`, `CMP2`, `PACK`, `UNPK`, `TRAPcc`, `RTD`, `EXTB`, `LINK.L`, `BKPT`, `MOVEC`, `MOVES`, `CALLM`/`RTM`, 32-bit branch displacements; format-word exception stack frames (formats `$0`, `$1`, `$2`, `$9`, `$A`, `$B`); three-word prefetch pipeline | official [R3][R4] |
| Timing model | The manual gives best case / cache case / worst case clock counts per instruction and effective-address mode, not one fixed micro-cycle sequence; [timing.md](timing.md) is the specification for this project | official [R3 §8] |

The existing `top-m68000` crate is a generated micro-program table engine for the 16-bit-bus 68000. See decision D2 in the plan for why the 68EC020 gets its own crate.

### Clock tree (exact rationals)

| Clock | PAL | NTSC | Confidence |
| --- | --- | --- | --- |
| Master crystal `X` | 28 375 160 Hz | 315 000 000 / 11 Hz (28.636363… MHz) | consensus [R1 ch. 7][R6]; PAL value is 6.4 × the 4.43361875 MHz subcarrier |
| CPU clock | `X / 2` | `X / 2` | consensus |
| 7 MHz clocks (`7M`, `CDAC`) | `X / 4` | `X / 4` | official [R1 app. C] |
| Colour clock `CCK` (one DMA slot) | `X / 8` = 3 546 895 Hz | `X / 8` = 3 579 545.45 Hz | official [R1] |
| Low-resolution pixel | `X / 4` (2 per CCK) | same | official [R1] |
| High-resolution pixel | `X / 2` (4 per CCK) | same | official [R1] |
| Super-high-resolution pixel | `X` (8 per CCK) | same | official [R2] |
| CIA `E` clock | `X / 40` = 709 379 Hz | `X / 40` = 715 909 Hz | official [R1 app. F] |
| CD system clock | not established (the drive needs a 44.1 kHz-related clock; its source and ratio to `X` are not known) | | unknown: U-4905 |

### Video: Alice and Lisa (AGA)

Alice (Commodore 8374) replaces Agnus: beam counters, DMA slot allocation, the Copper, the Blitter, bit-plane and sprite pointers, 2 MiB of Chip RAM addressing. Lisa (Commodore 4203) replaces Denise: bit-plane shifters, sprite shifters, priority, collision, colour table and the video DAC. [R2][R6] consensus.

| Item | Value | Confidence |
| --- | --- | --- |
| Line length | 227 colour clocks (`$00..$E2`) on PAL; NTSC alternates 227 and 228 (`$E3` present on long lines) | official [R1 ch. 7]; consensus [R8] |
| Field length | PAL: 312 lines short field, 313 long field. NTSC: 262 short, 263 long. `LOF` in `VPOSR` selects; it toggles each field only when `LACE` is set | official [R1] |
| Field rate | PAL: 3 546 895 / (227 × 313) ≈ 49.92 Hz without interlace. NTSC: (315 000 000 / 88) / (227.5 × 263) ≈ 59.83 Hz | derived from the two rows above |
| Programmable sync | `BEAMCON0`, `HTOTAL`, `VTOTAL`, `HSSTRT`.. give programmable beam limits (ECS and later) | official [R2] |
| Resolutions | Low (140 ns pixel), high (70 ns), super-high (35 ns) | official [R1][R2] |
| Bit planes | 1 to 8 in every resolution (higher fetch modes are needed for 8 planes above low resolution) | official [R2] |
| Modes | 256-colour indexed, dual playfield (4 + 4 planes), extra-half-brite, HAM6, HAM8 | official [R2] |
| Palette | 256 entries of 24 bits (25 with the genlock bit), loaded as two 12-bit halves through `COLORxx` with `BPLCON3` bank (`BANK2..0`) and `LOCT` | official [R2] |
| Sprites | 8 sprites, 16 / 32 / 64 pixels wide (`FMODE` `SPR32`, `SPAGEM`), resolution low / high / super-high (`BPLCON3` `SPRES1..0`), colour bank select in `BPLCON4` (`ESPRM`, `OSPRM`), sprites in the border (`BRDSPRT`) | official [R2] |
| Fetch modes | `FMODE` bits 1..0 select 16, 32 or 64-bit bit-plane fetches (1×, 2×, 4× bandwidth); bits 3..2 the same for sprites | official [R2] |
| Scroll | `BPLCON1` extended to 35 ns steps and a larger range through the added high bits | official [R2] |
| Fixed DMA slots per line | memory refresh `$01 $03 $05` and `$E2`; disk `$07 $09 $0B`; audio `$0D $0F $11 $13`; sprites `$15..$33` (two odd slots each); bit planes between `DDFSTRT` and `DDFSTOP` | official [R1 fig. 6-9 "DMA time slot allocation"] |
| Copper | Fetches on even slots that are free; `MOVE` two fetches, `WAIT` two fetches plus one slot to wake (four slots in the emulators, `U-4909`); horizontal compare resolution 2 colour clocks (bits `HP8..HP2`) | official [R1 ch. 2]; wake-up cost: consensus [R8] |
| Blitter | Four channels, 256 minterms, area / line / fill modes, 16-bit barrel shifters, first and last word masks; ECS-size registers `BLTSIZV`/`BLTSIZH`; the per-combination cycle sequence is documented by community diagrams | official [R1 ch. 6]; cycle sequences: consensus [R8] |
| Composite / S-Video / RF | Output connectors of the console; no analogue RGB connector on the stock unit | consensus [R6][R7] |

Accuracy on this machine lives in the DMA slot arbitration (who gets each colour clock: refresh, disk, audio, sprite, bit plane, Copper, Blitter, CPU) and in the pipeline delays from a register write to its visible effect. R1 documents the register set and the slot map for OCS; R2 documents the AGA additions as register semantics only. The AGA fetch-mode slot patterns and the Lisa pipeline delays are not in an official document (U-4901, U-4902); the slot patterns two independent implementations agree on are in the header of `crates/top-aga/src/slot.rs`, and the delays of one emulator in that of `crates/top-aga/src/lisa.rs`.

### Audio: Paula

Paula (Commodore 8364) is the same part as in the OCS machines. [R1 ch. 5] official.

- Four 8-bit DMA channels, 6-bit volume (0..64), period in colour-clock units, channels 0 and 3 to the left output and 1 and 2 to the right.
- One audio DMA slot per channel per line, so the highest DMA-fed rate is one sample pair per line (about 28.8 kHz on PAL); higher rates need interrupt-driven output.
- Attach modes: amplitude and period modulation of the next channel.
- Paula also owns `INTENA`/`INTREQ` (14 sources on 6 levels), the UART (`SERDAT`, `SERPER`), the pot counters (`POT0DAT`, `POT1DAT`, `POTGO`) and the disk controller. The CD32 has no floppy drive; the disk logic exists and its registers answer (official for the chip, consensus for the board).
- CD audio is mixed with Paula's output in the analogue domain (consensus [R6]). The mixing ratio, and whether the CD32 carries the switchable low-pass filter of the computers, are not established (U-4906).

### Interrupts

Paula encodes the 14 `INTREQ` sources onto `IPL2..0`: level 1 (`TBE`, `DSKBLK`, `SOFT`), level 2 (`PORTS`: CIA-A and, by consensus, Akiko), level 3 (`COPER`, `VERTB`, `BLIT`), level 4 (`AUD0..3`), level 5 (`RBF`, `DSKSYN`), level 6 (`EXTER`: CIA-B). All are autovectored. Level 7 is not driven on the stock console. [R1 ch. 7] official; the Akiko line is from three emulators (U-4903).

### CIAs

Two 8520-compatible interface adapters at `$BFE001` (CIA-A, odd addresses, registers 256 bytes apart) and `$BFD000` (CIA-B, even addresses). Each has two 8-bit ports, two 16-bit timers, a 24-bit event counter (TOD) and a serial shift register. On the computers CIA-A counts vertical sync, CIA-B horizontal sync, and CIA-A port A bit 0 is the ROM overlay (`OVL`), bit 1 the power LED / audio filter line, bits 6 and 7 the fire lines of the two controller ports. [R1 ch. 8, app. F] official. The CD32 differs in the overlay, in bit 0 and in the vertical count: see the header of [`crates/top-cd32/src/lib.rs`](../../../crates/top-cd32/src/lib.rs). Secondary sources say Akiko absorbs board glue that earlier machines kept in discrete parts (timers, the two game ports, the auxiliary serial port) [R6]; U-4904 records the open details.

### Akiko

Akiko is the CD32-specific gate array at `$B80000`. It provides the CD-ROM host interface, the chunky-to-planar converter, the NVRAM lines and board glue. No manufacturer register specification is public. The specification, with the register map, the buffers in Chip RAM and the drive protocol, is the header of [`crates/top-akiko/src/lib.rs`](../../../crates/top-akiko/src/lib.rs). It was written from three emulators under tickets R-2 and R-3; the open points are U-4910, U-4911 and U-4912.

### CD drive and media

| Item | Value | Confidence |
| --- | --- | --- |
| Drive | Top-loading, double speed (about 300 KiB/s of Mode 1 data), one drive | consensus [R6][R7] |
| Formats | CD-DA, CD-ROM Mode 1 (ISO 9660), mixed mode, multi-session; CD+G through the subcode channel; Video CD and CD-i digital video with the FMV module | consensus [R6] |
| Boot | The extended ROM looks for a bootable disc. A licensed trademark file must sit directly after the volume descriptor sectors; a CDTV trademark boots the title in ECS mode and an AmigaCD trademark in AA mode. The exact comparison the ROM makes is U-4920 | official [R14] |
| Copy protection | No drive-level protection is documented. Some titles use table-of-contents tricks (oversized or dummy tracks) as a copy deterrent | secondary (U-4921) |
| Subcode | Q is used for position and TOC; R..W is exposed for CD+G | consensus |

### Memory map (24-bit)

| Range | Content | Confidence |
| --- | --- | --- |
| `$000000..$1FFFFF` | 2 MiB Chip RAM. The ROM is overlaid at `$000000` after reset until the first write to CIA-A | overlay from WinUAE; size consensus [R6] |
| `$200000..$9FFFFF` | Zorro II memory space, empty on the stock console | official [R1] |
| `$B80000..$B8003F` | Akiko, repeated through `$B87FFF` | consensus; the repeats from WinUAE |
| `$BFD000..$BFDF00` | CIA-B, even addresses | official [R1] |
| `$BFE001..$BFEF01` | CIA-A, odd addresses | official [R1] |
| `$DFF000..$DFF1FF` | Custom chip registers (Alice, Lisa, Paula) | official [R1][R2] |
| `$E00000..$E7FFFF` | Extended ROM, 512 KiB | consensus [R6] |
| `$E80000..$EFFFFF` | Zorro II autoconfiguration space | official [R1] |
| `$F00000..$F7FFFF` | Diagnostic / expansion ROM space | consensus |
| `$F80000..$FFFFFF` | Kickstart ROM, 512 KiB | official [R1] |

No battery-backed clock is fitted. What unmapped ranges return on this board (bus float, last data, zero) is not established (U-4907).

### Controllers and peripherals

| Device | Notes | Confidence |
| --- | --- | --- |
| CD32 pad | Two DE-9 ports. D-pad on pins 1..4. Pin 5 is the load / shift select: high (the idle level) loads the shift register and the pad behaves as a two-button joystick (red on pin 6, blue on pin 9); when the console drives pin 5 low the pad shifts, pin 6 becomes the clock driven by the console (data moves on its rising edge) and pin 9 the serial data: blue, red, yellow, green, right shoulder, left shoulder, play/pause, then identification bits | consensus [R5][R13]; sources disagree on the identification bits after the seven buttons (`1 0 0` or `1 1 0 0`): U-4930 |
| Mouse | Quadrature on the same port, counters in `JOY0DAT`/`JOY1DAT` | official [R1 ch. 8] |
| Digital joystick, paddles, light pen | Standard Amiga port devices | official [R1 ch. 8] |
| Keyboard | Auxiliary mini-DIN connector, Amiga keyboard protocol through the CIA-A serial register | consensus [R7] |
| FMV module | Plugs into the rear expansion bay: a C-Cube MPEG-1 video decoder and an LSI Logic MPEG audio decoder (CL450 and L64111 by recollection), its own ROM and about 1.5 MiB of memory, video keyed over the Amiga picture. It autoconfigures (manufacturer 514, product 106), so its address is assigned at configuration time | chips and identity: secondary [R16][R6]; part numbers recalled; register layout and the keying path: U-4940..U-4944 |
| Expansion port | 182-pin connector carrying the CPU bus. Third-party computer expansions are out of scope beyond the connector model | consensus [R7] |

### Firmware

| Item | Value | Confidence |
| --- | --- | --- |
| Kickstart | Version 3.1 (40.60) for the CD32, 512 KiB at `$F80000` | consensus [R6] |
| Extended ROM | 512 KiB at `$E00000` (CD file system, `cd.device`, `lowlevel.library`, `nonvolatile.library`, the boot animation and the audio CD player) | consensus [R6] |
| FMV ROM | On the module (version 40.30 by secondary sources) | secondary [R7] |
| SHA-1, Kickstart 3.1 r40.60 (CD32) | `3525be8887f79b5929e017b42380a79edfee542d` | secondary [R15]; the ROM table of WinUAE has the same value. Not yet checked against a file, the project's BIOS pool has no CD32 entry |
| SHA-1, CD32 extended ROM r40.60 | `5bef3d628ce59cc02a66e6e4ae0da48f60e78f7f` | secondary [R15] and WinUAE; same caveat |
| SHA-1, both ROMs in one 1 MiB image | `9fa14825c40a2475a2eba5cf325bd483c447e7c1`; a dump of the chip marked 391640-03 is `816ce6c5077875850c7d43452230a9ba3a2902db` | secondary, WinUAE. The byte order of the second is not stated |
| SHA-1, FMV ROM, 256 KiB | `03ca81c7a7b259cf64bc9582863eca0f6529f435` (40.30) and `94e469a76030dcb299ebc7520aaeef9db54284cf` (40.22, marked 391777-01) | secondary, WinUAE |
| Free replacement | The AROS m68k ROM is distributed with several emulators as a Kickstart replacement; their documentation calls its compatibility low to fair and does not mention the CD32. Its source has a driver for the CD32 drive, one for the save memory and the pad code. Whether it boots CD32 discs was not confirmed | unknown: U-4950 |

NVRAM: 1 KiB (8 kbit) of I²C serial EEPROM for saves, reached through Akiko and `nonvolatile.library`. Size: consensus [R5][R6]. Part: an Atmel AT24C08 by one hobbyist source (secondary).

### Models, regions and library

- One console model, PAL and NTSC variants that differ in the master crystal and the video encoder. PAL units are the large majority; NTSC units reached Canada and, in small numbers, the United States. Consensus [R6].
- Released 17 September 1993, discontinued 29 April 1994; about 100 000 units sold in Europe. Consensus [R6].
- Library: roughly 150 commercial titles by the author's recollection (no cited total was found; counts vary by source). Most are ports of Amiga 500 or Amiga 1200 titles, so OCS-compatible behaviour of the AGA chipset matters as much as the AGA additions. A few titles use the Akiko converter, a few need the FMV module, and a few expect a keyboard or mouse. Consensus [R6]; counts vary by source.
- No disc region lock is documented (secondary).

## CDTV

The CDTV (1991) is an Amiga 500-class machine: 68000 at 7 MHz, the ECS chipset, 1 MiB of Chip RAM, Kickstart 1.3 with its own extended ROM, a caddy drive behind a different host interface (a DMA controller and a 6525 tri-port, not Akiko), an infrared remote and a front panel. [R6] consensus.

It does **not** come almost free. From the CD32 work it would reuse the 68000 (already in the repository), Paula, the CIAs, the Copper and Blitter cores and the disc layer. It would need: an OCS/ECS personality of the Alice/Lisa models (the plan keeps that personality in the design, because A500-era titles on CD32 need OCS-compatible behaviour anyway), a second CD host interface and drive command set, the remote and front panel, a different firmware set, and its own compatibility work. Estimate: 30 to 40 tickets on top of the CD32. The decision is the owner's; the plan only keeps the door open (decision D12).

## What TopEmu already has

| Crate | Use for the CD32 |
| --- | --- |
| `top-disc` | CD media contract: TOC, raw 2352-byte frames with 96-byte subcode, Mode 1 checks, ISO 9660 discovery. Used as is |
| `top-mpeg1` | MPEG-1 video (and system stream) decoding for the FMV module. The CL450 host interface is new |
| `top-m68000` | Not used for the CPU (see D2). Its test harness shape and bus conventions are the model for the new CPU crate |
| `top-bus`, `top-time`, `top-state`, `top-state-derive` | Bus traits, rational clocks, savestate contract |
| `top-audio` | Resampling and mixing of Paula and CD-DA |
| `top-core`, `top-systems`, `top-session`, `top-host-api` | Machine contract, facade, session and debugger surfaces (integration is a later step) |
| `top-machine-a8`, `top-a8` | Newest family: the pattern for `top-machine-cd32` and `top-cd32` |
| `top-mcd`, `top-ngcd`, `top-butch` | Prior CD host interfaces: precedent for drive timing models and subcode delivery, not shared code |

New: the 68EC020, Alice, Lisa, Paula, the 8520, Akiko, the CD32 drive model, the I²C EEPROM, the pad, the FMV module (CL450 and L64111 interfaces; MPEG-1 audio layer II decoding is not in `top-mpeg1` today, to be confirmed in the plan).

## Test suites

| Name | Author | What it covers | Licence | Run it | Redistribute it |
| --- | --- | --- | --- | --- | --- |
| [vAmigaTS](https://github.com/dirkwhoffmann/vAmigaTS) | Dirk Hoffmann | Several hundred small programs for Agnus, Copper, Blitter, Denise, Paula, CIA and CPU timing, with pictures taken from real machines. OCS and ECS on Kickstart 1.3 | GPL-3.0 (its `LICENSE`) | yes | yes, under its licence, with source |
| cputester | Toni Wilen | 680x0 instruction tester with generated data; covers the 68020; runs on real hardware. Cycle counts only for the 68000 and 68010 | none of its own; it is part of the WinUAE repository, which is GPL-2.0 | yes | treat as GPL-2.0, with source |
| [680x0 single-step JSON tests](https://github.com/SingleStepTests/680x0) | Tom Harte and contributors | 68000 only. No such set was found for the 68020 | not stated in its README | yes | no, until a licence is stated |
| [DiagROM](https://github.com/ChuckyGang/DiagROM) | John Hertell | Diagnostic ROM that replaces Kickstart: memory, CIA, chipset, audio, ports. CD32 support is recalled, not checked | MIT text with an added clause about sales (its `LICENSE`) | yes | yes, with the notice; the clause applies to paid copies |
| [Amiga Test Kit](https://github.com/keirf/amiga-stuff) | Keir Fraser | Keyboard, controllers, CIA timers, audio and video, from a bootable image. CD32 pad support is recalled, not checked | public domain (its `COPYING`) | yes | yes |
| AGA and Akiko test programs | various (forum attachments) | Single quirks | per program | per program | no, unless the program says so |

Read on 2026-12-24. The licences decide what may be in this repository; none of these suites is in it today.

None of these is a CD32-specific conformance suite. The project will need its own test discs for Akiko, the pad and the CD interface (plan, group T).

## Reference emulator candidates

Named from their documentation only.

| Emulator | Licence | Trusted for |
| --- | --- | --- |
| WinUAE | GPL-2.0 | The reference for AGA, the 68020 cycle-exact modes, Akiko, the CD32 drive and the FMV module; its author also wrote the CPU tester above |
| FS-UAE / Amiberry | GPL-2.0 / GPL-3.0 | Ports of the same core; useful as a second host for running the reference |
| vAmiga | MPL-2.0 (core), MIT (processor), GPL-3.0 (application) | OCS/ECS only, no AGA. Very accurate A500 DMA, Copper and Blitter timing with its own test suite; the reference for the OCS-compatible subset |
| MAME | BSD-3-Clause / GPL-2.0 per file | Has a CD32 driver; a second opinion on Akiko and the drive |
| Minimig-AGA (FPGA core) | GPL-3.0 | HDL evidence for AGA behaviour |

Proposed contract (owner's baseline rule): WinUAE's behaviour where hardware knowledge is missing, cross-checked against vAmiga for the OCS subset. Either may be read by whoever implements the part; no code is copied ([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)). The table per component, with pinned versions, is in [references.md](references.md).

## Open questions

Filed as unknown files when the code that depends on them is written (the numbers are reserved here, inside U-4900..U-4999):

| Number | Question |
| --- | --- |
| U-4901 | Hardware evidence for the bit-plane DMA slot pattern of each `FMODE` value and resolution |
| U-4902 | Lisa pipeline delays from a register write to the visible pixel (colour, `BPLCON`, sprite position) |
| U-4903 | Which `INTREQ` bit and level the Akiko interrupt uses |
| U-4904 | Level of the CD audio mute bit, and the unused CIA inputs |
| U-4905 | Source of the CD system clock and its ratio to the master crystal |
| U-4906 | CD-DA / Paula mixing ratio and the presence of the switchable audio filter |
| U-4907 | Value read from unmapped addresses |
| U-4908 | 68EC020 instruction timing with the cache enabled against Chip RAM wait states (how Alice stretches a CPU cycle that loses its slot) |
| U-4909 | Hardware evidence for the Copper's slots: waiting, skipping, jumping, and the slot lost at the end of a line |
| U-4910..U-4919 | Akiko register details on which the emulators differ, narrow converter accesses, times and open commands of the drive |
| U-4920 | The trademark file check at boot |
| U-4921 | TOC-based copy deterrents and what a title reads to detect a copy |
| U-4930 | Pad shift edge and the bits after the buttons |
| U-4940..U-4944 | FMV module: address range, CL450 and L64111 host interfaces, ROM, video keying |
| U-4950 | Whether the AROS ROM can serve as CD32 firmware |
| U-4967 | What a bit-plane fetch does when DMA or the vertical window goes off and on again within a line |
| U-4968 | Register writes one slot before the DMA access that uses the register; the last NTSC line of vertical blank; the lines of its strobes |
| U-4969 | Which mice and joysticks pull the pins of their second and third buttons up |
| U-4990 | When an audio channel takes its volume, samples its interrupt and passes a restart |
| U-4991 | When the serial interrupts show; serial words without a proper stop bit |
| U-4992 | What the disk controller reads with no drive |
| U-4993 | `BPLAM` in hold-and-modify mode, `BYPASS`, and other corner cases of the colour modes |
| U-4994 | Two overlapping playfields and a sprite, collisions in the border, and other corner cases of sprites and the border |
