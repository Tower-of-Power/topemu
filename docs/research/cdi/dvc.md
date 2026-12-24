<!-- SPDX-License-Identifier: MPL-2.0 -->
# Philips CD-i: Digital Video Cartridge

- **Date:** 2026-12-24
- **Slug:** `cdi`. Unknowns: U-4680..U-4684.
- **Status:** specification for the `dvc` module of `top-cdi` (plan tickets G2 to G10). When that module exists, this text moves into its header and this file goes away.
- **Model to build first:** 22ER9141/20, the VMPEG board. Its register windows start at `0xE03000` (audio) and `0xE04000` (video).

The RAM, registers and decoders of the cartridge, with the evidence for
each statement. Marks:

- **official**: a manufacturer document says it for this chip.
- **sister**: Motorola's summary of the MCD270 says it. That chip replaces both
  decoders on the later IMPEG board and keeps the MCD251 video layout; see
  [The two summaries](#the-two-summaries).
- **reference**: reference emulators do it and give no other source. MAME and
  CDi_MiSTer share one line of work \[M1] \[F1], so they count as **one witness**
  even when they agree.
- **trace**: a driver access recorded in CD-i Emulator and published in \[F2] or \[F3].
- **inferred**: follows from the above, with the reason given.

The reference sources were read for behaviour. No code or data is copied from
them; names of bits and registers are theirs or the driver's.

## Versions

| Part | ROM | Decoders | Connection |
| --- | --- | --- | --- |
| 22ER9143/00 | 1.0–2.1 | gate arrays | 100 pins, analogue picture; prototype without the 1 MB of RAM |
| 22ER9141/00 | 2.1, 2.3, 3.x | gate arrays (GMPEG): GSC38GG307 audio, GSC02UH307 video | 100 pins, analogue picture |
| 22ER9141/20 | 4.1 | VMPEG: GSC38GG307 audio, MCD251 video | 100 pins, analogue picture |
| 22ER9956/20 | 5.x | VMPEG | 120 pins, digital picture |
| 22ER9956/40 | 6.x | IMPEG: MCD270 | 120 pins, digital picture |

Write-ups \[D1] \[C1]. The 22ER9424 is a 22ER9141 with another ROM for the
professional players. GMPEG and VMPEG also carry a DSP56001, whose program is
the module `dspcode` of the cartridge ROM \[C1]. Cartridges that know White Book
discs show their pictures with wider pixels so that 352 fill the line \[D1].

## Address map

| Range | Target | Mark |
| --- | --- | --- |
| `0xD00000`–`0xDFFFFF` | 1 MB of system RAM | reference, trace |
| `0xE00000`–`0xE3FFFF` | registers, `A15..A1` decoded, so repeated every 64 KB | reference |
| `0xE40000`–`0xE7FFFF` | ROM; the 128 KB image appears twice | reference |
| `0xE80000`–`0xEFFFFF` | the video decoder's 512 KB of DRAM | reference; the size is official \[V1] |

| Register window | Target | Mark |
| --- | --- | --- |
| `0xE01000`–`0xE01FFF` | pixel clock select, write only: bit 0 set gives the 13.5 MHz clock of Video CD, clear the CD-i clock | reference |
| `0xE03000`–`0xE03024` | audio decoder | reference, trace |
| `0xE04000`–`0xE040F4` | video decoder | reference, trace |

MAME ignores the pixel clock select; CDi_MiSTer implements it.

**Quirk 1: the decoder DRAM is not always there.** Both references give a bus
error in the DRAM window until the registers have been written 64 times. They
say that this only keeps the memory probe of the system ROM out and that the
real mechanism is not known. The manufacturer has the mechanism: the chip select
`CS2` of the DRAM can only be used while the decoder is in *transparent* or
*debug* mode (**official**, \[V1] host interface, \[V2] external interfaces). The
register that sets the mode is not named. The first accesses recorded from the
driver are writes of 1 and 4 to `0x0DA` (**trace**, \[F3]); on the MCD270 that
address is the global control register, so it is the first candidate. On an IMPEG
board the same register gets `0x0201` before the microcode is loaded and
`0x005C` after it \[F2]. U-4680.

**Interrupts.** The two decoders drive one request, which shares the
processor's `IN4` with the CD interface. A latch on the main board gives the
line to whichever asked first and keeps it there until that request goes away;
the vector comes from the owner. If both decoders ask, the audio vector is
given (**reference**, \[M1] `cdi.cpp:378`, \[F1] `vmpeg.sv`).

**Data.** Both decoders take the MPEG system stream, not the elementary stream,
and each picks out its own stream number: `0xC0 | n` for audio and `0xE0 | n` for
video, `n` from 0 to 15 (**official** that the video chip removes the system
layer; numbers **reference**). There are two ways in:

1. DMA channel 1 of the processor, high byte of each word first. The transfer
   goes to the decoder whose command register started it.
2. Word writes to the video data input register at `0xE040DE`. In the references
   these also go to the decoder that owns the transfer, so the board and not
   the video chip must decode the address. On the MCD270 the audio stream has
   a register of its own (`0x11E`).

## Video decoder (MCD251)

Offsets from `0xE04000`. Names in **bold** are Motorola's.

| Offset | Name | Content | Mark |
| --- | --- | --- | --- |
| `0x002` | **T_PWI** | width of the picture decoded last | official |
| `0x004` | **T_PHE** | its height | official |
| `0x006` | **T_PRPA** | picture rate and pixel aspect codes | official |
| `0x008`, `0x00A` | T_TCH, T_TCL | its time code | reference |
| `0x01C`, `0x01E`, `0x020` | **B0_TCH**, **B0_TCL**, **B0_VSR** | time code and video status of picture buffer 0 | official |
| `0x030`, `0x032`, `0x034` | **B1_TCH**, **B1_TCL**, **B1_VSR** | the same, buffer 1 | official |
| `0x044`, `0x046`, `0x048` | **B2_TCH**, **B2_TCL**, **B2_VSR** | the same, buffer 2 | official |
| `0x050` | **VSTAT** | video decoder status | sister |
| `0x052`, `0x054`, `0x056` | **PWI**, **PHE**, **PRPA** | size and rate codes of the shown picture | sister, reference |
| `0x058`, `0x05A` | **TCH**, **TCL** | time code of the shown picture | sister, trace |
| `0x05C` | **VSR** | video status: picture type in bits 7–6, temporal reference in 5–0 | sister; bits reference |
| `0x05E` | **VSTS** | system status; bit 13 set while the input buffer has room | sister; bit reference |
| `0x060` | **VIER** | interrupt enable | sister, reference |
| `0x062` | **VISR** | interrupt status; a read clears it | sister; clearing reference |
| `0x064` | **VTIM** | timer period | sister, reference |
| `0x066`, `0x068`, `0x06A` | **Br**, **Bg**, **Bb** | border colour | official |
| `0x06C`, `0x06E` | **Yo**, **Xo** | offset of the picture area; the driver writes `0x1A` and `0x4A` | official, trace |
| `0x070`, `0x072` | **Ya**, **Xa** | active area; `0x118` and `0x180` (280 by 384) at 50 Hz | official, trace |
| `0x074`, `0x076` | **Yd**, **Xd** | position of the window on the screen | official, trace |
| `0x078`, `0x07A` | **Wh**, **Ww** | height and width of the window | official, trace |
| `0x07C`, `0x07E` | **Yw**, **Xw** | position of the window in the picture | official, trace |
| `0x088` | GEN_DEC_CMD | decoder command | reference |
| `0x08C` | GEN_VDI_CMD | input command; bit 14 is set when a time stamp arrives | reference |
| `0x092` | GEN_VID_BUF | reads 0 | reference |
| `0x098` | GEN_SYSCR | decoder clock, bits 20–6 of a 45 kHz counter; writable | reference |
| `0x09C` | GEN_SYNC_DIFF | reads 0 on a real player | reference |
| `0x09E` | GEN_DEC_DELAY | read as 1; a remark in \[F1] says that it changes on a real player | reference |
| `0x0A0` | GEN_DEC_TIM1 | decoding time stamp, bits 21–7 | reference |
| `0x0A4` | pictures waiting | | reference |
| `0x0A8` | GEN_PICT_RATE | period of the stream's pictures in 90 kHz units | reference |
| `0x0AA` | display period | 1800 at 50 Hz, 1500 at 60 Hz, same unit | reference; 60 Hz not confirmed |
| `0x0AC` | GEN_FRAME_RATE | countdown the driver tests before a window change | reference; the two disagree |
| `0x0AE` | TRLD | a write starts the timer period again | reference |
| `0x0C0` | **VSCMD** | system command | sister; bits reference |
| `0x0C2` | **VCMD** | video command | sister; bits reference |
| `0x0C4` | **VSEL** | stream number, 0 to 15 | sister, reference |
| `0x0C6` | **VSCR** | system control | sister; bits below |
| `0x0DA` | **GCR** | global control on the MCD270; the VMPEG driver writes 1, then 4 | sister, trace |
| `0x0DC` | **ICR** | interrupt control: the vector is in bits 10–3 | sister; bits reference |
| `0x0DE` | **VDI** | stream data input | sister, reference |
| `0x0E4` | **ABS** | actual buffer size | sister |
| `0x0E6` | | read once by the driver, value ignored | reference |
| `0x0F2` | **BSIZ** | block size | sister |
| `0x0F4` | **VFSTART** | start of the video FIFO in the DRAM | sister |

Each picture buffer has a block of 20 bytes with the layout of the temporal
block, with the time code 8 bytes in. The blocks start at `0x000`, `0x014`,
`0x028` and `0x03C`; one more at `0x050` is for the picture on the screen
(**inferred** from the official addresses, which are 20 bytes apart). The
MCD270 also names the word after the video status, the first pixel of the line
(**B0_BX** at `0x022`, and so on).

The driver also writes `0x002` to `0x006`. Both references keep the value for
reads; MAME hands it to its decoder in place of a sequence header. The list in \[F2] starts well but skips addresses inside
buffer 0; the official tables win.

A test program of CDi_MiSTer writes `0x2D4` to **ICR** \[F4]: vector `0x5A`, and 4 in bits 2–0, which is
also the level of `IN4`. That bits 2–0 hold the level is **inferred**.

### Interrupt bits (`0x060`, `0x062`)

| Bit | Name | Set when | Mark |
| --- | --- | --- | --- |
| 0 | SEQ | the shown picture is the first intra picture after a sequence header | reference |
| 1 | GOP | the same after a group header | reference |
| 2 | PIC | a new picture starts to show | reference, measured \[F2] |
| 3 | EOD | the last picture starts to show and nothing follows | reference |
| 4 | RFB | request for bits | name only |
| 5 | NDAT | a picture is due and none is decoded | reference |
| 6 | OVF | overflow | name only |
| 7 | DCL | with the register update | reference; meaning not known |
| 8 | TIM | the timer period ends | reference |
| 9 | ESI | end of sequence code | reference |
| 10 | EII | end of the ISO 11172 stream | reference |
| 11 | VSYNC | vertical synchronisation | reference |
| 12 | PAI | the pause is reached | reference |
| 13 | VCUP | the new window is in use | reference |
| 14, 15 | ERDD, ERDV | errors | name only |

A bit is set whether or not it is enabled; the driver polls disabled bits
(**reference**, \[F1]). The request is the AND of both registers, not zero.

### System command (`0x0C0`)

| Bit | Command | Effect in the references |
| --- | --- | --- |
| 2–0 | speed | 0 is normal. MAME multiplies the period by the value, so 1 is normal too; CDi_MiSTer documents value + 1 |
| 3 | play | playback starts 1000 periods of 45 kHz later |
| 4 | pause | playback stops; PAI after 100 periods |
| 5 | continue | as play, without a change of the size registers |
| 6 | step | the next picture shows |
| 7 | stop | playback stops |
| 8 | clear | the input and picture buffers are emptied |
| 9, 10 | search | decode starts again at a sequence header (both bits) or a group header (bit 10); MAME only, CDi_MiSTer ignores both |
| 12 | on | the decoder takes data |
| 13 | off | the decoder stops and forgets the stream |
| 15 | DMA | a transfer to this decoder starts |

Observed order from a cold start on a CDI 210/05: `2000`, `0100`, `1000`,
`8000`, `0008`, `8000` (\[F1], comments in `vmpeg.sv`). The delays of 1000 and
100 have no source (U-4683).

### Video command (`0x0C2`)

| Bit | Command |
| --- | --- |
| 2 | with bit 3: take the window registers at the next field, not with the next picture |
| 3 | take the window registers |
| 5 | video on |
| 8 | hide |
| 9 | show |
| 10 | show from the next picture |

Bit names come from the driver's own source text quoted in \[F1]; the timing is
**reference**. The references differ on bit 5: in MAME it shows the picture if
bit 8 is clear, in CDi_MiSTer it does nothing. The register values written since
the last command must not reach the picture before the command.

### System control (`0x0C6`)

Bit 6 selects RGB output (**sister**, \[V2]). Bit 2 set means that pictures wait
for their time stamps; clear, they show at their own rate. Bits 5–4 are a
decoder mode, bit 3 a CD-i mode and bits 1–0 a buffer size (names only, each
with a question mark in \[F1]). Values seen: `0x882D` in play and `0x8829` in fast forward.

### Clocks

- The timer counts 45 kHz divided by 8. With the driver's value of 55 it gives
  45 000 / (56 × 8) = 100.446 Hz; the driver adds 896 units of 90 kHz per
  interrupt, which is exactly that period (**reference**, with this check).
- The 45 kHz counter of the video decoder can be set by the processor; the one
  of the audio decoder cannot. Both run from the same source, and the audio one
  follows the disc on a real player \[F2]. How the board derives 45 kHz from its
  oscillators is not documented (U-4683).
- The MCD251 has a pin for a 90 kHz clock (**official**, `CLK_90`), the MCD270
  makes 90 kHz from the CD clock (**official**).
- Time stamps count 90 kHz. The registers show clocks and stamps in units of
  703.125 Hz, 128 of those periods, in 15 bits.

### Picture

At most 352 by 288 at 25 Hz or 352 by 240 at 30 Hz, up to 5 Mbit/s, shown at 50
or 60 Hz, with a border of a set colour (**official**). The modes are play,
freeze, step, slow and scan (**official**). The picture is behind the planes of
the MCD212 and shows where that chip gives way to external video
(\[V1], the section on digital switching; it names the MCD211, the earlier
form of that chip).

The DRAM holds 4 Mbit: the input buffer and the picture stores together
(**official**). Three stores of 352 by 288 take 456 192 of its 524 288 bytes and
leave 68 096 (**inferred**). CDi_MiSTer reports a full input above 62 000 bytes
and MAME at 65 536, and MAME queues eight pictures where the chip has three
stores. A model should keep to the memory of the chip.

## Audio decoder

GSC38GG307 with a DSP56001. No document of the gate array was found. Its
registers have the layout of the audio block of the MCD270, moved from offset
`0x200` to a window of its own, so Motorola's names can be used (**inferred**:
twelve addresses agree in function and none contradicts except where noted).

