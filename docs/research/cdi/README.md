<!-- SPDX-License-Identifier: MPL-2.0 -->
# Philips CD-i: hardware research

- **Date:** 2026-12-23
- **Slug:** `cdi`. Unknown range: U-4600..U-4699.
- **Status:** research note. No code. The plan is in [plan.md](plan.md); the processor is in [scc68070.md](scc68070.md) and the video cartridge specification moved into [`crates/top-cdi/src/dvc.rs`](../../../crates/top-cdi/src/dvc.rs).
- **First target:** the Mono-I board (CDI 210/00, CDI 220/20) with the 22ER9141 Digital Video Cartridge.

**Provenance.** Written from documentation-class sources only: the Motorola and
Philips datasheets, the Green Book text, Philips service and training manuals,
the Philips pointing-device note, and published reverse-engineering write-ups.
The author opened no emulator source, no vendor source and no firmware
disassembly. Emulators are named from their own documentation only.

Each claim carries a confidence mark:

- **official**: a manufacturer document or the Green Book says it.
- **write-up**: one published reverse-engineering write-up says it, not confirmed elsewhere.
- **inferred**: follows from official facts, with the reasoning given.
- **unknown**: no documentation found. An unknown number is reserved for it.

## Why Mono-I

CD-i is a specification, not one machine. Philips built at least six board
generations, and other makers built their own.

| Board | Models (examples) | Video | CD and audio | Input MCU | NVRAM |
| --- | --- | --- | --- | --- | --- |
| Mini-MMC, Maxi-MMC | CDI 205, 220/00, 910 | two SCC66470 and a separate decoder chip | CDIC | SLAVE | 8 KB |
| **Mono-I** | CDI 210/00, 220/20 | MCD212 | CDIC (IMS66490) | SLAVE (MC68HC05C8) | 8 KB |
| Mono-II | CDI 210/20, 220/40 | MCD212 | DSP56001 with loaded microcode | SLAVE | 8 or 32 KB |
| Mono-III | CDI 210/40, 220/60 | MCD212 | CIAP (MCD221) | IKAT (68HC05i8) | 8 or 32 KB |
| Mono-IV | CDI 210/60, 220/80, 470, 490, 740 | MCD212 | CIAP | IKAT | 8 or 32 KB |
| Roboco | CDI 450, 550 | MCD212 | CIAP | IKAT | 8 KB |

Sources: \[P1] \[P2] \[W1], confidence **write-up**, the three agree.

Mono-I is the first target for four reasons:

1. Its video chip has a full public datasheet \[V1], and its processor has one too \[C1].
2. It is the board the other emulators document as their base case \[E2] \[E3], so
   the reference behaviour the owner's rule asks for exists there.
3. Its input microcontroller firmware (SLAVE 2.0) is dumped; the firmware of a later
   revision is not \[E2].
4. It takes the first Digital Video Cartridge (22ER9141), which most
   full-motion-video titles were written for.

Its weak point is the CDIC: no datasheet is public (see "CD interface" below).
Mono-III and Mono-IV replace it with the CIAP, for which Motorola published a
technical summary with a register map \[A2]. They are the planned second target.
The two-chip SCC66470 boards are out of the first plan: no register-level
document was found for that chip (U-4638).

Consoles only: every model above is a player. Authoring systems (CDI 180/181/182,
605) are development machines and stay out.

## Processor

Philips SCC68070: a 68000-compatible core with an on-chip MMU, UART, I²C
interface, timers, two DMA channels and an interrupt controller. It is not a
68000 with peripherals glued on: the exception stack frames and the instruction
timings differ. The whole analysis, and what TopEmu's `top-m68000` cannot give,
is in [scc68070.md](scc68070.md).

## Video

Motorola MCD212 Video Decoder and System Controller \[V1]. One chip does the
display, the DRAM control, the ROM chip select and the bus acknowledge. All
facts in this section are **official** unless marked.

### Clock and raster

| Crystal | CLK per line | Line period | Normal pixels (active / total) | Use |
| --- | --- | --- | --- | --- |
| 30.000000 MHz | 1920 | 64.000 µs (15 625 Hz) | 384 / 480 | 625-line players |
| 30.2097 MHz nominal | 1920 | 63.556 µs (15 734.27 Hz) | 384 / 480 | 525-line players |
| 28.000000 MHz | 1792 | 64.000 µs | 360 / 448 | option, `CF` = 0 |

