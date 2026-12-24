# Fujitsu FM Towns Marty, Marty 2 and Car Marty — hardware research

Status: phase 1 complete, r2, 2026-12-24. Slug `marty`. Unknown range
`U-4700..U-4799`. Plan: [plan.md](plan.md). Scope: the
consoles only. The FM Towns computers are out of scope, but the console is a
cut-down FM Towns, so most register facts come from FM Towns documents.

Every claim names its source by the keys in [References](#references) and
carries a confidence level from
[`CLEAN-ROOM.md`](../../process/CLEAN-ROOM.md). Three rules for this note:

- \[TDB], the *FM TOWNS Technical Databook*, describes the computers. A row
  marked `official` is official for the computers and `inferred` for the
  console, unless a console source is named next to it.
- `single-source (FMT)` marks values that \[FMT], a set of public test discs,
  expects. Its author states that they were measured on a real Marty 2, but no
  run log is published, so [`CLEAN-ROOM.md`](../../process/CLEAN-ROOM.md) does
  not allow `hw-measured` (U-4718). We read the expected ranges; we did not
  run the discs.
- \[GT] and \[FMT] have the same author. Agreement between the two is one
  voice, not `consensus`.

Nothing is copied from a reference: tables are in this project's own layout.
What nobody knows is filed as `docs/unknowns/U-47xx-*.md` and linked by number.

## 1. Models

| Model | Year | Notes |
|---|---|---|
| FM Towns Marty | 1993 | Console with a CD-ROM drive, one 3.5-inch floppy drive, an IC card slot and two pad ports. |
| FM Towns Marty 2 | 1994 | Different case and lower price; treated as the same hardware by every source. |
| TC Marty | — | Marty sold with a card modem and a printer port. |
| Car Marty | 1994 | Car unit with navigation, no floppy drive, its own system and extension ROMs. |

- 80386SX at 16 MHz, 2 MB of RAM, no SCSI, no coprocessor: \[M-DRV]\[GT], `consensus`.
- Machine identification: `0030h` = `03h` (386SX), `0031h` = `4Ah` \[GT]\[M-DRV], `consensus`. \[GT] adds that bit 7 of `0031h` reads 1 for the first 300 µs after power-on (`single-source (Geartowns)`).
- RAM: \[GT] offers 2 and 4 MB and reports the size at `05E8h` only when the expansion card is fitted; \[M-DRV] also lists a 4 MB option; \[WP] says it cannot be expanded. U-4711.
- One region (Japan), NTSC composite and S-Video output, no RGB monitor output \[WP] (`single-source`).
- The Car Marty's extra hardware is undocumented: U-4714.

## 2. Clock tree

| Source | Exact value | Drives | Level |
|---|---|---|---|
| 32 MHz crystal | 32 000 000 Hz | 386SX `CLK2`; processor clock = ÷2 = 16 000 000 Hz | crystal `single-source (MAME)`; ÷2 `official` \[I-SX] |
| same, ÷4 | 8 000 000 Hz | FM chip and PCM chip | `single-source (FMT)`, derived below |
| 4.9152 MHz crystal | 4 915 200 Hz | ÷16 = 307 200 Hz timers 0, 1, 2; ÷4 = 1 228 800 Hz timer 4 | timer rates `official` \[TDB 55–96]; divider from this crystal `inferred` |
| 28.63636 MHz crystal | 315/11 MHz | video | value `inferred` from the nominal |
| video, second rate | 270/11 MHz (24.5454…) | NTSC field generator: 1560 clocks per line | `inferred`, fits the measured line |
| 32.768 kHz crystal | 32 768 Hz | clock chip | `single-source (MAME)` |
| CD drive | 44 100 Hz samples, 75 sectors/s | CD audio and data | disc standard |

How the sound clocks follow from \[FMT]:

- Eight periods of FM timer A at its longest setting last 147 160–147 750 µs. The FM chip counts 1024 steps of 144 clocks: 8 MHz gives 147 456 µs.
- One 4096-sample PCM block lasts 195 600–197 600 µs. 8 MHz ÷ 384 = 20 833⅓ Hz gives 196 608 µs. **The PCM output rate is 62 500/3 Hz.**
- The 19.2 kHz figure in the databook is the sampling rate of the A/D converter, not the PCM rate \[TDB 169–189] (`official`).

The four dot clocks of control register 1 (28.6363, 24.5454, 25.175 and
21.0525 MHz, `official`) time the computers' monitors. On the console the
field is fixed (section 7), so they only decide how the display controller
walks inside it. How the board makes them from one video crystal is U-4705.

## 3. Processor: Intel 80386SX-16

- 32-bit registers, 16-bit data bus, 24-bit address bus \[I-SX] (`official`). Physical addresses above 16 MB wrap.
- Reset value of `EDX`: `2308h` in \[GT] (`single-source`); it names the 386SX stepping. The maker of the part does not matter unless a stepping difference appears.
- The computers place video memory and ROMs above 2 GB. The console cannot, so its physical map differs (section 4) and software must reach devices through descriptors or page tables made by the system software. Which one is U-4700.

### 3.1 How much of the 386 is needed

No document answers this. What can be said:

| Feature | Need | Basis |
|---|---|---|
| Real mode | certain | reset state, system ROM \[I-PRM] |
| 16- and 32-bit protected mode, descriptors, privilege checks, exceptions | certain | native software runs under a 32-bit DOS extender (`consensus`) |
| Paging | probable | U-4700 |
| Virtual 8086 mode | possible | a DOS extender may use it; U-4700 |
| Hardware task switch | possible | U-4700 |
| Debug and test registers | registers must exist; breakpoints expected unused | U-4700 |
| Coprocessor | absent: escape opcodes follow `CR0.EM`/`MP`/`TS` and exception 7 | `official` \[I-PRM] |

The engine must implement all of it in the end, because both processor test
suites (section 14) cover it. The census only orders the work.

### 3.2 Feature census (design)

Counters in the exact interpreter, compiled only with a `census` feature and
never part of state:

- writes to `CR0` by changed bit, `CR3` loads, `LGDT`/`LIDT`/`LLDT`/`LTR`;
- mode at each instruction: real, protected 16-bit, protected 32-bit, virtual 8086, and the privilege level;
- descriptor types loaded, limits above 1 MB, base addresses that reach a device window, expand-down segments;
- far transfers by kind: same level, call gate, interrupt gate, trap gate, task gate or task-state segment;
- page walks, page faults, accessed/dirty writes, supervisor/user pages;
- exceptions by vector, faults raised while delivering another;
- debug and test register access, `LOCK`, escape opcodes, and undefined flags that a later instruction reads.

Runs: the system ROM to its menu, the CD boot path, the floppy boot path, and
a sample of the library that is legally available to the person running it.
Output: one table per run, named by media hash. The first milestone needs only
the ROM run.

### 3.3 Timing

- \[FMT] measures 16 loops on a Marty 2, each instruction repeated 16 384 times: RAM, code fetch, video memory, sprite RAM, ROM and I/O (`single-source (FMT)`). \[GT] fits a wait table to them, in 1/256 clocks: RAM waits differ by row hit or miss, and the second half of a dword read from video memory or ROM overlaps the first (`single-source (Geartowns)`).
- Port accesses, 4096 each (`single-source (FMT)`): most reads 3570–3720 µs, most writes 2530–2640 µs; sound, palette and CD ports are slower, the settings RAM is faster.
- `006Ch`: a write holds the processor for about 1 µs; a read does not wait (`single-source (FMT)`).
- Shift, multiply and divide counts: \[I-PRM]; `DIV`/`IDIV` undefined flags have measured digests in \[FMT].

## 4. Memory map (physical, 24-bit)

`consensus` of \[M-MAP] and \[GT] for the console addresses; the content of
each window is `official` from \[TDB 10–12].

| Range | Content |
|---|---|
| `000000`–`0BFFFF` | Main RAM, 768 KiB |
| `0C0000`–`0C7FFF` | FM-R planar window to video memory, 32 KiB |
| `0C8000`–`0C8FFF` | Text RAM (start of the sprite RAM) |
| `0CA000`–`0CAFFF` | Kanji text RAM; or the 8×8 character font when `CFF99h` bit 0 is 1 |
| `0CB000`–`0CBFFF` | 8×16 character font when `CFF99h` bit 0 is 1 |
| `0CFF80`–`0CFFA0` | FM-R video, font and buzzer registers |
| `0D0000`–`0D7FFF` | Dictionary ROM, 32 KiB bank `0484h`, when `0480h` bit 0 = 1; else nothing |
| `0D8000`–`0D9FFF` | Settings RAM, 8 KiB, when `0480h` bit 0 = 1; else nothing |
| `0DA000`–`0EFFFF` | Nothing answers |
| `0F0000`–`0F7FFF` | RAM |
| `0F8000`–`0FFFFF` | Top 32 KiB of the system ROM, or RAM (`0480h` bit 1) |
| `100000`–`1FFFFF` | Main RAM to 2 MB |
| `600000`–`67FFFF` | Operating system ROM, 512 KiB |
| `680000`–`87FFFF` | Extension ROM, 2 MiB (console only) |
| `A00000`–`A7FFFF` | Video memory, two-layer view |
| `B00000`–`B7FFFF` | Video memory, single-layer view |
| `C00000`–`C1FFFF` | Sprite RAM, 128 KiB |
| `D00000`–`DFFFFF` | IC card window, 1 MiB, banked by `0490h` |
| `E80000`–`EFFFFF` | Dictionary ROM, 512 KiB |
| `F00000`–`F3FFFF` | Font ROM, 256 KiB |
| `F40000`–`F41FFF` | Settings RAM, 8 KiB, battery-backed (`consensus` of \[GT], \[FMT] and \[M-MAP]); its first 2 KiB also at the even ports `3000h`–`3FFEh` |
| `F42000`–`F47FFF` | Backup RAM, 24 KiB, battery-backed, console only (\[GT]; \[FMT] reads a checksum there) |
| `F80000`–`F80FFF` | PCM wave RAM window, 4 KiB of 64 |
| `FC0000`–`FFFFFF` | System ROM, 256 KiB, with the reset vector |

- `0404h` bit 7 = 1 replaces the windows `0C0000`–`0EFFFF` by RAM (`official`). The rows of that range hold for bit 7 = 0.
- `0486h` bits 1, 2, 3 = 1 write-protect the first, second and third 8 KiB of the backup RAM (`single-source (Geartowns)`).
- Where the console shows the 20-dot font is U-4722.
- \[M-MAP] mirrors the two-layer view over the single-layer view. \[GT] gives each its own 1 MiB block, as \[TDB] does for the computers; we follow that. The mirrors inside each block are U-4712.
- The wave RAM window sits on the low byte lane: a word read returns the even byte only and a word or dword write at an even address stores even bytes only (`single-source (FMT)`). Byte cycles work at any address, so an operand at an odd address also reaches the odd bytes that it moves with byte cycles (`single-source (Geartowns)`).
- `0020h` bit 7 protects the bytes `000008h`–`00000Bh`, the non-maskable interrupt vector, from processor and DMA writes (`single-source (FMT)`).

## 5. I/O map

Register bits are `official` from \[TDB] at the pages given; "console" marks
what \[FMT] or \[GT] adds for the Marty.

| Ports | Device | Register summary |
|---|---|---|
| `0000/0002`, `0010/0012` | two 8259-type interrupt controllers | section 6 |
| `0020` | reset cause / control | read: bit 1 shutdown, bit 0 software reset, cleared by reading; write: bit 7 vector protect, bit 6 power off, bit 0 reset |
| `0022` | power | write bit 6 power off |
| `0024`, `0025`, `0028`, `05ED` | console: capability bits; `0025h` reads `7Fh`; interrupt mask, reads `FEh` | `0028h` `single-source (FMT)`; `0025h` and `05EDh` `single-source (Geartowns)` |
| `0026/0027` | console: free-running 16-bit counter, 1 µs per step | `single-source (FMT)` use as a time base |
| `0030/0031` | machine identification | section 1 |
| `0032` | serial identification ROM | bit 7 reset, bit 6 clock, bit 5 chip select (low), bit 0 data; 256 bits |
| `0040–0046`, `0050–0056` | two 8253-type timers | below |
| `0060` | timer interrupt control | write: bit 7 clear timer 0, bit 2 sound gate, bits 1, 0 enables; read: bits 4–2 the same, bits 1, 0 timeouts |
| `0068`, `006A/006B` | console: second interval timer, 1 µs units | below |
| `006C` | 1 µs wait | section 3.3 |
| `0070`, `0080` | clock chip, MSM58321 type | `0070h` bit 7 ready, bits 3–0 data; `0080h` bit 7 select, bit 2 read, bit 1 write, bit 0 address write |
| `00A0–00AF` | DMA controller, µPD71071 type | section 6 |
| `0200–0206`, `0208–020E` | floppy controller, drive control | section 9 |
| `0400`, `0404` | resolution status; low-memory switch | |
| `0440/0442/0443`, `0448/044A`, `044C`, `0450/0452`, `0458–045B` | display controller, output control, status, sprites, write mask | section 7 |
| `0480`, `0484` | ROM/RAM switches; dictionary bank | section 4 |
| `0486` | console only: write protection of the backup RAM | section 4 |
| `0487`, `0488`, `0494`, `0496` | console only: latches written by the system ROM | purpose U-4713 |
| `048A`, `0490/0491` | IC card status; bank and attribute | section 9 |
| `04C0–04CD` | CD controller | section 9 |
| `04D0/04D2`, `04D6` | pad ports in, out | section 10 |
| `04D5`, `04D8–04DE`, `04E0–04E3`, `04E7–04EC`, `04F0–04F8` | sound | section 8 |
| `05C0/05C2` | expansion interrupt mask and status, bit 3 | |
| `05C8`, `05CA` | text RAM written flag, cleared by reading; write clears the vertical interrupt | |
| `0600–0604` | keyboard controller | section 10 |
| `3000–3FFE` | settings RAM on even addresses | |
| `FD90–FD96`, `FD98–FD9F`, `FDA0` | palettes; digital palette; layer enable and sync status | section 7 |
| `FF80–FF99`, `FFA0` | FM-R video, kanji font and buzzer registers, the same as at `CFF80` in memory (`consensus` of \[GT] and \[M-MAP]) | section 4 |

Not on the console: SCSI (`0C30h`), memory wait registers (`05E2h`), and the
serial port that the computers have at `0A00–0A0B` (`consensus` of \[GT] and
the FPGA core; what the ports read: U-4759).

**Interval timers** \[TDB 55–96]. Channels 0, 1, 2 count 307.2 kHz; channel 4
counts 1.2288 MHz for the serial port of the computers; 3 and 5 are
reserved. Modes: 3 on
channels 0, 2 and 4, 0 on channel 1. Channel 2 is the buzzer. A timeout of
channel 1 is cleared by writing its counter; on the console it is already set
at power-on (`single-source (Geartowns)`).

**Second interval timer** (console, `single-source (FMT)`). `006Ah`/`006Bh` hold a
period in microseconds. It requests interrupt 0. `0068h` bit 7 disables it,
bit 6 is the request, bit 5 says that another interval ended while the request
waited (`single-source (Geartowns)`); reading clears both.
Counting starts at the enable, and a new period applies from the next
interval. Disabling drops a pending request.

## 6. Interrupts and DMA

| Line | Source | Line | Source |
|---|---|---|---|
| 0 | timers | 8 | SCSI (absent) |
| 1 | keyboard | 9 | CD controller |
| 2 | serial (absent) | 10 | expansion |
| 3 | external serial (absent) | 11 | vertical sync |
| 4, 5 | expansion | 12 | printer |
| 6 | floppy | 13 | FM and PCM |
| 7 | cascade | 14, 15 | expansion, reserved |

`official` \[TDB 13–22]. Polling the controllers returns `3Fh` when idle and
`BEh` for line 6 (`single-source (FMT)`), so the poll command must be implemented.

DMA channels: 0 floppy, 1 SCSI (absent), 2 printer, 3 CD (`official`). A
2048-byte sector takes 3900–4000 µs on the console (`single-source (FMT)`), about 30.5
processor clocks per byte. On the 24-bit machines the controller still accepts
the computers' 32-bit device addresses and translates their high bits
(`single-source (Geartowns)`): U-4710.

## 7. Video

### 7.1 Memory and formats

512 KiB of video memory in two 256 KiB pages. One layer of 256 or 32 768
colours uses both pages, or two layers of 16 or 32 768 colours use one each.
Pixels: 4 bits, low nibble first; 8 bits; 16 bits as transparent bit, five
green, five red, five blue, from the top. Transparent: bit 15 set, or colour 0
in 16-colour mode. Two write-mask registers protect bits of each 32-bit unit.
Palettes: two of 16 entries with 4 bits per component, one of 256 entries with
8 bits per component. `official` \[TDB 85–132].

### 7.2 Display controller

32 sixteen-bit registers, index at `0440h`, data at `0442h`/`0443h`.
`official` \[TDB 133–150].

| Index | Name | Meaning |
|---|---|---|
| 00, 01 | HSW1, HSW2 | horizontal sync width; serration width in vertical sync |
| 04 | HST | clocks per line − 1, bit 0 forced to 1 |
| 05–08 | VST1, VST2, EET, VST | sync start and end, equalising end, half lines per field − 1 |
| 09–0C | HDS0, HDE0, HDS1, HDE1 | horizontal display window of layers 0 and 1 |
| 0D–10 | VDS0, VDE0, VDS1, VDE1 | vertical display window, in half lines |
| 11–14 | FA0, HAJ0, FO0, LO0 | layer 0: start address, fetch start, field offset, line offset |
| 15–18 | FA1, HAJ1, FO1, LO1 | layer 1 |
| 19, 1A | EHAJ, EVAJ | external sync adjust |
| 1B | ZOOM | four 4-bit factors − 1: V1, H1, V0, H0 |
| 1C | CR0 | b15 start, b14 external sync, b5, b4 address carry per layer (0 = the row wraps in 256 units), b3–0 formats |
| 1D | CR1 | b3–2 subcarrier divider, b1–0 dot clock |
| 1E | FR | read b15–8: display windows, field, vertical and horizontal sync, video in |
| 1F | CR2 | external sync one-shot |

Address units per format: one layer, 4 pixels at 16 bits and 8 at 8 bits; two
layers, 2 pixels at 16 bits and 8 at 4 bits.

Output control: index `0448h`, data `044Ah`. Register 0 selects one or two
layers and the format of each; register 1 selects the palette behind the
palette ports (bits 5, 4), half brightness, and which layer is in front (bit
0). `FDA0h` write enables each layer; `FDA0h` read gives horizontal (bit 1) and
vertical (bit 0) sync.

### 7.3 What the console changes (`single-source (FMT)`)

- **The field never changes.** In all 39 modes measured the field lasts 16 670–16 695 µs, counts 262 horizontal syncs of 63.5 µs, and vertical sync lasts about 191 µs (3 lines). Exact model: 262.5 lines of 1560 clocks at 270/11 MHz = 16 683⅓ µs.
- Vertical sync and its interrupt keep running when the display controller is stopped. A later start joins the running field.
- The sync bit of `FDA0h` and interrupt 11 rise together. The interrupt holds until `05CAh` is written.
- 24 and 31 kHz modes are interlaced into this field: each field shows every other controller line for a whole television line (`single-source (Geartowns)`). Vertical placement and modes outside the measured set are U-4704.

### 7.4 Sprites

- 1024 entries of 16×16 pixels, drawn into half of page 1 (256×256 visible), not composed at output. Sprite RAM: 8 KiB index, 8 KiB colour tables, 112 KiB patterns. `official` \[TDB 106–132].
- Entry: X, Y, attribute (b15 use offsets, b14–12 transform, b11, b10 half size, b9–0 pattern), colour (b15 use a table, b14 semi-transparent, b13 hide, b11–0 table).
- Registers at `0450h`/`0452h`: 0, 1 enable and first index; 2–5 X and Y offset; 6 display page, written in bit 7 and read in bit 4 (`single-source (FMT)`).
- At the start of vertical sync the shown half flips and the busy flag (`044Ch` bit 1) rises. The engine clears the other half, then walks from the first index to 1023. If it is still busy at the next vertical sync, nothing starts and the half does not flip. `single-source (FMT)`.
- Rate at 15 kHz: 55–65 µs to clear and 68.4–68.9 µs per entry, whatever the entry contains (`single-source (FMT)`). So about 242 entries fit in one field.
- Processor access to video memory or sprite RAM during the transfer slows it: about 0.6–1.1 ms for reads and 2.3–3.0 ms for writes in the measured load (`single-source (FMT)`).
- \[TDB] contradicts itself about which entry ends on top: U-4701. The first two rows of the half: U-4702.

### 7.5 FM-R compatibility

A planar window at `C0000h` with read plane and write plane selection
(`CFF81h`), display control (`CFF82h`), page (`CFF83h`), status (`CFF86h`), and
a kanji font port (`CFF94h`–`CFF99h`). `official` \[TDB 155–162]. How much of
it console software uses is part of the census.

## 8. Sound

| Source | Part | Facts |
|---|---|---|
| FM | YM3438 on the console board \[M-DRV], behaves as one \[FMT] | 8 MHz, sample rate 8 MHz ÷ 144. `04D8h` reads live status and latches it; the other three ports read the latch. Busy lasts 20–32 µs after a data write and 0 after an address write. `single-source (FMT)`. |
| PCM | RF5C68 on the computers (`official`); the console board shows a Ricoh RU6101MF | 8 channels, 64 KiB wave RAM, 20 833⅓ Hz. Same register behaviour in \[FMT]; the part name is U-4706. |
| CD audio | drive | 44 100 Hz stereo through one electronic volume |
| Buzzer | timer 2 | mono |

- PCM, `official` \[TDB 169–189]: sign-magnitude samples (`80h` set is positive), `FFh` is the loop mark, 16.11 fixed-point address, step weight 1 at `0800h`. Sample × envelope gives 15 bits, × pan 19 bits, of which 14 are added to a 16-bit sum; the top 10 bits go to the converter.
- PCM interrupt: eight 8 KiB regions, one flag each, raised when a channel leaves a 4 KiB block; mask `04EAh`, flags `04EBh` (cleared by reading). `04E9h` tells PCM (bit 3) from FM (bit 0). Interrupt 13. `official`; \[FMT] agrees.
- Volume: two MB87078, 0.5 dB steps from 0 to −31.5 dB, plus −32 dB and mute. Unused bits read 1 (`single-source (FMT)`). Only line-in, CD, microphone and modem pass through them. FM and PCM have their own gates at `04D5h`; `04ECh` bit 6 opens the final output.
- The A/D converter (`04E7h`/`04E8h`) samples the mix at 19.2 kHz into an eight-stage FIFO.
- Levels: \[GT] puts CD audio and the buzzer about 12 dB below FM full scale, from recordings of a Marty 2, and PCM at 5/8 of its scale (`single-source (Geartowns)`): U-4707. PCM low-pass near 4 kHz, 12 dB per octave (`official`).

## 9. CD-ROM, floppy, IC card, settings RAM

### 9.1 CD controller

`04C0h` status and control, `04C2h` command and status queue, `04C4h`
parameters and data, `04C6h` transfer start (bit 4 DMA, bit 3 processor),
`04CCh`/`04CDh` subcode. A command takes eight parameters and answers in
four-byte packets. An 8 KiB buffer feeds DMA channel 3. `official`
\[TDB 217–228]. The databook says that the command and status formats are not
published. They come from \[TSU] and \[GT], which agree on the codes
(`consensus`); \[FMT] confirms the answers marked *.

| Command | Action | Command | Action |
|---|---|---|---|
| `00` | seek | `80` | drive state |
| `01` | read, 2336 bytes per sector * | `81` | audio setting, meaning unknown |
| `02` | read, 2048 bytes * | `84` | stop audio * |
| `03` | read, 2340 bytes * | `85` | pause audio * |
| `04` | play audio * | `86` | unknown; answers `00` and the state * |
| `05` | table of contents | `87` | resume audio * |
| `06` | sub-Q position * | `1F`, `9F` | queries, partly unknown * |

Bit 5 asks for a status answer and bit 6 for an interrupt.

| Packet | Meaning |
|---|---|
| `00 ss` | accepted, `ss` = state: 00 nothing moved the head yet (`single-source (Geartowns)`), 01 ready, 03 playing, 05 stopped, 09 no disc |
| `01 ss` | refused |
| `04`, `06`, `07`, `11`, `12` | seek, read, play, stop, pause finished |
| `16` + `17` | one entry of the table of contents |
| `18`, `19`, `19`, `20` | sub-Q position |
| `21 ee` | error: 08 disc changed, 0F data lost, 80 unreadable |
| `22` | sector ready |

Timing on the console: the drive answers `80h`, `81h`, `85h` and `87h` after
about 1.5 ms and the others after 2 ms; stop takes 850 ms, pause 50–150 ms; the
read-finished packet comes within 2 ms of the last sector and does not wait
for its transfer; the buffer holds three whole sectors. Seek and spin-up models
are fits by one author: U-4708. Codes `81h`, `86h`, `1Fh`, `9Fh`: U-4709.

### 9.2 Floppy

MB8877A type. Data at `0200h`–`0206h`; `0208h` write: b5 clock (0 = 2 MHz), b4
motor, b2 side, b1 double density, b0 interrupt enable; read: ready and drive
flags; `020Ch` drive select, in-use, 360 rpm; `020Eh` disk change. Formats: 2DD
80 × 8 × 512 at 300 rpm, 2HD 77 × 8 × 1024 at 360 rpm. `official`
\[TDB 248–258]. The databook text and two emulators disagree on the side bit:
U-4703. Step times 3, 6, 10 and 15 ms, doubled at 1 MHz; a restore costs 1000
controller clocks more than the seek (`single-source (FMT)`). The status port of the
console has no drive type lines (`single-source (Geartowns)`).

### 9.3 IC card, settings RAM and backup RAM

- IC card: `048Ah` status (b7 changed, b5, b4 battery, b3 ready, b2–1 detect, b0 write protect), 1 MiB window banked by `0490h`, attribute memory by `0491h`.
- Settings RAM, 8 KiB, and backup RAM, 24 KiB, both battery-backed. Console storage shared by all software, not per-title storage. The first and last dwords of the backup RAM hold its checksum (`single-source (FMT)`).

## 10. Controls

- Pads (`04D0h`, `04D2h` in, `04D6h` out): active low. Run is left+right, Select is up+down. The common line must be 0 to read directions and the two trigger outputs 1 to read buttons (`official` \[TDB 240–246]). The Marty pad adds Zoom: bit 6 reads 1 while it is held and the common line is 1 (`consensus`, \[GT] and the FPGA core): U-4715.
- A six-button pad exists for some titles \[G-DOC].
- Mouse: four nibbles, X high, X low, Y high, Y low, one per strobe edge; signed, right and down negative; the counters clear after a 150 µs timeout (`official`).
- Keyboard: optional; 8042-type controller at `0600h`–`0604h`, 9600 bit/s, even parity (`official`).

## 11. Firmware

Required, never in the repository, identified by SHA-1. Two packagings exist.

Two 2 MiB mask ROMs, as on the first console's board:

| File | Content, in file order | SHA-1 per \[M-ROM] | SHA-1 per \[RB] |
|---|---|---|---|
| `mrom.m36` | operating system ROM (512 KiB), extension parts 0–2 (1.5 MiB) | `5721c5f9657c570638352fa9acac57fa8d0b94bd` | `ee44bb11ce65086e9a982a375d23b3a50e9c4517` |
| `mrom.m37` | extension part 3 (512 KiB), 20-dot font (512 KiB), dictionary (512 KiB), font (256 KiB), system ROM (256 KiB) | `e273b5fa618373bdf7536495cd53c8aac1cce9a5` | `0f2ccf38a5e1b8d96251d66b61a953a3617546b4` |

The two hash pairs differ; accept both and check the parts: U-4716.

Split files (Marty 2 packaging), \[M-ROM], confirmed by \[RB] where listed:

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
| Serial identification (optional) | 32 bytes | `e4d3be54e66931c947993ded9ddbae716ad51ca5` |

The Car Marty has its own system ROM
(`e6c359177e4e9fb5bbb7989c6bbf6e95c091fd88`), four extension ROMs and a serial
identification (`483087d823c3952cc29bd827e5ef36d12c57ad49`) \[M-ROM].

Free replacement: the Free FM Towns Project \[FREE] supplies system, operating
system, font and dictionary replacements for the computers, each part under its
own licence. Its files do not mention the Marty, and it has no replacement for
the 2 MiB extension ROM. As published it cannot boot software on the console:
it reports a processor other than the 386SX, a wrong memory size and a SCSI
port, and its operating system ROM is read at an address that is RAM here. Its
own start uses only addresses that the console has. U-4717 has the details and
the test that is left. The firmware is required.

## 12. Library and compatibility

There is no complete public list of which FM Towns titles run on the console.
Reasons given for failures, all `single-source`: more than 2 MB of RAM, a hard
disk or second floppy drive, a keyboard, a display mode the console cannot
show, processor speed. The library size is not established, so the plan does
not depend on it. A compatibility table, keyed by media hash, is a ticket.

## 13. What TopEmu already has

| Need | Crate | Fit |
|---|---|---|
| FM sound | `top-opn2` | Has the YM3438. New: the clock, the latched status on three of the ports, the mix. |
| PCM sound | `top-audio` (`rf5c164`) | Same eight-channel model, wave RAM and register model. To check: 27-bit address, the 10-bit output, the block interrupt flags, and board code in the same file (see also U-0022). |
| Disc media | `top-disc` | Media, layout, error correction and ISO 9660 are reused. The controller and drive are new. |
| 8086-family processor | `top-v30mz` (staged) | Shares ModRM decoding for 16-bit addresses and the 8/16-bit flag arithmetic, through a small leaf crate that neither processor crate owns. |
| Interrupt controller, timers, DMA, floppy controller, clock chip | none | New generic chip crates. Other PC-style systems can use them. |
| State, time, bus | `top-state`, `top-time`, `top-bus` | As for every family. |

What the two processors cannot share: operand and address size prefixes, the
SIB byte, the two-byte map, descriptors, paging, restartable exceptions and
every timing table.

## 14. Test programs

| Suite | Content | Licence | Revision |
|---|---|---|---|
| \[FMT] `drhelius/fmtowns-tests` | Five boot discs; disc 5 is pass/fail against values that its author measured on a Marty 2: bus, timers, vector protect, flags, exceptions, sync, CRTC, sprites, sound, CD, floppy, ports | MIT | `248c37a0385aa92ca4736249ea8e3d1bfe500ee0` |
| \[T-SST] `SingleStepTests/80386` | One-instruction vectors from a 386EX, about 580 MB | software MIT, data files public domain unless noted: read locally, never committed | `96d4dca7dca4111928391204e0bec7b15ebae757` |
| \[T-386] `barotto/test386.asm` | Self-checking image in place of the system ROM: protected mode, paging, virtual 8086, tasks | GPL-3.0: run as a program, never copy | `cfd052d1e64d5375dea5a681c1eadeed64ceda2c` |

The test discs still need the console's firmware to boot. The two processor
suites do not, so the processor can be finished first.

## 15. Reference emulator

**Choice: Geartowns** (GPL-3.0, `c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`).

- It has a console profile. Its author states that the console timing was measured on a real Marty 2, and publishes the expected ranges as \[FMT].
- By its own documentation it passes both processor suites. We have not run it.
- Where \[FMT] has a range, the range is the contract and the emulator is only the explanation. Both have one author, so a disputed claim needs a second source or a run log.

| Second voices | Use |
|---|---|
| Tsugaru (`captainys/TOWNSEMU`, BSD-3-Clause, `778cfd689891dbc055a0403b5ea31cc10bae3410`) | Independent; CD commands, system software behaviour; has a Marty model |
| MAME `fmtmarty` (`938df4c2bfd607a4632619e2fa91a1e5145cda25`) | Maps, media hashes; marked not working |
| `MiSTer-devel/Marty_MiSTer` (GPL-2.0, `06075787a98427c88db447717e09fb4b066de097`) | FPGA core; read for U-4701, U-4702, U-4704, U-4705 and U-4710. Its memory map cites MAME and Tsugaru, and its wait states are calculated, not measured |

## Unknowns filed

| Number | Question |
|---|---|
| U-4700 | Which 386 features the system software and library use |
| U-4701 | Which sprite is on top |
| U-4702 | The first two rows of the sprite half |
| U-4703 | Polarity of the floppy side bit |
| U-4704 | How 24 and 31 kHz modes are placed in the field |
| U-4705 | Origin of the dot clocks |
| U-4706 | RU6101MF and the RF5C68 |
| U-4707 | Mixer levels |
| U-4708 | CD seek and spin-up times |
| U-4709 | CD commands `81h`, `86h`, `1Fh`, `9Fh` |
| U-4710 | DMA address translation |
| U-4711 | RAM expansion |
| U-4712 | Mirrors of the memory windows |
| U-4713 | Latches at `0487h`–`0496h` |
| U-4714 | Car Marty hardware |
| U-4715 | Zoom button |
| U-4716 | Two hash pairs for the mask ROMs |
| U-4717 | First sector of a disc with the free system ROM |
| U-4718 | Run logs behind the expected values of \[FMT] |
| U-4722 | Window of the 20-dot font |

## References

| Key | Source |
|---|---|
| \[TDB] | Chiba N., *FM TOWNS Technical Databook*, 3rd revised edition, ASCII, 1994. Scan: <https://archive.org/details/3FmTowns>. Numbers in the text are book pages. Read from the page images: 6–22, 55–60, 67–72, 76–81, 85–162, 169–189, 214–231, 235–258. Not read: the processor chapter (26–54, the Intel manual is used), the video board, the FM chip register chapter (190–213, `top-opn2` has it), the CD-BIOS part and the appendix on later computers. |
| \[I-PRM] | Intel, *80386 Programmer's Reference Manual*, 1986. Pages are pinned in the processor crate. |
| \[I-SX] | Intel, *386 SX Microprocessor* data sheet. |
| \[FMT] | `ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0:disc5-pass-fail/` — `c13_bus.c`, `c14_timer2.c`, `c16_protect.c`, `c21_sync.c`, `c23_irq.c`, `c24_crtc.c`, `c29_sprite.c`, `c210_regs.c`, `c33_ym.c`, `c35_stop.c`, `c39_transfer.c`, `c310_errors.c`, `c312_play.c`, `c313_irq.c`, `c44_drive.c`, `c48_ports.c`. |
| \[GT] | `ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc:src/` — `system/machine_profiles.h`, `system/system_control.cpp`, `system/pit.cpp`, `cdrom/cdrom.cpp`, `video/video.cpp`, `video/sprite.cpp`, `audio/audio.cpp`, `audio/rf5c68.h`, `drive/fdc.h`. |
| \[TSU] | `ref: TOWNSEMU@778cfd689891dbc055a0403b5ea31cc10bae3410:src/towns/cdrom/cdrom.h:109-190`. |
| \[M-DRV] | `ref: mame@938df4c2bfd607a4632619e2fa91a1e5145cda25:src/mame/fujitsu/fmtowns.cpp:1-222` and `:2854-2870`. |
| \[M-MAP] | Same file, `:2030-2052` and `:2152-2206`. |
| \[M-ROM] | Same file, `:2962-3008` (sizes and hashes; media facts only). |
| \[G-DOC] | Geartowns core documentation, <https://docs.libretro.com/library/geartowns/>. |
| \[FREE] | `ref: TOWNSROM@7c0aa28be7a75d632564dc356cc5672cc16e7f20`: `FMT_SYS/src/sys.asm:126-215,1366-1379`, `sys_p32.asm:77-152`, `sys_osr.asm:13-34`, `scsiio.asm:84-205`, `FMT_DOS/YSDOS/YSDOS.ASM:13`. |
| \[RB] | RetroBIOS, Fujitsu page, <https://abdess.github.io/retrobios/systems/fujitsu/>. |
| \[WP] | Wikipedia, "FM Towns Marty", <https://en.wikipedia.org/wiki/FM_Towns_Marty>, read 2026-12-23. Its statements used here carry no citation there. |
| \[T-SST] | <https://github.com/SingleStepTests/80386>. |
| \[T-386] | <https://github.com/barotto/test386.asm>. |