Offsets from `0xE03000`:

| Offset | Name | Content | Mark |
| --- | --- | --- | --- |
| `0x00` | **ADCR** | command: bit 0 stop, bit 15 DMA; bit 1 may be start, but the references ignore it | sister; bits 0 and 15 reference |
| `0x02` | **ADSR** | status, `0x0200` with the bits below | sister; bits reference |
| `0x04` | **ATIM** | audio timer; the driver writes 7 and reads 7 | sister, reference |
| `0x06` | **SCC** | system clock counter; read as `0x0900` | sister; value reference |
| `0x08` | **ASELS** | stream wanted, 0 to 15 | sister, reference |
| `0x0A` | **ACURS** | stream in use | sister, reference |
| `0x0C` | IVEC | interrupt vector in bits 7–0. On the MCD270 this is the left attenuator | reference |
| `0x0E` | | read as `0x0042`. On the MCD270 this is the right attenuator | reference |
| `0x10`, `0x12` | **AVRH**, **AVRL** | 45 kHz counter; a read of the high word holds the low word | sister, reference |
| `0x14`, `0x16` | **AHR1**, **AHR2** | the 32 bits of the last frame header | sister, reference |
| `0x18` | **ADDLY** or "run" | see quirk 2 | sources differ |
| `0x1A` | **AIOR** | interrupt status; a read clears it | sister, reference |
| `0x1C` | **AIER** | interrupt enable | sister, reference |
| `0x22` | DSPA | number of a DSP56001 host register | trace |
| `0x24` | DSPD | data of that register | trace |