- The exact 525-line crystal is **inferred** as 1920 × 4 500 000 / 286 Hz =
  4 320 000 000 / 143 Hz (30 209 790.2 Hz): the datasheet prints the rounded
  30.2097 MHz and 1920 clocks per line, and that is the colour-television line
  rate. The value on a given board is U-4670.
- Pixel clock: CLK/4 for 8-bit pixels (normal resolution), CLK/2 for 4-bit pixels
  (double resolution, 768 or 720 active).
- Lines per field: 312 (50 Hz) or 262 (60 Hz) without interlace, 312.5 or 262.5
  with it. Active lines: 280 or 240. So the field rate without interlace is
  15 625 / 312 Hz (50.08 Hz) or (4 500 000 / 286) / 262 Hz (60.05 Hz), **inferred**.
- The `ST` bit selects the standard 360-pixel-wide window: at 50 Hz it removes 20
  lines at the top and bottom, at 30 MHz it masks 12 pixels on each side.
- Status: `DA` is high during the active lines of the field (not per line), `PA`
  is the field parity.

### Planes and coding

Two planes, A and B, each fed from its own 512 KB DRAM bank, decoded and mixed
per pixel, with a 16×16 one-colour cursor in front and a backdrop behind.

| Coding | Bits per pixel | Notes |
| --- | --- | --- |
| CLUT8 | 8 | plane A only, 256 colours |
| CLUT7 | 8 | 128 colours; bank 0–1 for A, 2–3 for B |
| CLUT7+7 | 8 | plane A, the `CS` bit picks the half |
| CLUT4 | 4 | double resolution, 16 colours |
| RL7 | run-length | `0ccccccc` one pixel; `1ccccccc n` a run; `n` = 0 fills the line |
| RL3 | run-length | pixel pairs, double resolution |
| DYUV | 8 | delta coding with a 16-entry quantiser, U and V at half rate, interpolated |
| RGB555 | 16 | both DRAM paths give one plane (B); plane A must be off |

- The DYUV quantiser is 0, 1, 4, 9, 16, 27, 44, 79, 128, 177, 212, 229, 240, 247,
  252, 255, accumulated modulo 256 from a start value loaded per line.
- YUV to RGB: R = Y + 351(V−128)/256, G = Y − (86(U−128) + 179(V−128))/256,
  B = Y + 444(U−128)/256, floored, then clamped to 0..255.
- QHY (high-resolution luminance) is a Green Book extended case \[G1]. The MCD212
  table does not list it. Out of the first plan.
- Mosaic comes in two forms that must not be confused: pixel repeat (file type
  mosaic, factor 2/4/8/16, acts on the coded bytes) and pixel hold (acts on the
  decoded colour).

### Display control program

The chip runs a small program from DRAM instead of exposing most registers to
the processor. The Instruction Control Area (ICA) runs once per field during
vertical retrace, starting at a fixed address (`0x000400` for channel 1,
`0x200400` for channel 2; the even field of an interlaced frame starts 4 bytes
later). The Display Control Area (DCA) runs once per line during horizontal
retrace: 64 bytes are reserved per line, 16 instructions at 30 MHz and 8 at
28 MHz. Instructions are 32 bits: STOP, NOP, reload the DCA pointer, reload the
video start pointer, raise the interrupt, load display parameters, and writes
to 60 internal registers (colour table entries, coding method, transparency,
plane order, mattes, cursor, backdrop, mosaic hold, plane weight). The full
table goes into the `top-mcd212` module header.

Mixing: each plane has a transparency condition (never, always, colour key,
the transparency bit of RGB555, either of two matte flags, and their
inversions), eight matte registers that toggle the flags or change a plane's
weight at a horizontal position, and a 6-bit weight per plane. When mixing is
on, the output is the clamped sum of the two weighted planes.

Open points: the pixel position of the DCA fetch and of the `DA` edges (U-4620),
the cost in clocks of an ICA or DCA instruction (U-4621), weight 63 against 64
where the datasheet and the Green Book disagree (U-4622), the interrupt-disable
polarity where two sections of the datasheet disagree (U-4623), and what the
chip does with run length 1, reserved codes and mattes out of order (U-4624).

### Memory control

