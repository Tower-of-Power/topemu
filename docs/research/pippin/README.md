<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin: hardware research

- **Date:** 2026-12-23
- **Slug:** `pippin`. Unknown range: U-5000..U-5099.
- **Status:** research note for a planned system. No code. The plan is in [plan.md](plan.md).
- **Scope:** the consoles only (Bandai Pippin Atmark, Bandai Pippin @WORLD, Katz Media KMP 2000). No Macintosh model is in scope.

**Provenance.** Documentation-class sources only. The author opened no emulator
source, no vendor source and no firmware disassembly. In this session the
Pippin developer documents on the usual archive mirrors and the community wiki
refused automated fetches (HTTP 402, 403, 404), so only the encyclopedia
article \[R1] was re-read. Claims about the PowerPC 603 were later checked
against the manufacturer manuals \[R2]\[R3]. Claims about the board are recalled from the
Apple developer notes and community hardware write-ups \[R4]\[R5]\[R6] and
are marked `recalled`. **A first-hand re-read of \[R4] and \[R5] is the first
research ticket of the plan (R-DOCS)**, and every `recalled` row is an input
to it.

Confidence levels used below:

- `manual`: stated by a manufacturer manual the author has read before (section given).
- `secondary`: stated by an encyclopedia or community page read in this session.
- `recalled`: remembered from documentation, not re-read in this session. Treat as a lead.
- `unknown`: not known. An unknown number is proposed; the file is written when code reaches it.

## 1. What the machine is

A PowerPC Macintosh without a keyboard, built into a console case. It runs a
cut-down System 7.5.2 from each game disc \[R1] (`secondary`). The ROM is a
4 MB Macintosh Toolbox ROM with the 68k emulator, as on the Power Macintosh
models of the same period (`recalled` \[R5]). A title is a Macintosh
application on a bootable HFS disc that carries its own System Folder. There
is no console-specific game API to imitate at a high level: the Toolbox, the
68k emulator and QuickDraw run as guest code. **The machine must be emulated at
hardware level with the real ROM.**

**Correction to the planning notes.** The notes described the board as
"PCI-less, derived from the Power Macintosh 6100". The evidence points the
other way: the docking connector is a PCI riser \[R1] (`secondary`), and the
"Grand Central" I/O controller exists only on the PCI generation of Power
Macintosh boards (`recalled` \[R5]). The plan treats the board as a cut-down
**PCI-generation** design with no PCI slots inside the console: host bridge
and memory controller, one I/O controller behind it, on-board video. No PCI
card is in scope, but the configuration-space accesses that the ROM makes at
boot are.

## 2. Inventory

### 2.1 Processor

| Item | Value | Confidence |
|---|---|---|
| Part | PowerPC 603 (MPC603 / PPC603, the original part, not the 603e) | `secondary` \[R1] |
| Core clock | 66 MHz nominal. The exact crystal and PLL ratio are not known: U-5020 | `secondary` \[R1]; ratio `unknown` |
| Bus clock | Not stated. 33 MHz (2:1) is the likely strap: U-5020 | `unknown` |
| Architecture | 32-bit PowerPC, big-endian operation; user, supervisor and virtual-environment levels | `manual` \[R3] ch. 1 |
| Registers | 32 GPR, 32 FPR (64-bit), CR, XER, LR, CTR, FPSCR, MSR, PVR, SRR0/1, SPRG0–3, DSISR, DAR, SDR1, DEC, TBL/TBU, EAR, 4 IBAT + 4 DBAT pairs, 16 segment registers | `manual` \[R3] ch. 2 |
| 603-specific registers | HID0, IABR, and the table-search registers DMISS, DCMP, HASH1, HASH2, IMISS, ICMP, RPA | `manual` \[R2] ch. 2 |
| MMU | Block translation (BAT), segmented pages with a hashed page table in memory, 64-entry two-way instruction and data TLBs. The 603 does **not** walk the page table in hardware: a TLB miss raises one of three exceptions and system software loads the TLB with `tlbld` / `tlbli`. `MSR[TGPR]` swaps GPR0–3 for four temporaries during the handler | `manual` \[R2] ch. 5 |
| Caches | 8 KiB instruction and 8 KiB data, two-way, 32-byte lines | `manual` \[R2] ch. 3 |
| FPU | IEEE 754 single and double, with `fmadd`-class fused operations and the optional `fres`, `frsqrte`, `fsel`, `stfiwx`. No `fsqrt` | `manual` \[R2] ch. 2 |
| Timers | 64-bit time base and 32-bit decrementer, both stepped once per four bus clocks | `manual` \[R2] p. 2-6 |
| Exceptions | Vectors at `0x00100`..`0x01400` with prefix `0xFFF` when `MSR[IP]` is set: reset, machine check, DSI, ISI, external, alignment, program, FP unavailable, decrementer, system call, trace, and the 603 additions (ITLB miss `0x1000`, DTLB load miss `0x1100`, DTLB store miss `0x1200`, instruction address breakpoint `0x1300`, system management `0x1400`) | `manual` \[R2] ch. 4 |
| Version | `PVR` is `0x00030302` on one console: U-5001 | console \[R13] part 5; upper half `manual` \[R2] |