| Bit | Status | Interrupt | Meaning |
| --- | --- | --- | --- |
| 0 | EOI | EOI | end of the ISO 11172 stream |
| 1 | CSU | CSU | the stream number has changed |
| 2 | UPD | UPD | a frame header was read |
| 3 | UNF | UNF | no data when a frame was due |
| 4 | DEC | DEC | decoding has started |
| 5 | | ERR | error |
| 6, 7 | | seen on a player, ignored by the driver | |
| 8 | | POLL | the timer period of the video decoder ends |

A DMA command clears UNF, which the Green Book asks for (chapter VIII,
8.2.4.3.3, as cited by the reference). Sound starts when the 45 kHz counter has
moved by the difference between the first presentation stamp and the clock
reference of its pack (**reference**).

**Quirk 2: `0x18`.** The references return 1 while the decoder runs. The MCD270
has the *audio decoder delay* at that place. Either the gate array differs or
the references read a delay as a flag. U-4682.

**Quirk 3: the DSP host port.** The DSPA values are the addresses of the
DSP56001 host interface (**official**, \[H1] section 10.2.3): 0 is ICR, 1 CVR,
2 ISR, 7 TXL. That explains the recorded sequence for an attenuation change:

| Write or read | Meaning |
| --- | --- |
| ICR = `0x80` | INIT: leave DMA mode |
| CVR = `0x93` | host command `0x13` |
| ISR reads `0x04` before each byte | bit 2, TRDY: the DSP can take a byte |
| TXL, four times | the four attenuations |
| ICR = `0xE2` | INIT, both DMA mode bits, TREQ: 8-bit DMA from the host to the DSP |

