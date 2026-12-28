<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 3do/fmv-cartridge: MPEG-1 Full Motion Video cartridge

Behaviour spec written under the clean-room policy
(`docs/process/CLEAN-ROOM.md`): this document describes what the hardware
does, with evidence. It contains no pasted source code and no line-by-line
transliteration of another implementation. Implementation works from this
spec and its tests; the reference sources cited here may be read, never copied.

- System / chip: `tdo` / cartridge on the 68-pin FMV connector (Woody bridge, C-Cube CL450, audio
  decoder, cartridge ROM)
- Status: draft. Standalone Woody register window, video/audio DMA paths, `top-mpeg1-audio` handoff and CL450 interface. No machine connects them yet. Issue #903.
- Sources: the survey in `crates/top-machine-tdo/src/pbus.rs` (register map section 8, behaviour
  section 11), the Panasonic FZ-1 Technical Guide and the C-Cube CL450 manual. Claims 1–14 use
  the survey for vendor evidence. Claims 15–18 come directly from the Portfolio FMV drivers.

## Behaviour

### 1. Parts and data flow

```text
 console RAM --RAMtoUNCLE DMA--> Woody --> CL450 --> 4 Mbit DRAM
             <--UNCLEtoRAM DMA-- Woody <-- pixels
 console RAM --RAMtoEXTERNAL---> Woody --> audio decoder
             <--EXTERNALtoRAM--- Woody <-- PCM
 CPU ---- 0x0340_C000 window --> Woody registers, ROM, CL450 and audio registers
 Woody --UNCINT---> CLIO secondary interrupt 2
```

- Compressed data and decoded data both cross console RAM. The cartridge has no video or audio
  output of its own: pictures come back as pixels in RAM, sound as PCM in RAM (claims 3, 4).
- The CL450 accepts a video elementary stream only (claim 8). Console software therefore reads the
  disc, splits the system stream, and feeds each decoder. A device model does not need the system
  demultiplexer of `top-mpeg1`. It is there for other machines and for tests.
- The console sees the cartridge only through the connector in section 2, so the whole device can
  sit behind one register window, four DMA channels and one interrupt line.

### 2. Connector

68 pins (claim 1). Directions are from the console.

| Signals | Direction | Use |
|---|---|---|
| `D31..D0` | both | data bus |
| `A5..A2`, `A15`, `A14` | out | register select, block select |
| `CLC2..CLC0`, `CREADY-` | out, in | bus cycle code and its acknowledge |
| `UNCREQW`, `UNCREQR`, `UNCACKW`, `UNCACKR` | in, in, out, out | video DMA request and acknowledge |
| `EXTREQW`, `EXTREQR`, `EXTACKW`, `EXTACKR` | in, in, out, out | audio DMA request and acknowledge |
| `UNCINT-` | in | interrupt request |
| `RESET-`, `X25M` | out | system reset, 25 MHz clock |

`A15:A14 = 11` selects the cartridge (CLIO header, "UNCLE"). Only `A5..A2` reach it, so the bridge
can tell apart 16 words, and a decoder that ignores `A13..A6` would repeat them every 64 bytes
through `0x0340_FFFF`. That repetition is a deduction from the pin list, not a measurement
(U-3740).

With no cartridge nobody drives `CREADY-`, and the access ends in the CLIO timeout abort (U-1077).

### 3. Register window

Word registers from `0x0340_C000` (claims 2, 5). Field layouts are in the survey table.

| Offset | Name | Access | Role |
|---|---|---|---|
| `00` | `FMVID` | R | identity: `03` in bits 31:24, no-ROM flag 23, type 22:16, revision 15:12, audio vendor 0 |
| `04` | `UNC_SYSBITS` | R/W | reserved, reads 0 |
| `08` | `ADDRREG` | W | address for the three indirect ports below |
| `0C` | `ROMREG` | R | one byte of cartridge ROM (up to 2 MiB) |
| `10` / `14` | `FMVCNTL` set / clear | R/W | DMA directions, chip resets, pixel format, resampling, interrupt enable |
| `18` | `AUDREG` | R/W | audio decoder register, low 8 bits |
| `1C` | `VIDREG` | R/W | CL450 register or DRAM word |
| `20` | `SIZEREG` | R/W | picture width 31:16, height 15:0 |
| `24` / `28` | `VID1` / `VID2` | R/W | sync and border geometry of the pixel stream |
| `2C` | `LFSRREG` | R/W | written during ROM reads, purpose unknown (U-1077) |
| `30` | `FMVSTAT` | R/W | bit 0: interrupt pending, write to clear |
| `34` / `38` | `DITHER1` / `DITHER2` | R/W | matrices for 16-bit pixels |