This is a new processor family for TopEmu. Nothing in `crates/` decodes
PowerPC.

### 2.2 Memory

| Item | Value | Confidence |
|---|---|---|
| RAM | 6 MB on the Atmark: banks of 4 MB and 1 MB, and the 1 MB frame buffer \[R7]. The article gives 8 MB for the @WORLD in one place; the KMP 2000 has more on board, figure not given: U-5022 | `secondary` \[R1]; split `reference` |
| Video memory | 1 MB with its own address range | `reference` \[R7]; "1 MB of the on-board RAM" `secondary` |
| Expansion | Memory modules of 2, 4, 8 and 16 MB. The chipset limits the total to 32 MB; the system software addresses up to 37 MB | `secondary` \[R1] |
| ROM | 4 MB, on a 120-pin plug-in board. Early boards use flash, later ones mask ROM | `secondary` (search extract of the community wiki) |
| Non-volatile storage | 128 KB of flash for settings and saved data: an Am29F010 at `0x40000000`, one byte in the top lane of each word, data lines in reverse order. What the system software does with it is U-5080 | `secondary` \[R1]; part and address `reference` \[R8] |
| Parameter RAM and clock | Held by the Cuda microcontroller, as on other Macintosh boards of the generation | `recalled` \[R5] |

### 2.3 Board and memory map

| Block | What is believed | Confidence |
|---|---|---|
| Host bridge and memory controller | "Aspen": four RAM banks, ROM, the expansion bus with its configuration space, eight general-purpose pins | `reference` \[R7] |
| I/O controller | "Grand Central", device 16 of the expansion bus: interrupt controller, eleven descriptor-based DMA channels, two SCSI blocks, serial, VIA/Cuda, audio, floppy, and six chip selects | `reference` \[R7] |
| Video | "Taos": frame buffer of 1 MB, RGB and encoded television output, convolution filter. An "Athens" clock generator with a 20 MHz crystal (I2C address `0x29`) and a Bt856 television encoder (`0x44`) | `reference` \[R7] |
| ROM address | `0xFFC00000`..`0xFFFFFFFF`, so that the reset vector `0xFFF00100` falls inside it | `reference` \[R7]; `manual` for the vector \[R3] |
| RAM address | Bank `n` at `n` × 16 MB | `reference` \[R7] |
| I/O base, register offsets, interrupt numbers, DMA channels | In the header of `crates/top-pippin` and in its `map` module | `reference` \[R7] |

The Open Firmware tree of two consoles \[R13] confirms the ROM, the video controller
and its frame buffer, the memory controller, and the serial, audio, floppy, VIA,
MESH and parameter RAM blocks of the I/O controller at the addresses above.
No Apple document with the map was found. The rows come from reading the
sources of two emulators \[R7] \[R8], one derived from the other. They are not independent
evidence of the hardware: U-5021 stays open for that, and no longer blocks the
bus decode.