Two corrections to the references follow. The value 4 is TRDY and not the host
flag HF2, which is bit 3. And the DSP is put back into a DMA mode in which it
receives bytes, so it takes part in the data path; the note in MAME that the
driver uses it only for the attenuation ramp does not fit. A model that decodes
in one place may still ignore this, but the port should answer TXDE, TRDY and
DMA as the manual says.

**Attenuation.** The four bytes are, in order, right to right, left to right,
right to left and left to left. Bit 7 mutes; bits 6–0 are decibels
(**reference**, from a driver trace). In MAME both straight paths start at 0 dB
and both crossed paths mute.

**Sound.** Layer II at 44.1 kHz is what discs carry. The MCD270 decodes layers I
and II, all bit rates and modes, only at 44.1 kHz (**official** for that chip).

## The two summaries

The tables of the MCD251 \[V1] list 25 registers and leave out the system
control group. Those of the MCD270 \[V2] list the same 25 at the same addresses,
and also the control, audio, general and microcode registers. The names the
references took from a driver match the MCD270 table wherever both have one.
That is why **sister** evidence is used for the MCD251, and why it stays marked.
The two chips do differ: the MCD270 needs its microcode from the host (video at
`0x800`, `0x1000`, `0x1800`, audio at `0x2000`, `0x2800`, `0x3000`).
It also has an audio block size (`0x106`) and the start of an audio FIFO in the
DRAM (`0x114`), for which the older board shows no counterpart.