- `0x000000–0x3FFFFF` DRAM, `0x400000–0x4FFBFF` ROM, `0x4FFC00–0x4FFFDF` system
  I/O that the chip does not acknowledge, `0x4FFFE0–0x4FFFFF` its own registers.
- After reset the first four word reads go to the ROM, so the processor fetches
  its reset vectors from `0x400000`.
- With `TD` = 0, a 1 MB machine has plane A at `0x000000–0x07FFFF` and plane B at
  `0x200000–0x27FFFF`.
- DRAM access is slotted: in each 32-CLK period the order is channel 1, system,
  channel 2, system, so the processor gets one access per 16 CLK while video
  runs and free access when video is idle. ROM acknowledge is 11–12 CLK by
  default and programmable down to 3–4.
- A missing acknowledge for more than a line raises a bus error if `BE` is set.

## Memory map (Mono-I)

| Range | Device | Confidence |
| --- | --- | --- |
| `0x000000–0x07FFFF` | DRAM bank for plane A (512 KB) | official \[V1] |
| `0x200000–0x27FFFF` | DRAM bank for plane B (512 KB) | official \[V1] |
| `0x300000–0x303FFF` | CDIC: sector buffers and registers | write-up \[A1] |
| `0x310000–0x310007` | SLAVE, four byte channels at odd addresses | write-up \[S1] |
| `0x320000–…` | NVRAM and clock (8 KB part) | unknown address (U-4671) |
| `0x400000–0x47FFFF` | system ROM, 512 KB in every known image (digests in `crates/top-cdi/src/firmware.rs`) | official decode \[V1], size from the reference, single source |
| `0x4FFFE0–0x4FFFFF` | MCD212 registers | official \[V1] |
| `0x80001001–0x80008FFF` | SCC68070 on-chip peripherals | official \[C1] |
| expansion | Digital Video Cartridge: 1 MB system RAM, decoder registers, its own ROM | addresses unknown (U-4680) |

## CD interface and audio

Mono-I uses the CDIC (IMS66490) with a PCB5010 signal processor behind it. No
datasheet or technical summary is public \[A1]. What is published
(**write-up**, single source \[A1]):

- Base `0x300000`, 16-bit access. Two data buffers and two ADPCM buffers of
  0xA00 bytes each (`0x0000`, `0x0A00`, `0x2800`, `0x3200`), then registers:
  command `0x3C00`, time `0x3C02` (long), file `0x3C06`, channel mask `0x3C08`
  (long), audio channel mask `0x3C0C`, `0x3C80` data select, audio buffer
  `0x3FF4`, extra buffer `0x3FF6`, DMA control `0x3FF8`, audio control `0x3FFA`,
  interrupt vector `0x3FFC`, data buffer `0x3FFE`.
- Each 1/75 s frame delivers 2340 bytes of main data (sync removed) and the
  subchannel. The chip filters sectors on file number and channel mask, routes
  selected audio sectors to the ADPCM buffers and decodes them itself.
- The bit layout of every register and the command codes are not published
  (U-4640). The interrupt level, the DMA handshake with the processor's DMA
  channel, and the stall behaviour are unknown (U-4641, U-4642).

Audio formats (Green Book chapter IV, **official** \[G2]):

| Level | Rate | Bits | One audio sector every (stereo / mono) |
| --- | --- | --- | --- |
| A | 37 800 Hz | 8 | 2 / 4 sectors |
| B | 37 800 Hz | 4 | 4 / 8 sectors |
| C | 18 900 Hz | 4 | 8 / 16 sectors |

- A sector's audio block is 18 sound groups of 128 bytes: 16 parameter bytes and
  112 data bytes. A parameter byte is `filter × 16 + range`.
- Predictor filters (K0, K1): (0, 0); (0.9375, 0); (1.796875, −0.8125);
  (1.53125, −0.859375).
- 37 800 = 44 100 × 6/7 and 18 900 = 44 100 × 3/7, so ADPCM output is resampled
  to the CD-DA rate by exact ratios (**inferred**).
- Mixer: four attenuators (left to left, left to right, right to right, right
  to left), each with a mute bit and 0–127 dB in 1 dB steps.
- CD-DA plays through the same path. Audio decode delay is bounded at 27 ms
  \[G3].

## Input, front panel and NVRAM