A set and clear pair writes ones: `10` sets the bits written as 1, `14` clears them, and Portfolio
reads both offsets (notably `GPIO1` and register dumps; full readback and pin-input behaviour remain
open in U-3743). For indirect accesses, Portfolio writes `(reg >> 1) | (1 << 10)` to `ADDRREG`
before reading or writing a CL450 internal register through `VIDREG` (low 16 bits), writes
`byte_addr >> 1` with bit 10 clear to read low CL450 DRAM through `VIDREG`, writes the register
index before accessing `AUDREG` (low 8 bits), and writes the ROM byte address (plus
`byte_addr >> 1` to `LFSRREG`) before reading one ROM byte from `ROMREG` (claim 17). Window
repetition, unmapped `ADDRREG` bits, `LFSRREG` side effects, `UNC_SYSBITS` write behaviour and most
`FMVCNTL` hardware effects remain open (U-1077, U-3740, U-3743).

### 4. DMA and interrupts

Four MADAM channels belong to the connector, each enabled in CLIO and completing with its own
secondary interrupt (claim 4).

| Channel | MADAM | CLIO enable bit | Secondary interrupt |
|---|---|---|---|
| RAM to CL450, coded video | `0x0330_04D0` | 13 | 4 |
| CL450 to RAM, pixels | `0x0330_0550` | 29 | 5 |
| RAM to audio decoder | `0x0330_04E0` | 14 | 6 |
| Audio decoder to RAM, PCM | `0x0330_0560` | 30 | 7 |

Pacing comes from the request lines. The bridge has FIFOs (video: 256 bytes read, 16 bytes write;
audio: 16 bytes each way, claim 3). The thresholds at which it raises a request are unknown
(U-3743).

The CL450 interrupt reaches the CPU through Woody, `UNCINT-` and CLIO secondary interrupt 2.
Portfolio services CL450 video interrupts on that line without setting `FMVCNTL` bit 0, clearing
the chip pin and host word 10 (section 6) and CLIO; `FMVSTAT` bit 0 and `FMVCNTL` bit 0 are
Woody's vertical sync interrupt status/clear and enable bits (claim 17; latching while masked,
write-0 behaviour and gating of CL450 interrupts remain open in U-3743).

### 5. How the console's system software uses it

1. At boot the loader reads `FMVID` with an abort handler installed. An abort means no cartridge.
   `03` in the top byte means Woody (claim 6).
2. If the no-ROM flag is clear, it reads the ROM through `ADDRREG` and `ROMREG`, authenticates it
   and installs the system update it contains (claim 6).
3. The update loads the CL450 microcode and registers two Portfolio devices, one for video and one
   for audio (claim 6).
4. Titles find the feature by opening those devices. They do not touch the registers (claim 6).

So the only software that depends on register detail is the cartridge ROM itself. Without a dump of
it a device model cannot be tested end to end. No dump is known to the project. When one is found,
record its size and hash in U-1077.

### 6. CL450 as seen by software

All of this section is `official` (CL450 manual, claims 7 to 14).

**Address space.** Bits 20:19 of a byte address select DRAM bank 0, DRAM bank 1, registers, or the
write-only coded data port. Registers are 16-bit words selected by bits 7:1.

**Loading.** The chip has no program after reset. The host writes program segments to instruction
memory (512 words of 32 bits, `CPU_iaddr` `3E`, `CPU_imem` `42`) and to DRAM, sets `CPU_pc` (`22`)
and writes 1 to `CPU_control` (`20`). The usual ready test is a non-zero value in host memory
word 15, which the program clears.

**Commands.** 16 words of host memory, reached through `HOST_raddr` (`88`, increments after a write,
not after a read) and `HOST_rdata` (`8C`). The host checks that bit 0 of `HOST_newcmd` (`56`) is 0,
writes a command code and arguments from word 0, and sets the bit. The program clears it when it has
taken the command.