### 2.4 Video

| Item | Value | Confidence |
|---|---|---|
| Resolution | 640×480 | `secondary` \[R1] |
| Depth | 8 bits (indexed, with a colour table) and 16 bits (5-5-5 direct) | `secondary` \[R1]; pixel format `recalled` |
| Outputs | VGA, S-Video and composite; NTSC and PAL selected by a switch | `secondary` \[R1] |
| Convolution | For interlaced television output the video chip blends adjacent lines to reduce flicker. The kernel weights and whether 16-bit modes use it are not known: U-5041 | `recalled` \[R4]; weights `unknown` |
| Timing, VGA | 640×480 at about 60 Hz. The standard dot clock for that mode is 25.175 MHz with 800×525 total; whether the Pippin uses the VGA or the Macintosh 66.67 Hz timing is not known: U-5040 | `unknown` |
| Timing, NTSC | 525 lines per frame, two fields, field rate 60000/1001 Hz, colour subcarrier 315/88 MHz | standard |
| Timing, PAL | 625 lines per frame, two fields, field rate 50 Hz, colour subcarrier 4.43361875 MHz | standard |
| Dot clocks for television output, active window and overscan | Not known: U-5040 | `unknown` |
| Vertical-blank interrupt | Input `0x1C` of the I/O controller, raised by bit 21 of the video controller's interrupt registers. That is the bit of pin 6, the vertical sync; bit 29 is another candidate: U-5023 | input: console \[R13] part 5; bit `reference` \[R9], one source |
| Registers | Word registers from `0xF0800000`, fields at the most significant end. `0x00` frame-buffer address, `0x04` row length in bytes, `0x08` depth (bit 31: 16-bit), `0x0C` mode (2 bits: progressive; interlaced; interlaced with convolution; the same with scaling), `0x10`..`0x1C` field starts, active start, convolution end, `0x20` control (bit 24: output on), `0x2C`..`0x64` horizontal and vertical timing, `0x68`..`0x74` pins, `0x78`..`0x80` and `0x90` interrupt levels, enables, clear and set, `0x8C` version (`0xA5`) | `reference` \[R7]; scale of the address U-5043 |
| Output switch | Pins 0 to 2, active low: PAL, NTSC, VGA. Pin 4 is the closed disc tray, pin 6 the vertical sync | `reference` \[R7] |

There is no sprite or tile hardware and no 3D chip. Every pixel is written by
guest code. The video device is a frame-buffer scan-out plus a colour table,
a mode register set and the filter.

### 2.5 Audio

| Item | Value | Confidence |
|---|---|---|
| Format | 16-bit stereo at 44.1 kHz, line outputs and a headphone jack | `secondary` \[R1] |
| Codec | An AWACS-class serial codec fed by a DMA channel of the I/O controller; a second channel carries input | `recalled` \[R5] |
| Rates and register layout | 22.5792 MHz divided by 512 to 3072; in the header of `crates/top-awacs`, open details in U-5050 | `reference` |
| CD audio | Analogue from the drive to the speaker. The machine adds it at full level, as MAME does (`pippin.cpp` 198-204); the way through the input of the codec is open (U-5050) | `reference` |

### 2.6 Disc drive and media

| Item | Value | Confidence |
|---|---|---|
| Drive | 4× CD-ROM, Matsushita CR-504-L | `secondary` \[R1], photograph \[R12] |
| Interface | SCSI, internal. The KMP 2000 can have an external 50-pin SCSI port | `secondary` \[R1] for the external port; internal SCSI `recalled` |
| Controller | "MESH", a relative of the 53C9x family, in the I/O controller's second SCSI block; the drive has SCSI number 3 (U-5055) | controller: console \[R13] part 5; number `reference` \[R8] |
| Drive identity | The ROM and the disc driver may test the INQUIRY strings and use vendor audio commands: U-5056. The machine answers with a CR-504-L | `unknown` |
| Disc format | Mode 1 data track with an Apple partition map and an HFS volume that holds a System Folder; optional audio tracks | `recalled` \[R4] |
| Protection | No physical protection. Retail ROMs verify a signature carried on the disc before booting it; see 2.9 | `secondary` |