- **SLAVE**: an MC68HC05C8 with its own mask ROM. It owns the pointing-device
  ports, the infrared receiver, the front panel and the drive controls. The
  main processor sees four byte channels and a level interrupt while response
  bytes wait \[S1] (**write-up**). The message set is only partly published
  (U-4660). Firmware is required for low-level emulation, identified by SHA-1
  (owed, see "Firmware").
- **Pointing devices** (**official** \[I1]): RS-232 levels, 1200 or 9600 baud, 7
  data bits, 2 stop bits. The player toggles RTS and the device answers with an
  identification byte: `M` relative (mouse), `J` maneuvering (gamepad), `T`
  absolute (tablet), `S` absolute screen (light pen or gun). Relative and
  maneuvering packets are three bytes: `1 b1 b2 Y7 Y6 X7 X6`, `0 X5..X0`,
  `0 Y5..Y0`, signed, right and down positive. Absolute packets are four bytes
  with 10-bit coordinates. A maneuvering device repeats while deflected, at
  most 40 packets per second at 1200 baud.
- **NVRAM**: an 8 KB battery RAM with a clock (M48T08 class); later boards have
  32 KB \[P2]. The Green Book minimum is 8 KB. Some system ROMs show nothing
  until a first run has initialised it \[E4]. The address and the stored format
  are U-4671.

## Digital Video Cartridge

| Version | Decoder | System ROM in the cartridge |
| --- | --- | --- |
| 22ER9141/00 | gate array (GMPEG) | 2.1–3.x |
| 22ER9141/20 | VMPEG (MCD251 video) | 4.1 |
| 22ER9956/20 | VMPEG | 5.x |
| 22ER9956/40 | IMPEG (MCD270) | 6.x |

Sources \[D1] \[P1], **write-up**. The cartridge adds an MPEG-1 video decoder, an
MPEG-1 audio decoder (a gate array with a DSP56001), 1 MB of system RAM and
512 KB of decoder RAM. At least one title uses the extra RAM without playing
video \[D1]. Only technical summaries are public for the decoder chips, but
they give the addresses and names of nearly all registers. The address map, the
registers and the evidence for each are in [`crates/top-cdi/src/dvc.rs`](../../../crates/top-cdi/src/dvc.rs); the bits depend on
reference behaviour. The open points are U-4680 to U-4684.

## Disc formats

CD-i discs are Mode 2 throughout (Green Book \[G4], **official**):

- Every sector has an 8-byte subheader (file, channel, submode, coding
  information, written twice) after the 4-byte header. Form 1 has 2048 data
  bytes with error correction, Form 2 has 2324 bytes without it.
- The submode byte carries end-of-record, video, audio, data, trigger, form,
  real-time and end-of-file bits. Real-time files interleave audio, video and
  data sectors by channel.
- The disc label is at sector 16 and names the path table and the boot file. It
  is not ISO 9660: the file system is its own.
- **CD-i Ready**: an audio disc whose CD-i data sits in the pregap of track 1,
  before index 1 \[G5].
- **CD-i Bridge**: a disc with both an ISO 9660 structure and a CD-i
  application, used by Photo CD and Video CD.
- There is no region code and no standard copy protection \[P3]. The label fields
  are in `crates/top-cdi/src/label.rs`; the bridge layout is open (U-4695).

## Firmware

| Item | Required | Identified by | Free replacement |
| --- | --- | --- | --- |
| System ROM (CD-RTOS, an OS-9/68K derivative, and the player shell) | yes, per player model | SHA-1, owed | none found |
| SLAVE mask ROM | yes for low-level input | SHA-1, owed | a high-level model of the message protocol is possible |
| Digital Video Cartridge ROM | yes when the cartridge is present | SHA-1, owed | none found |

No CD-i firmware is in the project's firmware pool today, so no SHA-1 is
recorded here. Public documentation lists MD5 digests for a Mono-I system ROM,
a cartridge ROM and SLAVE 2.0 \[E2] \[E3]; the SHA-1 values are computed from the
owner's own dumps when they arrive, never copied from a list of another digest
type. CD-RTOS is large (kernel, file managers, drivers), so a free replacement
is a project of its own and is not proposed.

## Regions, library and special hardware

- Players are 50 Hz or 60 Hz machines; discs carry no region. A title made for
  one standard runs on the other after the application selects the
  compatibility mode (Green Book V.4.8), which changes the size and offset of
  the picture. The open points are in U-4673.