| Code | Command | Code | Command |
|---|---|---|---|
| `000A` | Scan | `0111` | SetColorMode |
| `000B` | SingleStep | `030F` | SetBlank |
| `000C` | DisplayStill | `0406` | SetWindow |
| `000D` | Play | `0407` | SetBorder |
| `000E` | Pause | `0408` | NewPacket |
| `0103` | SetThreshold | `8000` | Reset |
| `0104` | SetInterruptMask | `8001` | InquireBufferFullness |
| `0105` | SetVideoFormat | `8102` | FlushBitstream |
| `0109` | SlowMotion | `8312` | AccessSCR |

Codes with bit 15 set run at once. The others enter a queue. Outside the idle and pause states the
queue advances when a picture has been decoded.

**Coded data.** It enters a FIFO of 16 words (CMEM), by CPU writes or by DMA, and drains into a
47,104-byte buffer in DRAM. `CMEM_dmactrl` (`84`) reports how empty the FIFO is and enables DMA
requests, which stay active while it has room. A full DRAM buffer stops the drain, never the
request logic of the host. `CMEM_control` (`80`) bit 5 swaps the bytes of each word.

**Interrupts.** The program ORs events into a status word in host memory and drives the interrupt
low, but only if the host has cleared the previous status. Otherwise events accumulate. The host
reads the status, writes 0 to it, and sets bit 7 of `HOST_control` (`90`). Eleven events exist:

| Mask bit | Event | Mask bit | Event |
|---|---|---|---|
| 0 | data error | 6 | picture decoded |
| 1 | new picture shown | 8 | buffer underflow |
| 2 | first I picture of a group shown | 9 | sequence header found |
| 3 | first I picture of a sequence shown | 10 | ready for data |
| 4 | last picture before a sequence end shown | 11 | Scan finished |
| 5 | sequence end found | | |

**Damaged data.** An illegal pattern or a `sequence_error_code` abandons the picture. After a B
picture, decoding resumes at the next picture of any type. After an I or P picture it resumes at the
next I picture. Meanwhile the nearest correct reference picture stays on display (claim 14).

**Defaults without headers.** After loading, Reset or a sequence end code the decoder assumes
352 by 240 at 30 pictures per second with the default matrices, and waits for an I picture.

### 7. Time

| Quantity | Value | Claim |
|---|---|---|
| CL450 clock | 40 MHz nominal | 9 |
| Clock reference counter | clock / 444 = 90,090 Hz, 33 bits | 12 |
| Synchronization window | 3000 counts, about 33 ms | 12 |
| Coded data rate | up to 5 Mbit/s | 11 |
| Audio decoder clock | 20 MHz | 3 |

- For each picture the program compares its time stamp with the counter. Inside the window it
  decodes. If the picture is early by more, it repeats the previous one for a picture time and
  compares again. If it is late by more, it skips the picture, but only a B picture.
- A picture without a time stamp gets the previous one plus a picture period. If no time stamp ever
  arrived, there is no synchronization.
- B pictures are shown while they are still being decoded. About 55% of the macroblocks are ready
  when the first line can appear. Reference pictures are complete before they are shown.
- The relation of the 40 MHz clock to the console's 25 MHz, and the pixel rate into RAM, are
  unknown (U-3745, U-3742).

### 8. Shape of a device model

Recommendations for the implementation issue, not hardware facts.

1. Three components: the bridge (window, ROM port, DMA pacing, interrupt), the CL450, and the audio
   decoder. The CL450 and the audio decoder are discrete parts that other machines also used, so they
   belong in chip crates of their own.
