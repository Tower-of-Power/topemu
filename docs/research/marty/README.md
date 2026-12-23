# Fujitsu FM Towns Marty, Marty 2 and Car Marty — hardware research

Status: research in progress, first pass, 2026-12-23. Slug `marty`. Unknown
range `U-4700..U-4799`. Scope: the consoles only. The FM Towns computers are
out of scope, but the console is a cut-down FM Towns and runs a subset of its
software, so most hardware facts come from FM Towns sources.

**This is an incomplete first pass.** It was written in a short session from
the sources listed under [References](#references). The official hardware
reference, the *FM TOWNS Technical Databook* \[TDB], has been located and only
sampled: four passages were checked through the machine-read text of the scan
(timer table, sprite summary, the two sound chips). Each use says so; the page
images were not compared yet. Section 14 lists what is missing before the plan
can be written.

Every claim names its source by the keys in [References](#references) and
carries a confidence level as defined in
[`docs/process/CLEAN-ROOM.md`](../../process/CLEAN-ROOM.md): `official`,
`consensus`, `single-source (<name>)`, `inferred`, `unknown`. Nothing here is
copied from a reference: the tables are written in this project's own layout.

## 1. Models

| Model | Year | Notes |
|---|---|---|
| FM Towns Marty | 1993 | Console with a CD-ROM drive, one 3.5-inch floppy drive, an IC memory card slot and two pad ports. |
| FM Towns Marty 2 | 1994 | Different case colour and lower price; same hardware. |
| TC Marty | — | Marty bundled with a card modem and a printer port. |
| Car Marty | 1994 | Car-mounted unit with navigation; no floppy drive; its own system and extension ROMs. |

- All models: 80386SX at 16 MHz, 2 MB of RAM, no SCSI controller. `single-source (MAME)` \[M-DRV, model table].
- "Same hardware" for the Marty 2 is `single-source (Wikipedia)` \[WP] with no citation there; a teardown note is cited for "no faster processor". The firmware differs in packaging only (section 11).
- RAM expansion: \[M-DRV] offers a 4 MB option and describes it as a Marty-only expansion card; \[WP] says the IC card slot cannot expand RAM. The two statements conflict: `unknown`, see Open questions.
- One hardware region: the consoles were sold in Japan only. Video output is NTSC composite and S-Video; there is no RGB monitor output \[WP] (`single-source`).
- Machine identification: I/O port `0x31` returns `0x4A` on the Marty \[M-DRV, machine ID list]\[FTK]. \[FTK] takes its ports from MAME, so this is one voice: `single-source (MAME)`.

## 2. Clock tree

Crystals on the Marty main board, read from a board drawing in \[M-DRV] (`single-source (MAME)`):

| Crystal | Exact value | Use |
|---|---|---|
| 32 MHz | 32 000 000 Hz | Processor `CLK2`. The 386SX divides it by two inside: 16 000 000 Hz processor clock (`official` for the divide-by-two, \[I-SX]). |
| 28.63636 MHz | 315/11 MHz (eight times the NTSC colour subcarrier) | Video. The exact rational is `inferred` from the nominal value. |
| 4.9152 MHz | 4 915 200 Hz | Candidate source of the interval timer clock. \[TDB] Table I-3-24 lists 307.2 kHz as a timer input clock and \[M-CLK] clocks timer channels 0 and 1 at 307 200 Hz: the value has two sources, one of them `official`. That it is this crystal divided by 16 is `inferred`. The same table lists 1.2288 MHz, which is this crystal divided by 4 (`inferred`), and \[TDB] names a 1.2288 MHz line clock among the bus signals. |
| 32.768 kHz | 32 768 Hz | Real-time clock (`single-source (MAME)`: the driver clocks its clock chip from this value; the board drawing shows an RTC58323). |

Interval timers, from \[TDB] section 3.4.1 and Table I-3-24 (`official`, read
from machine text in which the table columns are not aligned, so the pairing
of channel and clock below is the probable one, not a verified one): two
8253-type chips give six channels. Channel 0 is the software interval timer,
channel 1 serves I/O control, channel 2 is sound, channel 4 is the baud rate
generator, channels 3 and 5 are reserved. Three channels are listed at
307.2 kHz and one at 1.2288 MHz (probably channel 4). Only channels 0 and 1
can raise an interrupt. The operating modes are fixed by design: mode 3 on
channels 0, 2 and 3 as the machine text reads (channel 3 is reserved, so the
last digit may be a misread 4), mode 0 on channel 1. The gate inputs do not control
counting.

Not established yet, all `unknown`: the FM chip clock and the PCM chip clock.
\[M-CLK] uses 8 MHz for both and marks the real value as not known. \[WP]
quotes a 19.6 kHz sample rate, which a divide-by-384 chip would need about
7.5 MHz for; a later-model appendix of \[TDB] speaks of an existing fixed
sampling rate of 19.2 kHz, which the same division would put at 7.3728 MHz
(one and a half times the 4.9152 MHz crystal). Which converter that 19.2 kHz
belongs to was not established, so neither figure is used. Also `unknown`:
how the board produces the
other three dot clocks listed in section 6 when only one video crystal is
drawn; the CD drive controller clock. The plan must not fix time domains
before these are read from \[TDB].

## 3. Processor: Intel 80386SX-16

- Part: 80386SX, 16 MHz. \[M-DRV] draws an Intel part on the board; \[WP] says AMD. The maker is `unknown` and does not matter for behaviour unless a stepping difference appears.
- 32-bit internal architecture, 16-bit data bus, 24-bit address bus (16 MB physical). No floating-point unit on chip; the board drawing shows no coprocessor \[M-DRV]\[I-SX].
- Consequence of the 24-bit bus: the FM Towns computers place video memory, ROMs and the IC card above 2 GB. The Marty cannot, so its physical map is different (section 4). Software reaches those devices through segment descriptors or page tables set up by the system software. Which of the two is used is `unknown` and decides how much of the paging unit the first engine needs.

How much of the 386 the library needs is not answered yet. What is known:

| Feature | Status |
|---|---|
| Real mode | Needed: the processor starts there and the system ROM runs first. `official` \[I-PRM]. |
| 32-bit protected mode with segmentation | Needed: FM Towns software runs under a 32-bit DOS extender. `consensus` in the secondary sources; not verified against the system software here. |
| Paging | `unknown` (see above). |
| Virtual 8086 mode | `unknown`. |
| Hardware task switching | `unknown`. |
| Debug registers, test registers | `unknown`; expected unused by games. |
| Floating point | Absent. Behaviour of escape opcodes with no coprocessor (`EM`/`MP` bits, exception 7) is `official` \[I-PRM]. |

The honest answer comes from a feature census: run the exact interpreter with
counters for mode switches, control-register writes, descriptor types, task
gates and page faults over the system ROM and a sample of the library. This is
a ticket for the plan, not something a document settles.

## 4. Memory map (physical, 24-bit)

`single-source (MAME)` \[M-MAP] for every row; to be checked against \[TDB].

| Range | Content |
|---|---|
| `000000`–`0BFFFF` | Main RAM |
| `0C0000`–`0C7FFF` | Compatibility window to video memory (planar access for the older FM-R software) |
| `0C8000`–`0CAFFF` | Compatibility window to sprite / text RAM |
| `0CB000`–`0CBFFF` | Banked: RAM or character ROM |
| `0CC000`–`0CFF7F` | RAM |
| `0CFF80`–`0CFFFF` | Memory-mapped video and font registers (also reachable at I/O `FF80`–`FFFF`) |
| `0D0000`–`0D7FFF` | RAM |
| `0D8000`–`0D9FFF` | Battery-backed settings RAM, 8 KiB (also reachable through I/O from `3000`) |
| `0DA000`–`0F7FFF` | RAM |
| `0F8000`–`0FFFFF` | Banked: top of the system ROM, or RAM (I/O `0480` bit 1) |
| `100000`–`1FFFFF` | Main RAM up to 2 MB (`inferred`: the map draws RAM by installed size) |
| `600000`–`67FFFF` | Operating system ROM |
| `680000`–`87FFFF` | Extension ROM, 2 MiB (Marty only) |
| `A00000`–`A7FFFF` | Video memory, two-layer view (mirrored up to `BFFFFF` per the driver; see the next row for the overlap) |
| `B00000`–`B7FFFF` | Video memory, single-layer view |
| `C00000`–`C1FFFF` | Sprite RAM, 128 KiB |
| `D00000`–`DFFFFF` | IC memory card window |
| `E80000`–`EFFFFF` | Dictionary ROM |
| `F00000`–`F7FFFF` | Font ROM |
| `F80000`–`F80FFF` | PCM wave RAM window, 4 KiB |
| `FC0000`–`FFFFFF` | System ROM, 256 KiB; the reset vector is here |

The driver's mirror of the two-layer view overlaps the single-layer view. One
of them wins in the driver; which one the hardware decodes is `unknown`.
I/O port `0404` hides everything in the first megabyte except the system ROM
window and shows RAM instead \[M-DRV].

## 5. I/O map

`single-source (MAME)` \[M-DRV]\[M-MAP]. The driver itself calls its list
incomplete and possibly wrong. All ports are 8-bit devices on a 16-bit bus.

| Ports | Device |
|---|---|
| `0000`, `0002` / `0010`, `0012` | Interrupt controllers, master and slave (8259 type) |
| `0020`–`0033` | System: reset and power, non-maskable interrupt mask, machine ID (`0030`, `0031`), serial ID ROM (`0032`) |
| `0040`–`0046`, `0050`–`0056` | Two interval timer chips (8253 type) |
| `0060` | Timer control and interrupt status |
| `0068`–`006B`, `006C` | Second interval timer; a timing-related port the driver does not identify |
| `0070`, `0080` | Real-time clock data and select |
| `00A0`–`00AF`, `00B0`–`00BF` | Two DMA controllers (µPD71071 type) |
| `0200`–`020F` | Floppy controller (MB8877A type) and drive control |
| `0400`, `0404` | Video port the driver does not identify; hide the low-memory devices |
| `0440`–`045F` | Display controller, output control, sprite controller |
| `0480` | System ROM / RAM switch |
| `048A`, `0490`, `0491` | IC memory card status and bank |
| `04C0`–`04CF` | CD-ROM controller |
| `04D0`–`04D3`, `04D6` | Pad ports in, pad port out |
| `04D5` | Sound mute |
| `04D8`–`04DE` | FM sound chip |
| `04E0`–`04E3` | Volume |
| `04E8`–`04EF` | Sound interrupt status and control |
| `04F0`–`04FB` | PCM chip registers |
| `05C8`–`05CB` | Video port block whose functions are not read yet |
| `05E8`–`05EF` | RAM size, speed mode |
| `0600`–`0607` | Keyboard controller |
| `0A00`–`0A0B` | Serial port (8251 type) |
| `3000` upward | Settings RAM on even addresses; the driver's comment and its map disagree on the extent |
| `FD90`–`FDA3` | Palette and video output |
| `FF80`–`FFFF` | Mirror of the memory-mapped video and font registers |

Not present on the Marty: the SCSI ports at `0C30` \[M-MAP]. Which of the
serial port, printer port and keyboard port exist on each console model is
`unknown` (the keyboard port exists per \[WP]).

## 6. Interrupts

`single-source (MAME)` \[M-DRV]: timer 0, keyboard 1, serial 2, floppy 6,
cascade 7, SCSI 8 (absent here), CD-ROM 9, vertical blank 11, printer 12,
sound and mouse 13. DMA channels: floppy on channel 0, SCSI on channel 1
(absent here), CD-ROM on channel 3 \[M-CLK]. Edge or level mode, the priority set-up the system ROM
programs, and the unused lines are not established here.

## 7. Video

Sources: \[M-VID] (`single-source (MAME)`) and \[WP]. The driver header says
its video emulation is far from complete, so this section is a lead, not a
contract.

- Video memory: 512 KiB, plus 128 KiB of sprite RAM \[WP]\[M-MAP]. The board drawing shows four 1-megabit video RAM chips and one 64K × 16 RAM \[M-DRV] (`inferred` match).
- Two layers, or one layer that uses all of the memory. Colour depths: 16 colours, 256 colours, 32 768 colours \[WP]\[M-VID].
- A display controller with 32 sixteen-bit registers: horizontal and vertical sync widths and totals, a display window per layer (horizontal and vertical start and end), and per layer a frame start address, a horizontal adjust and two address offsets; one zoom register with a 4-bit horizontal and a 4-bit vertical factor per layer; three control registers. Control register 1 selects the dot clock: 28.6363, 24.5454, 25.175 or 21.0525 MHz \[M-VID].
- Sprites: up to 1024, 16 × 16 pixels, drawn by the sprite controller **into video memory** (a layer), not composed at output time \[M-DRV]\[WP]. \[TDB]'s sprite display summary agrees on 1024 sprites and on drawing into video memory, and adds (`official`, machine text): at most 896 patterns can be defined in the sprite pattern memory; each sprite entry holds a pattern number, a position and a transform flag; the hardware walks the entries by index and transfers the result to video memory; sprite display uses page 1 (layer 1) as a 256 × 512 virtual screen. Drawing takes time and has a busy flag \[M-DRV]; its rate is `unknown`.
- A text mode exists for the system software, also drawn into video memory \[M-DRV].
- Output: the Marty has composite and S-Video only. Software that programs a 31 kHz mode (640 × 480 non-interlaced) is shown interlaced at 15 kHz by the console \[WP] (`single-source`, uncited there). How the console converts, and what it does with modes it cannot show, is `unknown` and is the main model difference in video.

Missing: timing per line and per field for each mode, the register bit
layouts, the priority and palette registers, the sprite controller registers.
All are in \[TDB] sections 4.6.9, 4.7 and 4.10.2 by its table of contents.

## 8. Sound

| Source | Part | Notes |
|---|---|---|
| FM | YM3438 on the board drawing \[M-DRV]; \[WP] and \[TDB] section 5.4 (written for the computers) say YM2612 | Six channels. Same register model; the difference is the output stage. `top-opn2` models both. |
| PCM | Ricoh RF5C68 per \[WP]\[M-DRV] and \[TDB] section 5.3 (`official` for the computers); the board drawing shows a Ricoh RU6101MF | Eight channels (\[TDB]: eight voices at once), 64 KiB wave RAM (\[TDB] block diagram) seen through a 4 KiB window. Whether the RU6101MF is an RF5C68 under another marking is `unknown`. |
| CD audio | from the drive | 16-bit stereo, 44 100 Hz. |
| Buzzer | timer output | Listed as a volume source in \[G-DOC]. |

An electronic volume block sits at `04E0`–`04E3` and a mute at `04D5`
\[M-DRV]. \[TDB]'s block diagram of the computers names an MB87078 as the
electronic volume and an AD7820 as the sampling converter; the Marty board
drawing shows a YM6063 instead, whose role is not confirmed. The mixer levels, the filters and the PCM sample rate are `unknown`.
One driver note says software relies on wave RAM powering up filled with
`FF` \[M-DRV, machine start comment] (`single-source`).

## 9. CD-ROM, floppy, IC card, settings RAM

- CD-ROM: single-speed drive behind a command interface at `04C0`–`04CF`, interrupt 9. The controller raises two kinds of interrupt, one for command status and one for the end of a DMA transfer \[M-DRV] (`single-source`). The command set, status codes, timing and subcode port are not written up yet. The board drawing shows parts whose roles in the drive path are not identified here (MB88505, YM6063, LC7881).
- Disc format: standard CD-ROM with ISO 9660 and audio tracks; the system software boots a loader from the disc. No copy protection is reported in the sources read. `unknown` until the boot path is traced.
- Floppy: one 3.5-inch drive on an MB8877A-type controller. The system software uses the 1232 KiB format and not the 1440 KiB format \[WP] (`single-source`, uncited there). Disk images commonly used: D77 / D88 and raw sector images \[G-DOC].
- IC memory card: a JEIDA / PCMCIA type 1 slot seen through a 1 MiB window with a bank register. Battery-backed RAM cards appear as a drive; a card modem was sold \[WP]\[M-DRV].
- Settings RAM: 8 KiB, battery-backed, holds the system configuration \[M-MAP]\[G-DOC]. It is console storage, not game storage.

## 10. Controls

- Two 9-pin pad ports. Pad: four directions, A, B, Run, Select, and on the Marty pad an extra Zoom button \[G-DOC]\[WP]. Run and Select are wired as left+right and up+down pressed together \[WP] (`single-source`, uncited there).
- Six-button pad for some titles \[G-DOC]\[WP].
- Mouse on a pad port: a clocked nibble protocol driven through the pad output port \[M-DRV] (`single-source`). Many titles written for the computers expect it.
- Keyboard: optional, on its own port; some computer titles cannot be used without it \[WP].

## 11. Firmware

Required, never in the repository, identified by SHA-1. Two packagings of the
same content exist.

Two 2 MiB mask ROMs, as on the Marty board:

| File | Content, in file order | SHA-1 per \[M-ROM] | SHA-1 per \[RB] |
|---|---|---|---|
| `mrom.m36` | operating system ROM (512 KiB), extension ROM parts 0–2 (1.5 MiB) | `5721c5f9657c570638352fa9acac57fa8d0b94bd` | `ee44bb11ce65086e9a982a375d23b3a50e9c4517` |
| `mrom.m37` | extension ROM part 3 (512 KiB), 20-dot font (512 KiB), dictionary (512 KiB), font (256 KiB), system ROM (256 KiB) | `e273b5fa618373bdf7536495cd53c8aac1cce9a5` | `0f2ccf38a5e1b8d96251d66b61a953a3617546b4` |

The two sources give different hashes for files of the same name and size.
Two dumps, or one dump in two byte orders: `unknown`, see Open questions. The
layout inside the files is `consensus` (\[M-ROM] load order and \[RB]).

Split files (Marty 2 packaging), SHA-1 per \[M-ROM], confirmed by \[RB] where
it lists the file:

| Role | Size | SHA-1 |
|---|---|---|
| System ROM | 256 KiB | `7b1c97fa778986134104a6964c8fe13e3654f52e` |
| Operating system ROM | 512 KiB | `99cd51c5677288ad8ef711b4ac25d981fd586884` |
| Font | 256 KiB | `a216482ea3162f348fcf77fea78e0b2e4288091a` |
| Dictionary | 512 KiB | `7564020dba71deee27184824b84dbbbb7c72aa4e` |
| Extension 0 | 512 KiB | `1611fc4683dab72e56a5d0ee0f757e5878900b31` |
| Extension 1 | 512 KiB | `167d8ae47312cdaa30b8597144f60f54ce9f74d3` |
| Extension 2 | 512 KiB | `b2ed2ba42b8132d139480484fe116ba7774e1604` |
| Extension 3 | 512 KiB | `19b669aa6488bdaf8569e89b1b1067e51246a768` |
| Serial ID (optional) | 32 bytes | `e4d3be54e66931c947993ded9ddbae716ad51ca5` |

The Car Marty has its own system ROM (`e6c359177e4e9fb5bbb7989c6bbf6e95c091fd88`)
and four extension ROMs \[M-ROM]. The font and dictionary are shared with the
FM Towns II computers; the system, operating system and extension ROMs are
specific to the console.

Free replacement: \[G-DOC] says it recognizes replacement ROMs from the "Free
FM Towns Project". Whether that project covers the console's system and
extension ROMs is `unknown`. Until checked, the firmware is required.

## 12. Library and compatibility

Not catalogued. The sources agree there is no complete list of which FM Towns
titles run on the console. Reasons given for failures, all `single-source`
(forum and encyclopedia text): more than 2 MB of RAM needed; a hard disk or a
second floppy drive needed; a keyboard needed to start; a display mode the
console cannot show; processor speed. Library size and the share that needs
each item are `unknown`.

## 13. What TopEmu already has

| Need | Crate | Fit |
|---|---|---|
| FM sound | `top-opn2` | Models the YM2612 and the YM3438; reused as is. The clock and the board mix are new. |
| PCM sound | `top-audio` (`rf5c164`) | The Mega CD chip is the RF5C164, a relative of the RF5C68; the existing unknown U-0022 records that their internal differences are not documented. Shared: the eight-channel model, the wave RAM and the register model. To check: address width, output width, clock divider, and the board-specific epoch code that sits in the same file today. |
| Disc media | `top-disc` | `CdMedia`, `FrameSource`, layout, Mode 1 correction and ISO 9660 are reused. The drive and its command interface are new. |
| 8086-family processor | `top-v30mz` | A skeleton of the WonderSwan processor exists outside the workspace. The 386 is its own crate; section 13.1 lists what could be shared later. |
| Interrupt controller, interval timer, DMA controller, serial chip, floppy controller, real-time clock | none found | A search of `crates/` for these part families found no chip crate. All are new, and all are standard parts that other planned systems may share. |
| State, time, bus | `top-state`, `top-time`, `top-bus` | As for every family. |

### 13.1 A shared x86 decoder, later

Not now: the WonderSwan core is 16-bit only with its own clock table, and
neither core is finished. What the two could share once both exist:

- the ModRM effective-address forms of the 16-bit encoding;
- the flag computation of the 8-bit and 16-bit arithmetic group;
- the one-byte opcode map up to the 80186 set, as data;
- the disassembler's operand formatting.

What cannot be shared: operand-size and address-size prefixes, the SIB byte,
the two-byte map, descriptors and privilege checks, paging, exceptions with
restart, and every timing table.

## 14. What is missing before the plan

1. Read \[TDB] in full, from the page images (only four passages were sampled so far): memory and I/O maps, interrupt and DMA assignment, timers, display controller, sprite controller, palette and priority, sound routing, CD-ROM commands, floppy, pad and mouse, IC card. Replace `single-source (MAME)` rows by `official` where the book confirms them and record every disagreement.
2. Find a source for what the console changes relative to the computers (the book predates or barely covers it): the 15 kHz output path, the extension ROM, the pad Zoom button, the boot menu, the missing devices.
3. Clock tree as exact rationals (section 2).
4. The 386 feature census design (section 3) and the processor specification from \[I-PRM].
5. Test programs: confirm licence and content of the items in section 15, and find the "FM Towns hardware tests" that \[G-README] names.
6. Choose the reference emulator (section 16) and pin revisions.
7. File the unknowns of this note as `U-47xx` files.

## 15. Test programs

| Suite | What | Licence | Status |
|---|---|---|---|
| SingleStepTests `80386` \[T-SST] | Hardware-generated single-instruction tests from a 386EX; real mode only when announced | to check | The 386EX is not the 386SX: differences must be listed before use. |
| `test386.asm` \[T-386] | Self-checking 386 test image that replaces the system ROM; covers protected mode, virtual 8086 mode and task switching | to check | Needs a minimal machine around the processor crate. |
| FM Towns hardware tests | Named by \[G-README] as its accuracy reference | `unknown` | Not located yet. |

## 16. Reference emulator candidates

Not decided. Candidates, with what is known from their own documentation:

| Candidate | Notes |
|---|---|
| Tsugaru (`captainys/TOWNSEMU`) | FM Towns emulator; its change log is reported to record passing an extended `test386` in a high-fidelity mode \[TSG]. Console model support to confirm. |
| Geartowns (`drhelius/Geartowns`) | New (2026), GPLv3, Marty model, built-in debugger; lists both 386 test suites as pass criteria \[G-README]\[G-DOC]. |
| MAME `fmtmarty` | Marked not working; its video is described as far from complete \[M-DRV]. Useful for maps and media facts, not as the contract. |
| MiSTer Marty core | Hardware description; a second voice for timing if its source is readable. |

## Open questions

1. Which processor features does the library use (paging, virtual 8086 mode, task switching)? Section 3.
2. Does the 24-bit map reach video memory through segment bases or through page tables?
3. Exact clocks: timers, FM chip, PCM chip, dot clocks, CD controller. Section 2.
4. Is the Ricoh RU6101MF an RF5C68, and how does it differ from the RF5C164 that `top-audio` models?
5. How does the console show 31 kHz modes on a 15 kHz output, and what happens to modes it cannot show?
6. Sprite drawing rate and the busy flag timing.
7. CD-ROM command set, status timing and seek times of the console's drive.
8. Why do \[M-ROM] and \[RB] give different SHA-1 values for `mrom.m36` and `mrom.m37`?
9. RAM expansion: does a 4 MB expansion exist for the console?
10. Which peripheral ports exist on each console model, and what does the Car Marty add (navigation hardware) or remove?
11. Does a free replacement for the system ROM exist that boots the console configuration?
12. Overlap of the two video memory views in the 24-bit map (section 4).

## References

| Key | Source |
|---|---|
| \[TDB] | Chiba N., *FM TOWNS Technical Databook*, 3rd revised edition, ASCII, 1994. Scan: <https://archive.org/details/3FmTowns>. Sampled only, through the scan's machine-read text: section 3.4.1 and Table I-3-24 (timers), the sprite display summary in chapter 4, sections 5.3 and 5.4 (PCM and FM), the hardware block diagram in chapter 1. The book describes the computers and mentions the Marty once, in a history note. |
| \[I-PRM] | Intel, *80386 Programmer's Reference Manual*, 1986. Not re-read for this note; edition and page numbers are pinned in the processor specification. |
| \[I-SX] | Intel, *386 SX Microprocessor* data sheet. Same remark. |
| \[M-DRV] | `ref: mame@938df4c2bfd607a4632619e2fa91a1e5145cda25:src/mame/fujitsu/fmtowns.cpp:1-222` (model table, port list, interrupt list, machine IDs, board drawing) and `:2854-2870` (console configuration). |
| \[M-MAP] | Same file, `:2030-2052` (console memory map) and `:2152-2206` (16-bit I/O map). |
| \[M-ROM] | Same file, `:2962-3008` (firmware sizes and hashes; media facts only). |
| \[M-CLK] | Same file, `:2641-2670` (sound and timer clocks) and `:1192`, `:1776`, `:2706-2716` (DMA channel wiring). |
| \[M-VID] | `ref: mame@938df4c2bfd607a4632619e2fa91a1e5145cda25:src/mame/fujitsu/fmtowns_v.cpp:1-60`. |
| \[G-DOC] | Geartowns core documentation, <https://docs.libretro.com/library/geartowns/> (page dated 2026-12-01). |
| \[G-README] | <https://github.com/drhelius/Geartowns/blob/main/README.md>. Known from a search summary only; not read. |
| \[RB] | RetroBIOS, Fujitsu page, <https://abdess.github.io/retrobios/systems/fujitsu/>. |
| \[FTK] | fmtownskit README, <https://github.com/vs-sr-dev/fmtownskit>. Known from a search summary only; takes its ports from MAME. |
| \[WP] | Wikipedia, "FM Towns Marty", <https://en.wikipedia.org/wiki/FM_Towns_Marty>, read 2026-12-23. Many statements there carry no citation; they are marked above. |
| \[TSG] | <https://github.com/captainys/TOWNSEMU>. Known from a search summary only. |
| \[T-SST] | <https://github.com/SingleStepTests/80386>. Known from a search summary only. |
| \[T-386] | <https://github.com/barotto/test386.asm>. Known from a search summary only. |