### 2.7 Controllers and ports

| Item | Value | Confidence |
|---|---|---|
| Controller bus | Apple Desktop Bus on a console-specific connector; two ports | `secondary` \[R1] |
| Standard controller | "AppleJack": direction pad, trackball (a relative pointing device), face and shoulder buttons. A wireless version exists | `secondary` \[R1]; 18 switch numbers (`official`), 13 of them with a known switch (`reference`); address, handler ID and packet in `crates/top-machine-pippin/src/applejack.rs`, open details in U-5066 |
| Other ADB devices | Keyboard and mouse work as on a Macintosh; several titles expect a keyboard or accept one | `recalled` |
| ADB transceiver | The Cuda microcontroller, reached through a VIA shift register and three handshake lines | `recalled` \[R5] |
| Serial | Two ports on an SCC (8530 family); one is GeoPort-capable and carries the modem (14.4 kbit/s, later 33.6 kbit/s) | `secondary` \[R1]; chip `recalled` |
| Expansion | PCI riser on the underside for docking stations; the floppy drive exists only in a dock | `secondary` \[R1] |

### 2.8 Interrupts

One external interrupt line into the processor, driven by the I/O
controller's interrupt controller (mask, pending and level registers).
Sources expected: SCSI, the DMA channels, the SCC channels, the VIA (Cuda),
audio, video blanking, and the expansion connector. The decrementer is
internal to the processor. The numbers are in `crates/top-pippin/src/map.rs`
(`reference` \[R7]). The input of the video controller, `0x1C`, is
that of the consoles' own firmware \[R13].

### 2.9 Firmware

| Item | Value | Confidence |
|---|---|---|
| Required | One 4 MB ROM image. There is no free replacement and writing one is out of the question: it would be a Macintosh Toolbox | certain |
| Identity | By SHA-1 only: the table below | — |

Known images. Each complete image has 4 MiB; the retail 1.0 image is in four
chips of 1 MiB. Nobody opened an image for this table.

| Revision | Date | SHA-1 | Confidence |
|---|---|---|---|
| "Golden Master", in flash | 1996-01-28 | `eb8739cab1807c6c7c51acc7f4a3afc1f9c6ddbb` | `reference` \[R8], which lists the same image a second time as a pre-release |
| 1.0, chips `341s0251` to `341s0254` | — | `2f63e215260a42fb7c5f2364682d5e8c0604646f`, `e29c764816755662693b25f1fb3c24faef4e9470`, `d46ce4d87ca1120dfe2cf2ba01451f035992b6f6`, `7cbf5d6999e890f5e9ab2bc4b10ca897c4dc2016` | `reference` \[R8] |
| 1.2 | 1996-06-28 | `3fa02e9b0fa702ac6e02edc08911eac8b50e2d1f` | `reference` \[R8]; the date also in \[R13] part 5 |
| 1.3 | 1996-09-20 | `8e512af6e34dd823f3defec77d43ecbff1ecad54` | `reference` \[R8] \[R9] |

Each 1.0 chip gives 16 bits of the 64-bit word, with its two bytes exchanged:
`341s0254` the first 16 bits, then `0253`, `0252` and `0251` \[R8].

What the revisions do differently:

| Point | Developer and Golden Master | 1.0 | 1.2 | 1.3 | Confidence |
|---|---|---|---|---|---|
| Checks the disc at startup | no | yes | yes | no | `secondary` \[R13] parts 6 and 9, \[R6]. \[R6] also says that the 1.2 of American consoles does not check: U-5082 |
| Starts from | — | internal drive | internal drive | internal drive | `secondary` \[R13] parts 4 and 9. \[R6] says that a dongle opens external drives on 1.2 and 1.3 |
| Name in the Open Firmware tree | — | — | `PipPCI.` | `PipPCI2.` | console \[R13] part 5 |
| Drives | — | — | — | accepts more types | `secondary` \[R6], search extract |

### 2.9.1 Disc authentication

From the analysis of the 1.0 and 1.2 images in \[R13] parts 6 and 7, unless a
line says otherwise. Confidence `secondary`: one author, with the calculation
repeated by a reader of part 7. Apple's own description \[R14] agrees in outline.

- **When.** Each time the console tries to start from an HFS volume on a disc.
  The check is a code resource in the ROM. The 1.2 and 1.3 images have the same
  resource, but 1.3 does not run it at startup.
- **Where the signed file is.** Two 32-bit words at the end of the 512-byte
  block that holds the volume's master directory block (byte 1024 of the
  volume): the position of the file, in blocks of 512 bytes from the start of
  the volume, and its size in bytes. The name and folder do not matter.
- **What the file holds**, big-endian:

  | Offset | Bytes | Content |
  |---|---|---|
  | 0 | 4 | Position of the byte with the signature size, which is also the length of the signed part |
  | 4 | 4 | Zero |
  | 8 | 64 | Copyright text |
  | 72 | 4 | Size of a chunk, 128 KiB |
  | 76 | 4 | Number of chunks, N |
  | 80 | 16 × N | MD5 digest of each chunk of the volume, in order |
  | 80 + 16 N | 16 | Zeros, the last byte being the signature size, 45 |
  | 96 + 16 N | 48 | Three bytes of padding and the signature |

- **What is checked.** First the RSA signature (360-bit modulus, exponent
  65537) of the MD5 digest of the part of the file before it. Then six chunks:
  the first one of the volume and five that the ROM picks at random.
- **What the digests leave out.** The blocks of the signed file and most of the
  master directory block count as zeros.
- **What is not covered.** The partition map, other partitions and audio
  tracks: only the volume that starts the console.
- **On failure** of any step the disc is not used.

For the emulator this means: a faithful copy of a retail disc passes on its
own, and a changed one may pass on one start and fail on the next.

The emulator never patches the ROM. A disc that a retail ROM refuses is
refused in TopEmu too; the user can choose a ROM revision without the check.
Signed retail discs pass the check on their own, so no bypass is needed for
the retail library.

### 2.10 Models, regions and library

| Model | Region | Notes | Confidence |
|---|---|---|---|
| Bandai Pippin Atmark | Japan, 1996 | 6 MB, white or black case | `secondary` \[R1] |
| Bandai Pippin @WORLD | United States, 1996 | Same board; the article gives 8 MB in one place | `secondary` \[R1] |
| Katz Media KMP 2000 | Europe and Canada, 1997 | ROM 1.3, optional external SCSI | `secondary` \[R1] |

About 42,000 consoles were sold \[R1]. The library is under one hundred
titles and the published counts disagree (U-5090 asks for a title list by
disc hash). Many titles are multimedia discs, and many are hybrid discs that
also run on a Macintosh. No title needs special hardware beyond the modem
(network titles) and, for some, a keyboard.

## 3. What TopEmu already has