- About 200 games are listed publicly, of a library of several hundred titles
  including reference works and films \[L1] (**write-up**; the total is not
  confirmed).
- Special hardware a title can need: the Digital Video Cartridge (many titles,
  and every Video CD), a second pointing device, the light gun, the keyboard.

## What TopEmu already has

| Need | Existing crate | State |
| --- | --- | --- |
| 68000 instruction set, flags, addressing | `top-m68000` | micro-program for the MC68000 bus sequence; frames and timing differ (see [scc68070.md](scc68070.md)) |
| Scheduler, clocks as rationals, bus protocol | `top-time`, `top-bus` | reused as is |
| Save states | `top-state`, `top-state-derive` | reused as is |
| CD image reading, layout, Mode 1 correction, ISO 9660 | `top-disc` | reused; its `mode2` module reads Mode 2 sectors from the raw bytes |
| MPEG-1 video and system stream | `top-mpeg1` | reused for the cartridge; `top-mpeg1-audio` decodes its sound |
| Audio output and resampling | `top-audio` | reused |
| Disc import and classification | `top-content` | [label probe and lead-in for plain, Ready and explicitly labelled bridge discs](../../../crates/top-content/src/disc/family/cdi.rs) |
| CD sector decoder knowledge (Mode 2 forms, subheaders) | `top-mcd` (LC8951 header) | reference for wording only; the chip differs |

New: the SCC68070 processor and its peripherals, the MCD212, the CDIC, the
CD-ROM XA ADPCM decoder, the SLAVE (low-level 68HC05 or high-level), the
timekeeper NVRAM, the cartridge board, the CD-i file-system reader for the
content layer.

## Test software

- No licensed, redistributable hardware test suite was found.
- Every player has a built-in low-level test in its ROM (service shell), usable
  with the owner's own firmware \[T1].
- Philips test discs exist but are commercial media; they are referred to by
  hash only if the owner has them.
- No public single-step vector set for the SCC68070 was found. The 68000 vector
  sets cover the flag and result behaviour that the two chips share.
- Consequence: the project writes its own test programs (assembled 68000 code
  run from a synthetic ROM image) for the video decoder, the display control
  program and the ADPCM decoder, with expected values computed from the
  datasheet and Green Book equations.

## Reference emulators (named from their documentation only)

| Name | Licence | Trusted for |
| --- | --- | --- |
| CD-i Emulator \[E1] | closed; one board free, others paid | widest board coverage, operating-system level tracing |
| MAME \[E5] | open source (per-file licences) | Mono-I base case; its CD interface work draws on CD-i Emulator's findings |
| CDi_MiSTer \[E2] | GPL-3.0 | Mono-I with VMPEG; ships a list of quirks checked on a real CDI 210/05 |
| zcdi \[E3] | GPL-3.0 or later | Mono-I with the cartridge, aimed at playing discs |
| CeDImu \[E4] | not stated in its documentation | early; later boards |

MAME, CDi_MiSTer and zcdi share one line of cartridge decoder work \[E2], so
their agreement there counts as one witness. The MiSTer quirks list is the only
published set of hardware-checked observations found; it is documentation, and
a research agent may read it in full later. No reference emulator's source was
opened for this note.

## Needs a hardware owner

1. CDIC register bits, commands and timing (U-4640..U-4642): a logic capture on
   a Mono-I board, or a test program run on a real player.
2. SCC68070 instruction timings and exception frames against the datasheet
   (U-4600..U-4603).
3. MCD212 fetch positions, interrupt timing and the weight question
   (U-4620..U-4624).
4. SLAVE message set (U-4660) and the 9600-baud devices.
5. Cartridge decoder bits and buffer behaviour (U-4680..U-4684).

The owner has no CD-i hardware on record. None of these blocks the plan: the
reference emulator's behaviour is the contract where the hardware answer is
missing.

## Open questions and reserved unknowns