## Open points

| Number | What is open |
| --- | --- |
| [U-4680](../../unknowns/U-4680-cdi-dvc-address-map.md) | which register opens the DRAM window |
| [U-4681](../../unknowns/U-4681-cdi-dvc-video-decoder.md) | command bits and flags known only by name; decoder command; countdown |
| [U-4682](../../unknowns/U-4682-cdi-dvc-audio-decoder.md) | `0x18`, the constant reads, status bits 6 and 7 |
| [U-4683](../../unknowns/U-4683-cdi-dvc-buffering.md) | delays, buffer limits, source of the 45 kHz clock |
| [U-4684](../../unknowns/U-4684-cdi-dvc-ram-use.md) | speed of the 1 MB of RAM |

## References

- \[V1] Motorola, *MCD251 MPEG Full Motion Video Decoder*, technical summary MCD251TS/D, 1995: <https://icdia.co.uk/docs/mcd251ts.pdf>. Pins, tables 1–5 (page 2-7), figures 2–4.
- \[V2] Motorola, *MCD270 IMPEG Integrated Video and Audio Decoder*, technical summary: <https://icdia.co.uk/docs/mcd270ts.pdf>. Interfaces (2-245), tables 1–12 (2-247 to 2-250). A scan without text; read from the page images.
- \[H1] Motorola, *DSP56000/DSP56001 User's Manual*, 1990, section 10.2.3: <https://www.mirrorservice.org/sites/www.bitsavers.org/components/motorola/56000/56000/1990_DSP56000_DSP56001_Users_Manual.pdf>.
- \[D1] ICDIA, Digital Video cartridge page: <https://icdia.co.uk/accesories/dv.html>.
- \[C1] cdifan, *cdichips* README, "MPEG chips", commit `c1cf83642114`: <https://github.com/cdifan/cdichips>.
- \[M1] MAME, commit `6d6de13e5f38`: `src/mame/philips/cdidvc.cpp:95` (windows), `:147` (DMA), `:200` (interrupts), `:300` (64 writes); `src/mame/philips/cdi.cpp:112`, `:378`; `src/devices/video/mcd251.h:95` (bits), `mcd251.cpp:48` (delays), `:1009` on (registers); `src/devices/sound/gsc38gg307.cpp:395` on. BSD-3-Clause. Reference behaviour.
- \[F1] CDi_MiSTer, commit `5f4cc9efa645`: `rtl/vmpeg/vmpeg.sv`, `rtl/vmpeg/fma/dsp_registers.sv`, `rtl/vmpeg/fmv/mpeg_video.sv:418`. GPL-3.0. Reference behaviour with remarks from a real CDI 210/05.
- \[F2] The same, `doc/dvc.md`: units of time, timer value, attenuation trace.
- \[F3] The same, `doc/scratchpad/Notes.md:115` and `:145`: devices and first writes.
- \[F4] The same, `sim2/testroms/vmpegtest.asm:21`.