| Need | Existing crate | Fit |
|---|---|---|
| Time base, scheduler, savestates | `top-time`, `top-state`, `top-state-derive` | Reused as they are. A new time domain is needed |
| Bus and observation interfaces | `top-bus` | Reused. A PowerPC bus needs a fault result (machine check, DSI); see KERNEL-GAP in the plan |
| Disc images and CD-ROM sectors | `top-disc` (`cdrom`, `layout`, `media`, `iso9660`) | Sector access is reused. There is no HFS or partition-map reader |
| SCSI | `top-huc6272` (`scsi`, PC-FX) | A SCSI target for a CD drive exists inside one chip crate. It is not shared |
| Audio output and resampling | `top-audio` | Reused |
| Deterministic floating point | `top-v810` (`float`, single precision only) | Not enough: PowerPC needs double precision and fused multiply-add |
| 32-bit RISC cores with caches | `top-sh7604`, `top-arm`, `top-v810` | Patterns to follow (table decode, state structs). No code is shared |
| Machine assembly pattern | `top-a8` + `top-machine-a8` | The model for `top-pippin` + `top-machine-pippin` |
| Modem and serial line | The XBAND and bench line abstraction | To be reused for the GeoPort modem |

New: the PowerPC core, soft-float for doubles, the host bridge, the I/O
controller with its DMA engine, the 53C9x SCSI chip, the SCC, the VIA and
Cuda, ADB and its devices, the audio codec, the video chip, the flash, and
HFS identification for the library.

## 4. Test material

| Suite | What it covers | Licence | Note |
|---|---|---|---|
| Our own instruction vectors | Each PowerPC instruction form against the manual's definition | ours | Must be written; there is no public single-step vector set for PowerPC that the author knows of (U-5002) |
| Hardware test programs for later PowerPC consoles | Integer and floating-point instruction results | to be checked | Different processor (750 class); usable only for the common user-level instruction set. R-TESTS decides |
| The ROM's own power-on self test | RAM sizing, checksum, device probing | — | A boot milestone, not a test suite |
| Apple diagnostics discs | Board devices | proprietary | Named only; not distributed |

No Pippin-specific test ROM suite is known. Bring-up evidence will be the
ROM's boot progress, then comparison with the reference emulator at the
device-register level.

## 5. Reference emulator

**MAME** (`pippin`), at commit `43299ee947b34307404b8c726a19cefd1357d1ad`. **DingusPPC**, at
commit `82aa59be4a51fd1c891925433d8afe2f6477fb49`, is the comparison.

| Emulator | Licence | How far it takes the console, by its own documents | Use here |
|---|---|---|---|
| MAME | BSD-3-Clause for these files | The driver has carried no "not working" flag since 2026-09-02. Of 88 entries in its software list, 63 are marked working and 3 partly \[R8] | Reference for the board |
| DingusPPC | GPL-3.0 | "Early implementations" of the Pippin (user manual). An open report says that one game stops it (issue 138) | Comparison; first source for what MAME does not name |
| ClassicMac, folder `pippin/` (a QEMU machine), at `980eb68d488446e0c9ca05b80b48367bf3e62626` | GPL-2.0-or-later in the file headers, MIT for the repository | Its reports say that several games run | Comparison; the only one that raises a vertical-blank interrupt \[R9] |
| QEMU (`target/ppc`) | GPL-2.0 | No Pippin board | Comparison for the processor |
| SheepShaver, PearPC | GPL-2.0 | Not hardware-level for this generation | Not used |

Nobody ran any of the emulators for this choice. It rests on their documents and
sources.

Trusted for: the address map, the position and wiring of each device, the
order in which registers are used, and the flash storage.

Not trusted for:

- **Timing.** Neither emulator states a source for a clock (U-5020).
- **The television path.** Neither has the convolution filter or an interlaced
  picture (U-5040, U-5041).
- **The processor.** The manuals \[R2] \[R3] come first.
- **Independent proof.** MAME's driver thanks the DingusPPC team, so agreement
  between the two is one source, not two.
- **ClassicMac as a third witness.** Its text does not name its sources for this
  board, but its files show them. The identification value of the clock
  generator (which DingusPPC marks as guessed), the power-up values of its
  registers (which DingusPPC calls not prescribed), the memory pages that
  repeat, the blanking formulas and several names are those of DingusPPC. The
  two count as one source there. Its disc controller and flash agree with MAME,
  which had them first; whether they come from it is not known. The vertical
  blank interrupt and the behaviour of the controllers are in neither.

Where they differ:

| Point | MAME | DingusPPC | Followed |
|---|---|---|---|
| Controller of the CD-ROM drive | The second one, "MESH", which is in its list of the board's chips | The first one, 53C94 | MAME (U-5055) |
| Flash storage | 128 KB at `0x40000000` | None | MAME (U-5080) |
| Scale of the frame-buffer address | Bits 31 to 24, in units of 2 bytes | Bits 31 to 20, in bytes | MAME (U-5043) |
| Vertical sync pin of the video controller | 0 during vertical blank | 1 during vertical blank; its comment says active low | MAME (U-5023) |
| Vertical-blank interrupt | None | None; ClassicMac raises input `0x1C` | ClassicMac: the firmware of two consoles names the same input (U-5023) |
| Event whose source falls before software clears it | Dropped | Kept, as in ClassicMac | Kept: two operating-system drivers fit it \[R10] (U-5026) |

Anyone may read these sources to learn, implementers included, and no code is
copied ([CLEAN-ROOM.md](../../process/CLEAN-ROOM.md)).

## 6. Cost against value, stated plainly

- The cost is a Macintosh: a new processor family with an MMU and an FPU, and
  about ten board devices. The plan counts about 110 tickets.
- The direct value is small: under a hundred titles, many of them not games,
  on a console that sold about 42,000 units, with a ROM few people have.
- The indirect value is the PowerPC core. The same core family, extended,
  serves three later planned console generations, and the board devices (SCC,
  SCSI, VIA, ADB) are standard parts.
- The plan therefore builds in an order that pays even if the Pippin is
  never finished: the core and soft-float first, as shared crates with their
  own tests.
- Unavoidable Macintosh pieces: the host bridge, the I/O controller with its
  DMA, SCSI with a CD-ROM target, the VIA and Cuda with ADB, the SCC at least
  as a quiet device, the audio codec, the video chip. Avoidable in the first
  product: the floppy controller, the modem, PCI cards, external SCSI.

## 7. Open questions

| Unknown | Question | Blocks |
|---|---|---|
| U-5001 | Whether every console has the 603 revision that one of them shows | Nothing |
| U-5002 | Is there a public per-instruction test vector set for the PowerPC 603? | Test plan of the core |
| U-5020 | Exact crystal frequencies and the processor-to-bus clock ratio | Time base and decrementer rate |
| U-5021 | Is the memory map of the reference emulator that of the hardware? | Nothing; the decode follows the reference |
| U-5022 | On-board RAM per model, and how a bank repeats inside its window | Machine models, memory sizing by the ROM |
| U-5023 | Which bit of the video controller is the vertical blank, and how it is cleared | Nothing; one source is followed |
| U-5024 | Details of the DMA command descriptor (the channel assignment is known) | SCSI, audio |
| U-5026 | Whether an interrupt event outlives its source | Nothing; short pulses |
| U-5027 | What some registers of the host bridge read as | Nothing; probes at boot |
| U-5040 | Video timing per output (VGA, NTSC, PAL): dot clocks, totals, active window | Video |
| U-5041 | Convolution filter: weights, which depths, how it is switched | Video |
| U-5050 | Audio codec: volume steps, plugs, inputs, busy time | Audio |
| U-5055 | Whether the first SCSI controller is fitted (the drive is on the second) | Nothing |
| U-5056 | CD drive identity and vendor commands the ROM and driver rely on | Boot from disc |
| U-5066 | AppleJack: ADB handler ID, register 0 layout, trackball resolution | Input |
| U-5080 | Flash storage: how the system software uses it, and the wiring from a second source | Saves |
| U-5082 | Disc authentication: which images check, and the dongle | Explaining a refused disc |
| U-5090 | Title list by disc hash, with the titles that need a keyboard or the modem | Compatibility page |

## References