2. The [U-3741 decision](https://github.com/Tower-of-Power/topemu/issues/903#issuecomment-8010484877)
   sets the boundary at the command interface of section 6. The [standalone chip](../../../crates/top-cl450/src/lib.rs)
   models command delivery, interrupt masking and service, coded input, sequence defaults, recovery and
   synchronized decoding from packet commands or explicit lengths and targets. The caller applies
   the sequence part of Reset at an explicit execution event. Program loading, other command effects
   and guest scheduling remain open. The cartridge's program version is still unknown.
3. What `top-mpeg1` provides and what the CL450 model adds:

| Topic | `top-mpeg1` | To add for the CL450 |
|---|---|---|
| Coded data buffer | 64 KiB, no pacing | Schedule the FIFO and 47,104-byte limit implemented by `top-cl450` |
| End of a picture | found at the next start code | same data dependency, decode time to be charged |
| Pictures without a sequence header | accepts an explicit format, otherwise drops them before the first header | the standalone chip supplies the defaults of section 6 |
| Time stamps | picture start offset before slice decoding | `top-cl450` interprets Portfolio `NewPacket` words, matches packets and extrapolates. The caller selects decode targets and schedules retries in guest time |
| Reordering | done | one more display delay if the program has one |
| Pixels | 4:2:0 planes | window, border, conversion to RGB, resampling, dither |
| Rounding | own transform | unknown, U-3746 |
| Damaged data | conceals by default, can reject a damaged picture before reference rotation | recovery follows section 6, detection limits remain open (U-3747) |

4. An absent cartridge must keep today's behaviour: the window aborts.

### 9. Portfolio video packet submission

The driver issues `0408` for each nonempty video write and waits for command acceptance before
starting DMA (claim 15). Host word 1 holds the payload byte count, excluding any halfwords Woody
will skip for alignment. Word 2 bit 15 indicates a presentation time stamp. Read the 32 bits from
word 2 bits 1:0, word 3 bits 14:0 and word 4 bits 14:0, most significant part first. Without a
stamp the driver sends the count and three zeros. A zero-length write takes a separate
discontinuity path. It does not describe an empty packet.

The driver establishes what the host writes. The program's conversion to a decode target, including
the missing high clock bit and picture reordering, remains open (U-3750). For the standalone
model's dispatch contract see CL450 notes 13–14.

For halfword-aligned video, the driver rounds the start down and the end up to four-byte
boundaries (claim 16). It programs MADAM with the aligned byte count minus four. In `FMVCNTL`,
bit 22 omits the leading halfword, bit 21 the trailing halfword, and bit 7 enables video input.
The [standalone bridge](../../../crates/top-tdo/src/fmv.rs) takes the effective bits for each
transfer. How the physical bridge latches them and accounts for padding is open (U-3752).

### 10. Portfolio audio DMA and PCM handoff

Coded audio writes (`RAMtoEXTERNAL`, `0x0330_04E0`) follow the same halfword alignment rule using
`FMVCNTL` bit 24 (skip first audio halfword), bit 23 (skip last audio halfword) and bit 5 (audio
DMA in enable, set after programming MADAM), through Woody's 16-byte audio write FIFO (claim 18).
Zero-length writes start no DMA and act as end-of-stream / reset signals.

Decoded PCM reads (`EXTERNALtoRAM`, `0x0330_0560`) program 4-byte-aligned buffers with length
minus four and enable `FMVCNTL` bit 4 (audio DMA out enable). Portfolio's driver overview notes
that write DMA bursts (4 × 4 bytes) run when the input FIFO is empty and read DMA bursts (4 × 4
bytes) run when the output FIFO is full. Portfolio configures the audio decoder for 16-bit
MSB-first stereo PCM (1,152 stereo pairs = 4,608 bytes per Layer II access unit), leaves bit 4
enabled between consecutive reads so Woody's 16-byte read FIFO keeps buffering decoded PCM, and
temporarily clears bit 4 to pause an active read while waiting for coded writes (claim 18). DMA
completions fire CLIO `INT1` bits 6 (`DEXTW`) and 7 (`DEXTR`); decoder events share `INT1` bit 2
(`PDINT`), cleared in Woody by enabling `GPIODIR0` (bit 14) and pulsing `GPIO0` (bit 17) high then
low, while hard audio reset writes `1` to `FMVCNTL_S` bit 2 (`RESETAUDIO`) without clearing it
(claim 18).

The [standalone audio DMA path](../../../crates/top-tdo/src/fmv/audio.rs) connects those Woody
FIFOs directly to `top-mpeg1-audio::Audio` through a 2,304-sample-pair PCM ring, modelling
`RESETAUDIO`/`RESETFMV` as self-clearing write-1 strobes. Chip-specific `AUDREG` registers (`0x18`)
remain open in U-3744, and exact hardware skip-latch, burst-threshold, `SBOF`, reset readback and
`GPIO0` edge timing remain open in U-3743 and U-3754.

## Claims, citations and confidence

"Survey" is `crates/top-machine-tdo/src/pbus.rs`, whose own references give the pinned files. "CL450"
is the *CL450 MPEG Video Decoder User's Manual*, C-Cube part 90-1450-101, 1994
(<https://bitsavers.org/components/c-cube/>). "FZ-1" is the *Panasonic FZ-1 Technical Guide*, order
CPD9310013G0 (<https://3dodev.com/documentation/manuals_and_schematics>).

| # | Claim | Citation | Confidence |
|---|-------|----------|------------|
| 1 | Connector pins, signal names and directions | FZ-1 §4-5, pp. 4-11 and 4-12 | `official` |
| 2 | The window is at `0x0340_C000`, selected by `A15:A14 = 11` | `crates/top-clio/src/lib.rs`, register map; survey §8 | `official` |
| 3 | The bridge connects a CL450 and one of two audio decoders (TI TMS320AV110, LSI L64111), with the listed FIFOs and clocks | Survey §11.2 | `official (vendor source)` |
| 4 | Four MADAM channels, their CLIO enable bits and interrupts | Survey §8; CLIO and MADAM headers; FZ-1 p. 4-12 for the request lines | `official` |
| 5 | Register offsets and fields | Survey §8 | `official (vendor source)` |
| 6 | Probe, ROM authentication, microcode load and the two devices | Survey §11.3 | `official (vendor source)` |
| 7 | Address decoding and register addresses | CL450 §4.1, tables 4-1, 8-3 and 8-4 | `official` |
| 8 | Only elementary video streams are accepted | CL450 §9.1.2 | `official` |
| 9 | Clock, and 4 Mbit of DRAM | CL450 §1.2.1, §13.3.1 | `official` |
| 10 | Program loading, defaults | CL450 §10.1, §10.2, tables 10-3 to 10-5 | `official` |
| 11 | Coded data path and rate | CL450 §8.3.1, §9.1.2, §15.3 | `official` |
| 12 | Synchronization rule and counter rate | CL450 §13.2.3, §13.3.1 | `official` |
| 13 | Commands, queue, interrupts, early display of B pictures | CL450 §8.3.3, §11.4, table 11-2, §12.2, table 9-2, §15.3.2 | `official` |
| 14 | Error recovery | CL450 §12.3 (ERR), §15.2 | `official` |
| 15 | Video payload count, presentation time and command acceptance before DMA | Portfolio OS, [CL450 reference 6](../../../crates/top-cl450/src/lib.rs) | `official (vendor source)` |
| 16 | MADAM length minus four, independent first and last halfword skips and video input enable | Portfolio OS, [Woody references 1–2](../../../crates/top-tdo/src/fmv.rs) | `official (vendor source)` |
| 17 | `ADDRREG` encoding for CL450/ROM/audio indirect ports, `FMVCNTL_S`/`C` driver reads and `SBOF` reset state, and `FMVSTAT` vertical sync status/clear accesses | Portfolio OS, [Woody references 2, 6, 8–9](../../../crates/top-tdo/src/fmv.rs) | `official (vendor source)` |
| 18 | Audio DMA halfword alignment (`FMVCNTL` bits 24:23, 5:4), 16-bit MSB-first stereo PCM reads, `ADMA_OUT` pausing, `RESETAUDIO` and `GPIO0` audio interrupt clear pulse | Portfolio OS, [Woody references 2, 10–11](../../../crates/top-tdo/src/fmv.rs) | `official (vendor source)` |

The CL450 manual covers program versions 2.00 to 2.FF. The version in the cartridge ROM is not
known, so claims 10 and 12 to 14 describe the chip vendor's program and may not match it (U-3741).

## Divergences

- The survey records that the reference emulator, Opera, does not emulate the cartridge. MAME
  answers the identity read with "Woody, no ROM" and models nothing else. Neither can serve as a
  reference for this device.
- No other source on the bridge was found. The searches covered the 3dodev.com documentation, the
  FZ-1 guide and the C-Cube manuals.

## Open questions

- Indirect addressing and window repetition → [U-3740](../../unknowns/U-3740-tdo-fmv-indirect-addressing.md)
- CL450 program and level of modelling → [U-3741](../../unknowns/U-3741-tdo-fmv-cl450-program.md)
- Pixel stream into RAM → [U-3742](../../unknowns/U-3742-tdo-fmv-pixel-output.md)
- Control bits and DMA requests → [U-3743](../../unknowns/U-3743-tdo-fmv-control-and-dma.md)
- Audio decoder → [U-3744](../../unknowns/U-3744-tdo-fmv-audio-decoder.md)
- Clocks and decoding time → [U-3745](../../unknowns/U-3745-tdo-fmv-clocks-and-decode-time.md)
- Transform rounding → [U-3746](../../unknowns/U-3746-tdo-fmv-cl450-transform-rounding.md)
- Limits of error detection → [U-3747](../../unknowns/U-3747-tdo-fmv-cl450-error-concealment.md)
- Command service and host memory layout → [U-3748](../../unknowns/U-3748-tdo-fmv-command-service.md)
- Timing comparison and damaged pictures → [U-3749](../../unknowns/U-3749-tdo-fmv-sync-errors.md)
- Packet arguments and extrapolation → [U-3750](../../unknowns/U-3750-tdo-fmv-packet-timing.md)
- Interrupt mask defaults, polarity and sampling → [U-3751](../../unknowns/U-3751-tdo-fmv-interrupt-mask.md)
- Video padding, skip latches and FIFO occupancy → [U-3752](../../unknowns/U-3752-tdo-fmv-video-alignment.md)
- Audio DMA alignment, FIFO/ring stalls, reset and `GPIO0` clear → [U-3754](../../unknowns/U-3754-tdo-fmv-audio-dma.md)
- Absent cartridge, identity values, `LFSRREG`, FIFO thresholds → [U-1077](../../unknowns/U-1077-tdo-fmv-cartridge-survey.md)

## Test expectations

- Without a cartridge every access to the window aborts, and boot is unchanged (existing tests).
- Identity, ROM port, set/clear registers, indirect CL450 host accesses and vertical sync status:
  unit tests from sections 3–4 (`crates/top-tdo/src/fmv/tests.rs`), tagged
  `official (vendor source)`.
- CL450 host interface: ready word, command handshake, address increment, interrupt accumulation
  and FIFO status, as unit tests from section 6, tagged `official`.
- Sequence defaults: decode an I picture without a header after startup, Reset and sequence end.
  Check that the preceding picture flushes at its own size, the next picture keeps its byte
  offset and only an actual header contributes interrupt bit 9 (section 6, `official`).
- Synchronization: early, on time and late pictures against the 3000-count window, with a late P
  picture that must not be skipped, tagged `official`. Check the buffered offset on retry,
  both predictors after a late B and the absence of a picture-decoded event in both cases.
- Packet timing: split a start code across packets, put several pictures in one packet and
  check retries, dropped pictures, fractional periods and wrap against CL450 notes 10–11.
- Packet commands: check all PTS fields, absent stamps, queue snapshots and retry after stamp
  storage fills. Compare the selected target with explicit packet timing (CL450 notes 13–14).
- Woody video input: verify all four alignments and stalls at both FIFOs. Split a picture start
  across aligned DMA transfers and check its byte offset, decode target and pixels (claim 16).
- Woody audio DMA and `top-mpeg1-audio` handoff: verify all four audio skip-bit combinations,
  Layer I/II decode bit-exact against `top-mpeg1-audio`, split-frame DMA writes, stalls across the
  write FIFO, decoder coded buffer, PCM ring and read FIFO, `ADMA_OUT` pause/resume, hard/soft
  reset and CLIO `INT1` bits 2/6/7 with `GPIO0` handshake (claim 18).
- Interrupt mask changes follow CL450 note 12. Check command snapshots, the picture that permits
  dispatch, accumulated events and the status word across acknowledgement.
- Decoding: `cargo test -p top-mpeg1` covers the standard. The rounding of the real chip needs a
  capture (U-3746).
- End to end: a synthetic program that drives the window directly can test the device without the
  cartridge ROM. The Portfolio path needs the user's own ROM dump.