| Number | Question |
| --- | --- |
| U-4600..U-4619 | processor: see [scc68070.md](scc68070.md) |
| U-4620 | pixel position of DCA fetch, `DA` edges and the interrupt |
| U-4621 | clocks consumed per ICA and DCA instruction |
| U-4622 | plane weight scale: 63 or 64 as full |
| U-4623 | interrupt-disable polarity (datasheet sections disagree) |
| U-4624 | run length 1, reserved register codes, mattes out of order |
| U-4625 | pixel hold together with a key, and the cursor blink phase |
| U-4626 | memory slot arbitration |
| U-4638 | SCC66470 register model (boards outside the first plan) |
| U-4640 | CDIC register bits and command codes |
| U-4641 | CDIC interrupt level and vector use |
| U-4642 | CDIC DMA handshake and processor stall |
| U-4643 | CDIC seek and spin-up timing (a 20-sector delay is reported \[E2]) |
| U-4660 | SLAVE message set, channels B and D |
| U-4670 | crystal value and tolerance per board and region |
| U-4671 | NVRAM address, part per model and initial contents |
| U-4672 | system ROM mirroring; board of some models |
| U-4673 | compatibility mode: shown part of the line at 28 MHz, and the mode at start |
| U-4674 | calendar details of the battery RAM part |
| U-4675 | processor clocks of a DRAM and of a ROM access |
| U-4676 | reach and length of the reset line |
| U-4680..U-4684 | cartridge: address map, video decoder registers, audio decoder registers, buffer and timing model, RAM mapping |
| U-4695 | other bridge layouts and player application discovery |
| U-4696 | which subheader copy is used when the two differ |

Only the numbers that a merged source file cites get a file under
`docs/unknowns/`; the rest are reservations inside the range.

## References

- \[C1] Philips Semiconductors, *SCC68070 CMOS 16/32-bit microprocessor* data sheet (IC19 handbook). Details in [scc68070.md](scc68070.md).
- \[V1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995: <https://www.icdia.co.uk/docs/mcd212rev0.pdf>. §3–4 memory, §5.2–5.4 timing and control program, §6–8 coding and mixing, §9 registers.
- \[G1] *CD-i Full Functional Specification* (Green Book), chapter V, video: <https://icdia.co.uk/docs/GRNBK/BY_NAME/video>.
- \[G2] Green Book, chapter IV, audio: <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>.
- \[G3] Green Book, chapter VIII, base case system: <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap8>.
- \[G4] Green Book, chapters II and III and appendix II.1, disc format, label and subheader values. Read on 2026-12-24; the result is in `crates/top-cdi/src/sector.rs` and `label.rs`.
- \[G5] Philips technical note on CD-i Ready, listed at <https://icdia.co.uk/docs/>.
- \[A1] cdifan, *cdichips*, `ims66490cdic.md`: <https://github.com/cdifan/cdichips/blob/HEAD/ims66490cdic.md>. Prose and register tables; derived by its author from driver behaviour.
- \[A2] Motorola, *MCD221 CD-i Audio Processor* technical summary: <https://icdia.co.uk/docs/mcd221tsrev0.pdf>.
- \[S1] cdifan, *cdichips*, `mc6805slave.md`: <https://github.com/cdifan/cdichips/blob/HEAD/mc6805slave.md>.
- \[I1] Philips, *CD-i pointing devices* note, August 1990: <https://icdia.co.uk/docs/pointing_devices.pdf>.
- \[P1] CD-i Emulator site, player types: <https://www.cdiemu.org/site/cditypes.htm>.
- \[P2] ICDIA, player comparison: <https://icdia.co.uk/players/comparison.html>.
- \[P3] ICDIA, CD-i FAQ: <https://icdia.co.uk/faq/cdifaq4.html>.
- \[W1] cdifan, *cdichips* README: <https://github.com/cdifan/cdichips>.
- \[D1] ICDIA, Digital Video cartridge page: <https://icdia.co.uk/accesories/dv.html>.
- \[L1] Wikipedia, *List of CD-i games*: <https://en.wikipedia.org/wiki/List_of_CD-i_games>.
- \[T1] The Cutting Room Floor, CD-i page (built-in test menu).
- \[E1] CD-i Emulator: <https://www.cdiemu.org/>.
- \[E2] CDi_MiSTer README and `doc/quirks.md`: <https://github.com/MiSTer-devel/CDi_MiSTer>.
- \[E3] zcdi core documentation: <https://docs.libretro.com/library/zcdi/>.
- \[E4] CeDImu README: <https://github.com/Stovent/CeDImu>.
- \[E5] MAME documentation: <https://docs.mamedev.org/>.
- Philips, *CDI 910 Technical Training Manual*: <https://icdia.co.uk/techdocs/tech_training_cdi910.pdf> (two-chip video boards).