- \[R1] "Apple Pippin", Wikipedia, <https://en.wikipedia.org/wiki/Apple_Pippin>, read 2026-12-23 (partially: the first part verbatim, the rest through a summary).
- \[R2] Motorola / IBM, *PowerPC 603 RISC Microprocessor User's Manual* (MPC603UM/AD), and its successor *MPC603e & EC603e RISC Microprocessors User's Manual*: ch. 2 (registers, instruction set), ch. 3 (caches), ch. 4 (exceptions), ch. 5 (memory management). Read: the 603e manuals of 1995 and 1997, whose appendix C lists the differences of the 603. The manual of the plain 603 was not found.
- \[R3] Motorola / IBM, *PowerPC Microprocessor Family: The Programming Environments for 32-Bit Microprocessors* (MPCFPE32B/AD): ch. 2 (register set), ch. 3 (operand conventions), ch. 6 (exceptions), ch. 7 (memory management), ch. 8 (instruction set), appendix A (opcode tables). Read: revisions 1 (1997) and 2 (2001).
- \[R4] Apple Computer, Pippin developer documentation ("Pippin Technical Notes", the Pippin SDK documents, "The 66 Most Asked Questions Regarding Pippin", March 1995). The originals were not fetched; \[R14] reproduces the technical notes.
- \[R5] Apple Computer, *Developer Note* series for the PCI Power Macintosh boards and *Macintosh Technology in the Common Hardware Reference Platform* (I/O controller, DMA, Cuda, SCC, SCSI, audio). Not fetched in this session.
- \[R6] Pippin community wiki (<https://pippin.fandom.com/>): ROM revisions, memory modules, logic board. Search extracts only; the pages refused automated fetches.
- \[R7] DingusPPC, commit `82aa59be4a51fd1c891925433d8afe2f6477fb49` (GPL-3.0), read as evidence of behaviour: the files and lines are in the header of `crates/top-pippin/src/lib.rs`.
- \[R8] MAME, commit `43299ee947b34307404b8c726a19cefd1357d1ad` (BSD-3-Clause for the files used): `src/mame/apple/pippin.cpp`, `taos.cpp`, `heathrow.cpp`, `bandit.cpp`, `athensprime.cpp`, `hash/pippin.xml`; commit `81c45c5bdf00` for the change of status.
- \[R9] ClassicMac, commit `980eb68d488446e0c9ca05b80b48367bf3e62626`, folder `pippin/` (<https://github.com/amcchord/ClassicMac>): machine, video, I/O controller, SCSI and controller files, patches and hardware test; commit `a0526b1a57` for the interrupt. Read 2026-12-24.
- \[R10] Drivers of the interrupt controller on Power Macintosh machines: Linux, commit `19ccdec18fd37b0d8444f1eccf231f2e344450a2`, `arch/powerpc/platforms/powermac/pic.c` (GPL-2.0); NetBSD, commit `4133890626cf48aa23d1b706909ea90e348f8e67`, `sys/arch/macppc/macppc/pic_ohare.c` (BSD). Read 2026-12-24.
- \[R14] "Apple Pippin", Higher Intellect Vintage Wiki, <https://wiki.preterhuman.net/Apple_Pippin>, read 2026-12-24. It reproduces Apple's specifications and "Pippin Technical Notes": startup, storage, disc authentication, controller driver, `PippinVideo.h`. A copy, not the original.
- \[R11] Pippin questions and answers, MacGeek museum, <https://www.macgeek.org/museum/pippin/faq.html>, read 2026-12-24.
- \[R12] "Apple/Bandai Pippin Atmark PA-82001-S Monitoring Unit", Retrostuff, <https://retrostuff.org/2019/09/15/pippin-atmark-pa-82001-s-monitoring-unit/>, read 2026-12-24: photographs of an opened console with captions.
- \[R13] K. Kaisershot, "Exploring the Pippin ROM(s)", parts 4 to 7 and 9, <https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/> and the posts linked from it, read 2026-12-24. Part 5 and its comments print what the Open Firmware of two consoles shows: an @WORLD with ROM 1.2 and an Atmark with ROM 1.3.
