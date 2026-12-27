// SPDX-License-Identifier: MPL-2.0
//! # Philips CD-i Digital Video Cartridge (`22ER9141/20`, VMPEG)
//!
//! ## Overview
//!
//! The pluggable expansion cartridge that adds 1 MiB of system RAM, a 128 KiB
//! ROM, 512 KiB of video decoder DRAM, an MPEG-1 video decoder (`MCD251` on
//! VMPEG) and an MPEG-1 audio decoder (`GSC38GG307` with a `DSP56001`). First
//! target: the `22ER9141/20` VMPEG board, whose register windows start at
//! `0xE03000` (audio) and `0xE04000` (video).
//!
//! Evidence marks used below:
//!
//! - **official**: a manufacturer document says it for this chip.
//! - **sister**: Motorola's summary of the `MCD270` says it. That chip
//!   replaces both decoders on the later IMPEG board and keeps the `MCD251`
//!   video layout (see "The two summaries" below).
//! - **reference**: reference emulators do it and give no other source. MAME
//!   and `CDi_MiSTer` share one line of work \[M1]\[F1], so they count as
//!   **one witness** even when they agree.
//! - **trace**: a driver access recorded in CD-i Emulator and published in
//!   \[F2] or \[F3].
//! - **inferred**: follows from the above, with the reason given.
//!
//! The reference sources were read for behaviour. No code or data is copied
//! from them; names of bits and registers are theirs or the driver's.
//!
//! ## State of this module
//!
//! G2 covers the four windows, ROM interleaving, pixel clock selection and
//! the decoder DRAM gate. F2 uses the video interrupt registers and vertical
//! retrace input (quirk 6). G4 adds the audio registers and the video timer
//! that polls them. Still open are the remaining `MCD251` registers (G3),
//! stream delivery (G5), video output keying (G6) and buffer timing (G7).
//!
//! ## Versions
//!
//! | Part | ROM | Decoders | Connection |
//! |---|---|---|---|
//! | `22ER9143/00` | 1.0–2.1 | gate arrays | 100 pins, analogue picture; prototype without the 1 MiB of RAM |
//! | `22ER9141/00` | 2.1, 2.3, 3.x | gate arrays (GMPEG): `GSC38GG307` audio, `GSC02UH307` video | 100 pins, analogue picture |
//! | `22ER9141/20` | 4.1 | VMPEG: `GSC38GG307` audio, `MCD251` video | 100 pins, analogue picture |
//! | `22ER9956/20` | 5.x | VMPEG | 120 pins, digital picture |
//! | `22ER9956/40` | 6.x | IMPEG: `MCD270` | 120 pins, digital picture |
//!
//! Write-ups \[D1]\[C1]. The `22ER9424` is a `22ER9141` with another ROM for
//! the professional players. GMPEG and VMPEG also carry a `DSP56001`, whose
//! program is the module `dspcode` of the cartridge ROM \[C1]. Cartridges
//! that know White Book discs show their pictures with wider pixels so that
//! 352 fill the line \[D1].
//!
//! ## Address map
//!
//! | Range | Target | Mark |
//! |---|---|---|
//! | `0xD00000`–`0xDFFFFF` | 1 MiB of system RAM | reference, trace |
//! | `0xE00000`–`0xE3FFFF` | registers, `A15..A1` decoded, so repeated every 64 KiB | reference |
//! | `0xE40000`–`0xE7FFFF` | ROM; the 128 KiB image appears twice | reference |
//! | `0xE80000`–`0xEFFFFF` | the video decoder's 512 KiB of DRAM | reference; the size is official \[V1] |
//!
//! | Register window | Target | Mark |
//! |---|---|---|
//! | `0xE01000`–`0xE01FFF` | pixel clock select, write only: bit 0 set gives the 13.5 MHz clock of Video CD, clear the CD-i clock | reference |
//! | `0xE03000`–`0xE03024` | audio decoder (`GSC38GG307`) | reference, trace |
//! | `0xE04000`–`0xE040F4` | video decoder (`MCD251`) | reference, trace |
//!
//! MAME ignores the pixel clock select; `CDi_MiSTer` implements it.
//!
//! ## Video decoder register map (`MCD251`)
//!
//! Offsets from `0xE04000`. Names in **bold** are Motorola's.
//!
//! | Offset | Name | Content | Mark |
//! |---|---|---|---|
//! | `0x002` | **`T_PWI`** | width of the picture decoded last | official |
//! | `0x004` | **`T_PHE`** | its height | official |
//! | `0x006` | **`T_PRPA`** | picture rate and pixel aspect codes | official |
//! | `0x008`, `0x00A` | `T_TCH`, `T_TCL` | its time code | reference |
//! | `0x01C`, `0x01E`, `0x020` | **`B0_TCH`**, **`B0_TCL`**, **`B0_VSR`** | time code and video status of picture buffer 0 | official |
//! | `0x030`, `0x032`, `0x034` | **`B1_TCH`**, **`B1_TCL`**, **`B1_VSR`** | the same, buffer 1 | official |
//! | `0x044`, `0x046`, `0x048` | **`B2_TCH`**, **`B2_TCL`**, **`B2_VSR`** | the same, buffer 2 | official |
//! | `0x050` | **`VSTAT`** | video decoder status | sister |
//! | `0x052`, `0x054`, `0x056` | **`PWI`**, **`PHE`**, **`PRPA`** | size and rate codes of the shown picture | sister, reference |
//! | `0x058`, `0x05A` | **`TCH`**, **`TCL`** | time code of the shown picture | sister, trace |
//! | `0x05C` | **`VSR`** | video status: picture type in bits 7–6, temporal reference in 5–0 | sister; bits reference |
//! | `0x05E` | **`VSTS`** | system status; bit 13 set while the input buffer has room | sister; bit reference |
//! | `0x060` | **`VIER`** | interrupt enable | sister, reference |
//! | `0x062` | **`VISR`** | interrupt status; a read clears it | sister; clearing reference |
//! | `0x064` | **`VTIM`** | timer period | sister, reference |
//! | `0x066`, `0x068`, `0x06A` | **`Br`**, **`Bg`**, **`Bb`** | border colour | official |
//! | `0x06C`, `0x06E` | **`Yo`**, **`Xo`** | offset of the picture area; the driver writes `0x1A` and `0x4A` | official, trace |
//! | `0x070`, `0x072` | **`Ya`**, **`Xa`** | active area; `0x118` and `0x180` (280 by 384) at 50 Hz | official, trace |
//! | `0x074`, `0x076` | **`Yd`**, **`Xd`** | position of the window on the screen | official, trace |
//! | `0x078`, `0x07A` | **`Wh`**, **`Ww`** | height and width of the window | official, trace |
//! | `0x07C`, `0x07E` | **`Yw`**, **`Xw`** | position of the window in the picture | official, trace |
//! | `0x088` | `GEN_DEC_CMD` | decoder command | reference |
//! | `0x08C` | `GEN_VDI_CMD` | input command; bit 14 is set when a time stamp arrives | reference |
//! | `0x092` | `GEN_VID_BUF` | reads 0 | reference |
//! | `0x098` | `GEN_SYSCR` | decoder clock, bits 20–6 of a 45 kHz counter; writable | reference |
//! | `0x09C` | `GEN_SYNC_DIFF` | reads 0 on a real player | reference |
//! | `0x09E` | `GEN_DEC_DELAY` | read as 1; a remark in \[F1] says that it changes on a real player | reference |
//! | `0x0A0` | `GEN_DEC_TIM1` | decoding time stamp, bits 21–7 | reference |
//! | `0x0A4` | pictures waiting | | reference |
//! | `0x0A8` | `GEN_PICT_RATE` | period of the stream's pictures in 90 kHz units | reference |
//! | `0x0AA` | display period | 1800 at 50 Hz, 1500 at 60 Hz, same unit | reference; 60 Hz not confirmed |
//! | `0x0AC` | `GEN_FRAME_RATE` | countdown the driver tests before a window change | reference; the two disagree |
//! | `0x0AE` | `TRLD` | a write starts the timer period again | reference |
//! | `0x0C0` | **`VSCMD`** | system command | sister; bits reference |
//! | `0x0C2` | **`VCMD`** | video command | sister; bits reference |
//! | `0x0C4` | **`VSEL`** | stream number, 0 to 15 | sister, reference |
//! | `0x0C6` | **`VSCR`** | system control | sister; bits below |
//! | `0x0DA` | **`GCR`** | global control on the `MCD270`; the VMPEG driver writes 1, then 4 | sister, trace |
//! | `0x0DC` | **`ICR`** | interrupt control: the vector is in bits 10–3 | sister; bits reference |
//! | `0x0DE` | **`VDI`** | stream data input | sister, reference |
//! | `0x0E4` | **`ABS`** | actual buffer size | sister |
//! | `0x0E6` | | read once by the driver, value ignored | reference |
//! | `0x0F2` | **`BSIZ`** | block size | sister |
//! | `0x0F4` | **`VFSTART`** | start of the video FIFO in the DRAM | sister |
//!
//! Each picture buffer has a block of 20 bytes with the layout of the
//! temporal block, with the time code 8 bytes in. The blocks start at `0x000`,
//! `0x014`, `0x028` and `0x03C`; one more at `0x050` is for the picture on
//! the screen (**inferred** from the official addresses, which are 20 bytes
//! apart). The `MCD270` also names the word after the video status, the first
//! pixel of the line (`B0_BX` at `0x022`, and so on).
//!
//! A test program of `CDi_MiSTer` writes `0x2D4` to `ICR` \[F4]: vector
//! `0x5A`, and 4 in bits 2–0, which is also the level of `IN4`. That bits
//! 2–0 hold the level is **inferred**.
//!
//! ### Video interrupt bits (`0x060`, `0x062`)
//!
//! | Bit | Name | Set when | Mark |
//! |---|---|---|---|
//! | 0 | `SEQ` | the shown picture is the first intra picture after a sequence header | reference |
//! | 1 | `GOP` | the same after a group header | reference |
//! | 2 | `PIC` | a new picture starts to show | reference, measured \[F2] |
//! | 3 | `EOD` | the last picture starts to show and nothing follows | reference |
//! | 4 | `RFB` | request for bits | name only |
//! | 5 | `NDAT` | a picture is due and none is decoded | reference |
//! | 6 | `OVF` | overflow | name only |
//! | 7 | `DCL` | with the register update | reference; meaning not known |
//! | 8 | `TIM` | the timer period ends | reference |
//! | 9 | `ESI` | end of sequence code | reference |
//! | 10 | `EII` | end of the ISO 11172 stream | reference |
//! | 11 | `VSYNC` | vertical synchronisation | reference |
//! | 12 | `PAI` | the pause is reached | reference |
//! | 13 | `VCUP` | the new window is in use | reference |
//! | 14, 15 | `ERDD`, `ERDV` | errors | name only |
//!
//! A bit is set whether or not it is enabled; the driver polls disabled bits
//! (**reference**, \[F1]). The request is the AND of both registers, not zero.
//!
//! ### Video system command (`0x0C0`), video command (`0x0C2`), control (`0x0C6`)
//!
//! - `VSCMD` (`0x0C0`): bits 2–0 speed (0 normal; MAME multiplies period by
//!   value, `CDi_MiSTer` documents value + 1), bit 3 play (starts 1000
//!   periods of 45 kHz later), bit 4 pause (`PAI` after 100 periods), bit 5
//!   continue, bit 6 step, bit 7 stop, bit 8 clear buffers, bits 9–10 search
//!   (MAME only), bit 12 on, bit 13 off, bit 15 DMA start. Observed cold
//!   start on a CDI 210/05: `2000`, `0100`, `1000`, `8000`, `0008`, `8000`
//!   (\[F1], `vmpeg.sv`). Delays of 1000 and 100 are [U-4683].
//! - `VCMD` (`0x0C2`): bit 2 with bit 3 takes window registers at next field
//!   rather than next picture, bit 3 takes window registers, bit 5 video on
//!   (references differ), bit 8 hide, bit 9 show, bit 10 show from next
//!   picture.
//! - `VSCR` (`0x0C6`): bit 6 selects RGB output (**sister**, \[V2]); bit 2
//!   waits for time stamps. Values seen: `0x882D` in play, `0x8829` in fast
//!   forward.
//!
//! ### Clocks and picture
//!
//! - The video timer counts 45 kHz divided by 8. With the driver's value of
//!   55 it gives `45 000 / (56 * 8) = 100.446 Hz` (896 units of 90 kHz per
//!   interrupt, **reference**).
//! - The `MCD251` has a 90 kHz clock pin (`CLK_90`, **official**); the
//!   `MCD270` makes 90 kHz from the CD clock (**official**). How the board
//!   derives 45 kHz is [U-4683].
//! - Picture: at most 352 by 288 at 25 Hz or 352 by 240 at 30 Hz, up to
//!   5 Mbit/s, shown at 50 or 60 Hz with a border colour (**official**),
//!   keyed behind the `MCD212` planes (\[V1], digital switching).
//! - DRAM holds 4 Mbit for input buffer and three picture stores together
//!   (**official**); three 352 by 288 stores take 456,192 of its 524,288
//!   bytes, leaving 68,096 (**inferred**).
//!
//! ## Audio decoder register map (`GSC38GG307`)
//!
//! Offsets from `0xE03000`. No document of the gate array was found; its
//! layout matches the audio block of the `MCD270` moved from offset `0x200`
//! (**inferred**).
//!
//! | Offset | Name | Content | Mark |
//! |---|---|---|---|
//! | `0x00` | **`ADCR`** | command: bit 0 stop, bit 15 DMA; bit 1 ignored by references | sister; bits 0, 15 reference |
//! | `0x02` | **`ADSR`** | status, `0x0200` with bits `EOI`(0), `UPD`(2), `UNF`(3), `DEC`(4). `CSU`(1) appears only in `AIOR` | sister, bits reference |
//! | `0x04` | **`ATIM`** | audio timer; references read 7 | sister, reference |
//! | `0x06` | **`SCC`** | system clock counter; references read `0x0900` | sister; value reference |
//! | `0x08` | **`ASELS`** | stream wanted, 0 to 15 | sister, reference |
//! | `0x0A` | **`ACURS`** | stream in use | sister, reference |
//! | `0x0C` | `IVEC` | interrupt vector in bits 7–0 (`MCD270`: left attenuator) | reference |
//! | `0x0E` | | reads `0x0042` (`MCD270`: right attenuator) | reference |
//! | `0x10`, `0x12` | **`AVRH`**, **`AVRL`** | 45 kHz counter; read of high word holds low word | sister, reference |
//! | `0x14`, `0x16` | **`AHR1`**, **`AHR2`** | 32 bits of the last frame header | sister, reference |
//! | `0x18` | **`ADDLY`** or run | references return 1 while running (quirk 2) | sources differ |
//! | `0x1A` | **`AIOR`** | interrupt status (`EOI`, `CSU`, `UPD`, `UNF`, `DEC`, `ERR`, bits 6–7, `POLL`(8)); read clears | sister, reference |
//! | `0x1C` | **`AIER`** | interrupt enable | sister, reference |
//! | `0x1E`, `0x20` | | read zero, ignore writes | reference \[M1] |
//! | `0x22` | `DSPA` | number of a `DSP56001` host register, reads zero | trace, read reference |
//! | `0x24` | `DSPD` | data of that register, reads 4 | trace, read reference |
//!
//! ## The two summaries
//!
//! The `MCD251` summary \[V1] lists 25 registers and leaves out the system
//! control group; the `MCD270` summary \[V2] lists the same 25 at the same
//! addresses plus control, audio, general and microcode registers. The
//! `MCD270` also needs host microcode and adds an audio block size (`0x106`)
//! and audio FIFO start (`0x114`).
//!
//! ## Behaviour and quirks
//!
//! 1. **The decoder DRAM is not always there.** Both references give a bus
//!    error in `0xE80000`–`0xEFFFFF` until the registers (`0xE00000`–`0xE3FFFF`)
//!    have been written 64 times, keeping the system ROM memory probe out
//!    (**reference**). Officially, chip select `CS2` of the DRAM is only
//!    enabled while the decoder is in transparent or debug mode \[V1]\[V2],
//!    and the driver starts by writing 1 and 4 to `0x0DA` (`GCR`, **trace**
//!    \[F3]). Until hardware traces confirm the gate register, this module
//!    models the 64-write unlock across `0xE00000`–`0xE3FFFF` (`choice` for
//!    byte and DMA writes counting identically, and for ignoring an
//!    even-byte-only write to the pixel clock's bit 0; [U-4680]).
//! 2. **Audio register `0x18`.** References return 1 while the audio decoder
//!    runs, whereas the `MCD270` places the audio decoder delay there
//!    ([U-4682]).
//! 3. **DSP host port (`0x22`, `0x24`).** `DSPA` selects `DSP56001` host
//!    interface registers (**official**, \[H1] §10.2.3): 0 `ICR`, 1 `CVR`, 2
//!    `ISR`, 7 `TXL`. Attenuation changes write `ICR = 0x80`, `CVR = 0x93`,
//!    poll `ISR & 0x04` (`TRDY`), write four attenuation bytes (right-to-right,
//!    left-to-right, right-to-left, left-to-left; bit 7 mute, bits 6–0 dB),
//!    then `ICR = 0xE2` (8-bit host-to-DSP DMA).
//! 4. **Interrupts.** Both decoders drive one request sharing `IN4` with the
//!    CDIC; the first requester keeps `IN4` and answers the acknowledge until
//!    it drops. If both decoders ask, the audio vector wins (**reference**,
//!    \[M1] `cdi.cpp:378`, \[F1] `vmpeg.sv`).
//! 5. **Stream data.** Both decoders take an MPEG-1 system stream (`0xC0 | n`
//!    audio, `0xE0 | n` video, `n` in `0..=15`) via DMA channel 1 (high byte
//!    first) or word writes to `0xE040DE`.
//! 6. **Video interrupt.** `VIER`, `VISR` and `ICR` reset to zero. At the
//!    start of vertical blanking, even without a stream, `VISR` latches
//!    `VSYNC` (bit 11). The request follows the enabled flags, so unmasking
//!    a pending event raises it immediately. Only reading `VISR` clears the
//!    flags. Writes to that register have no effect on them. Acknowledge
//!    samples bits 10–3 of `ICR` and leaves the request alone (**reference**,
//!    \[M1]). Here the MCD212's first retrace line supplies that edge. Byte
//!    writes merge the driven lanes and a read of either lane takes the
//!    whole status word (`choice`, [U-4681]).
//! 7. **Timer and audio poll.** From reset, every `8 × (VTIM + 1)` decoder
//!    clocks set bit 8 in both `VISR` and `AIOR`, even when masked. The two
//!    flags clear independently. `VTIM` resets to 55. In \[M1] writing either
//!    `VTIM` or `TRLD` starts a full period at that instant. In \[F1] only
//!    `TRLD` clears the count. We follow \[M1] (single source, [U-4683]).
//!    The audio clock runs independently of timer reloads. Reading `AVRH`
//!    samples bits 31–16 of the 45 kHz count since reset and captures bits
//!    15–0 for subsequent `AVRL` reads (reference \[M1]\[F1]).
//! 8. **Audio register effects.** See [`audio`] for the stream and DSP
//!    inputs. An enabled pending audio event takes priority at each cartridge
//!    acknowledge, even if video asserted first. Reading either byte of
//!    `AIOR` clears all its events, leaving `ADSR` alone. As for video, any
//!    read samples a word and writes affect only driven lanes (`choice`,
//!    [U-4682]). Both timer events precede a bus effect on the same tick
//!    (ADR-0054 §4).
//!
//! ## Known unknowns
//!
//! - [U-4680]: which register opens the decoder DRAM window.
//! - [U-4681]: video decoder command bits, flags and countdown.
//! - [U-4682]: audio register `0x18`, constant reads, status bits 6–7, DSP role.
//! - [U-4683]: decoder delays, buffer limits and 45 kHz clock source.
//! - [U-4684]: speed and wait states of the 1 MiB system RAM.
//!
//! ## References
//!
//! - \[V1] Motorola, *MCD251 MPEG Full Motion Video Decoder*, technical summary
//!   `MCD251TS/D`, 1995. Pins, tables 1–5 (page 2-7), figures 2–4.
//! - \[V2] Motorola, *MCD270 IMPEG Integrated Video and Audio Decoder*,
//!   technical summary `MCD270TS/D`. Interfaces (2-245), tables 1–12
//!   (2-247 to 2-250).
//! - \[H1] Motorola, *DSP56000/DSP56001 User's Manual*, 1990, §10.2.3.
//! - \[D1] ICDIA, Digital Video cartridge page.
//!   <https://icdia.co.uk/accesories/dv.html>
//! - \[C1] cdifan, *cdichips* README, "MPEG chips", commit `c1cf83642114`.
//!   <https://github.com/cdifan/cdichips>
//! - \[M1] MAME, commit `6d6de13e5f38`: `src/mame/philips/cdidvc.cpp:95`
//!   (windows), `:83-89` (poll), `:147` (DMA), `:185-206` (interrupts), `:300` (64 writes);
//!   `src/mame/philips/cdi.cpp:112`, `:378-434` (shared interrupt),
//!   `cdidvc.cpp:219-221` (blanking), `src/devices/video/mcd251.h:85-117`
//!   (vector and bits), `mcd251.cpp:14-16`, `:802-853` (blanking),
//!   `:48` (delays), `:233-244`, `:288-291` (reset), `:968-973` (timer),
//!   `:1022-1034`, `:1078`, `:1106-1121` (timer programming),
//!   `:1097-1104`, `:1249-1252` (interrupt registers), `:1009` on (other registers);
//!   `src/devices/sound/gsc38gg307.cpp:104-148`, `:410-546` (audio registers).
//!   Behaviour read, no code taken.
//! - \[F1] `CDi_MiSTer`, commit `5f4cc9efa645`: `rtl/vmpeg/vmpeg.sv:417`,
//!   `:532-547`, `:864-887`, `:909-923`, `:940-1017`,
//!   `rtl/vmpeg/fma/dsp_registers.sv`, `rtl/vmpeg/fmv/mpeg_video.sv:418`.
//!   Behaviour read; no code taken.
//! - \[F2] The same, `doc/dvc.md`: units of time, timer value, attenuation trace.
//! - \[F3] The same, `doc/scratchpad/Notes.md:115` and `:145`: devices and first writes.
//! - \[F4] The same, `sim2/testroms/vmpegtest.asm:21`.
//!
//! [U-4680]: ../../../docs/unknowns/U-4680-cdi-dvc-address-map.md
//! [U-4681]: ../../../docs/unknowns/U-4681-cdi-dvc-video-decoder.md
//! [U-4682]: ../../../docs/unknowns/U-4682-cdi-dvc-audio-decoder.md
//! [U-4683]: ../../../docs/unknowns/U-4683-cdi-dvc-buffering.md
//! [U-4684]: ../../../docs/unknowns/U-4684-cdi-dvc-ram-use.md

use top_state::{pod_enum, pod_struct};

use crate::{board::ADDRESS_MASK, firmware::CARTRIDGE_ROM_BYTES};

pub mod audio;
use audio::Audio;

/// One 45 kHz clock in CD-i ticks (ADR-0054 §2, quirk 7).
pub const DECODER_CLOCK: u64 = 9_408_000;

/// First external address of the Digital Video Cartridge expansion space.
pub const BASE: u32 = 0x00d0_0000;
/// Last external address of the expansion space.
pub const LAST: u32 = 0x00ef_ffff;

/// 1 MiB of system RAM added by the cartridge (`0xD00000..=0xDFFFFF`).
pub const SYSTEM_RAM_BASE: u32 = 0x00d0_0000;
pub const SYSTEM_RAM_LAST: u32 = 0x00df_ffff;
pub const SYSTEM_RAM_BYTES: usize = 0x0010_0000;

/// Register space (`0xE00000..=0xE3FFFF`), decoded on `A15..A1` (repeated
/// every 64 KiB).
pub const REGISTERS_BASE: u32 = 0x00e0_0000;
pub const REGISTERS_LAST: u32 = 0x00e3_ffff;
pub const REGISTER_WINDOW_MASK: u32 = 0x0000_ffff;

/// Sub-windows inside the 64 KiB register space.
pub const PIXEL_CLOCK_BASE: u16 = 0x1000;
pub const PIXEL_CLOCK_LAST: u16 = 0x1fff;
pub const AUDIO_BASE: u16 = 0x3000;
pub const AUDIO_LAST: u16 = 0x3025;
pub const VIDEO_BASE: u16 = 0x4000;
pub const VIDEO_LAST: u16 = 0x40f5;

/// Byte offsets in the video register window (quirks 6 and 7).
const VIDEO_ENABLE: u16 = 0x60;
const VIDEO_STATUS: u16 = 0x62;
const VIDEO_TIMER: u16 = 0x64;
const TIMER_RELOAD: u16 = 0xae;
const INTERRUPT_CONTROL: u16 = 0xdc;
const TIM: u16 = 1 << 8;
const VSYNC: u16 = 1 << 11;

/// Cartridge ROM window (`0xE40000..=0xE7FFFF`); the 128 KiB image appears
/// twice across the 256 KiB window.
pub const ROM_BASE: u32 = 0x00e4_0000;
pub const ROM_LAST: u32 = 0x00e7_ffff;
pub const ROM_BYTES: usize = 2 * CARTRIDGE_ROM_BYTES;
pub const ROM_MASK: u32 = 0x0001_ffff;

const _: () = assert!(ROM_BYTES == 0x0002_0000);
const _: () = assert!(ROM_BYTES.is_power_of_two());

/// Video decoder DRAM (`0xE80000..=0xEFFFFF`), 512 KiB (official \[V1]).
pub const DECODER_DRAM_BASE: u32 = 0x00e8_0000;
pub const DECODER_DRAM_LAST: u32 = 0x00ef_ffff;
pub const DECODER_DRAM_BYTES: usize = 0x0008_0000;

/// Register writes required before the decoder DRAM window stops raising a
/// bus error (quirk 1, U-4680).
pub const DECODER_DRAM_UNLOCK_WRITES: u8 = 64;

/// Pixel clock selected by `0xE01000..=0xE01FFF` (bit 0).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum PixelClock {
    /// Standard CD-i pixel clock (bit 0 clear).
    #[default]
    Cdi = 0,
    /// 13.5 MHz Video CD / White Book pixel clock (bit 0 set).
    VideoCd = 1,
}

pod_enum!(PixelClock: u8 {
    Cdi = 0,
    VideoCd = 1,
});

/// Target selected by an external address inside `0xD00000..=0xEFFFFF`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    /// Byte `offset` (`0..0x10_0000`) inside the 1 MiB system RAM.
    SystemRam { offset: u32 },
    /// Write-only pixel clock select inside `0xE01000..=0xE01FFF` (mirrored
    /// every 64 KiB); `offset` is `0..0x1000`.
    PixelClock { offset: u16 },
    /// Audio decoder register byte `offset` from `0x3000` (`0..=0x25`).
    AudioRegister { offset: u16 },
    /// Video decoder register byte `offset` from `0x4000` (`0..=0xF5`).
    VideoRegister { offset: u16 },
    /// Any other offset inside the 64 KiB register window.
    OtherRegister { offset: u16 },
    /// Byte `offset` (`0..0x2_0000`) inside the 128 KiB ROM, already wrapped
    /// for its second mirror at `0xE60000..=0xE7FFFF`.
    Rom { offset: u32 },
    /// Byte `offset` (`0..0x8_0000`) inside the 512 KiB video decoder DRAM.
    DecoderDram { offset: u32 },
}

/// Decodes a 24-bit external address into a Digital Video Cartridge target.
/// Returns `None` outside `0xD00000..=0xEFFFFF`.
#[must_use]
pub const fn decode(address: u32) -> Option<Target> {
    let address = address & ADDRESS_MASK;
    match address {
        SYSTEM_RAM_BASE..=SYSTEM_RAM_LAST => Some(Target::SystemRam {
            offset: address - SYSTEM_RAM_BASE,
        }),
        REGISTERS_BASE..=REGISTERS_LAST => {
            let [_, _, high, low] = (address & REGISTER_WINDOW_MASK).to_be_bytes();
            let offset = u16::from_be_bytes([high, low]);
            Some(match offset {
                PIXEL_CLOCK_BASE..=PIXEL_CLOCK_LAST => Target::PixelClock {
                    offset: offset - PIXEL_CLOCK_BASE,
                },
                AUDIO_BASE..=AUDIO_LAST => Target::AudioRegister {
                    offset: offset - AUDIO_BASE,
                },
                VIDEO_BASE..=VIDEO_LAST => Target::VideoRegister {
                    offset: offset - VIDEO_BASE,
                },
                _ => Target::OtherRegister { offset },
            })
        }
        ROM_BASE..=ROM_LAST => Some(Target::Rom {
            offset: (address - ROM_BASE) & ROM_MASK,
        }),
        DECODER_DRAM_BASE..=DECODER_DRAM_LAST => Some(Target::DecoderDram {
            offset: address - DECODER_DRAM_BASE,
        }),
        _ => None,
    }
}

/// Interleaves the even-byte (`CartridgeHigh`) and odd-byte (`CartridgeLow`)
/// 64 KiB ROM images into one 128 KiB big-endian CPU-order cartridge ROM.
pub fn interleave_rom(
    high: &[u8; CARTRIDGE_ROM_BYTES],
    low: &[u8; CARTRIDGE_ROM_BYTES],
    out: &mut [u8; ROM_BYTES],
) {
    for ((pair, &hi), &lo) in out.chunks_exact_mut(2).zip(high).zip(low) {
        pair[0] = hi;
        pair[1] = lo;
    }
}

/// Saved scalar state of the Digital Video Cartridge part (ADR-0054 path
/// `[6, 1, 0, 0]`, chunk `CIDV`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    /// Whether the cartridge is fitted in the expansion slot.
    pub installed: bool,
    /// Selected pixel clock (`0xE01000..=0xE01FFF` bit 0).
    pub pixel_clock: PixelClock,
    /// Number of register writes in `0xE00000..=0xE3FFFF`, saturating at
    /// [`DECODER_DRAM_UNLOCK_WRITES`] (quirk 1, U-4680).
    pub register_writes: u8,
    /// MCD251 interrupt enable mask (`VIER`).
    pub video_enable: u16,
    /// Latched events, including those masked by `VIER` (`VISR`).
    pub video_status: u16,
    /// Video interrupt control word (`ICR`).
    pub interrupt_control: u16,
    /// Audio decoder and DSP host port.
    pub audio: Audio,
    /// Video timer reload value (`VTIM`).
    pub video_timer: u16,
    /// Board tick of the last cartridge reset.
    pub clock_origin: u64,
    /// Board tick of the most recent timer start or expiry.
    pub timer_start: u64,
}

pod_struct!(State {
    1 => installed: bool,
    2 => pixel_clock: PixelClock,
    3 => register_writes: u8,
    4 => video_enable: u16,
    5 => video_status: u16,
    6 => interrupt_control: u16,
    7 => audio: Audio,
    8 => video_timer: u16,
    9 => clock_origin: u64,
    10 => timer_start: u64,
});

impl Default for State {
    fn default() -> Self {
        Self::ABSENT
    }
}

impl State {
    /// No cartridge fitted in the expansion slot.
    pub const ABSENT: Self = Self {
        installed: false,
        pixel_clock: PixelClock::Cdi,
        register_writes: 0,
        video_enable: 0,
        video_status: 0,
        interrupt_control: 0,
        audio: Audio::RESET,
        video_timer: 55,
        clock_origin: 0,
        timer_start: 0,
    };

    /// A fitted cartridge right after power on or hardware reset.
    pub const RESET: Self = Self {
        installed: true,
        ..Self::ABSENT
    };

    /// Resets the cartridge registers while keeping its presence unchanged.
    pub fn reset(&mut self, at: u64) {
        if self.installed {
            *self = Self {
                clock_origin: at,
                timer_start: at,
                ..Self::RESET
            };
        }
    }

    fn period(&self) -> u64 {
        (u64::from(self.video_timer) + 1) * 8 * DECODER_CLOCK
    }

    /// Next common TIM/POLL edge. The longest period exceeds the grid's
    /// one-second safety margin, so an unreachable deadline saturates.
    #[must_use]
    pub fn next_timer(&self) -> u64 {
        if self.installed {
            self.timer_start.saturating_add(self.period())
        } else {
            u64::MAX
        }
    }

    /// Expire the video timer and poll the audio decoder (quirk 7).
    pub fn timer_elapsed(&mut self, at: u64) {
        if self.installed && self.next_timer() == at {
            self.timer_start = at;
            self.video_status |= TIM;
            self.audio.poll();
        }
    }

    /// Whether the 512 KiB video decoder DRAM window (`0xE80000..=0xEFFFFF`)
    /// answers instead of raising a bus error (quirk 1, U-4680).
    #[must_use]
    pub const fn decoder_dram_unlocked(&self) -> bool {
        self.installed && self.register_writes >= DECODER_DRAM_UNLOCK_WRITES
    }

    /// First line of vertical retrace, even with no stream (quirk 6).
    pub fn vertical_blank(&mut self) {
        if self.installed {
            self.video_status |= VSYNC;
        }
    }

    /// Cartridge request before arbitration with the CDIC.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.installed && (self.audio.interrupt() || self.video_enable & self.video_status != 0)
    }

    /// Vector presented during an acknowledge while the cartridge owns IN4.
    #[must_use]
    pub const fn vector(&self) -> u8 {
        if self.audio.interrupt() {
            self.audio.vector()
        } else {
            (self.interrupt_control >> 3).to_be_bytes()[1]
        }
    }

    /// Reads the selected word, taking all pending flags on a status read.
    /// An undriven register returns `None`.
    pub fn read_register(&mut self, target: Target, at: u64) -> Option<u16> {
        if !self.installed {
            return None;
        }
        match target {
            Target::AudioRegister { offset } => {
                let clocks = at.saturating_sub(self.clock_origin) / DECODER_CLOCK;
                Some(self.audio.read(offset & !1, clocks))
            }
            Target::VideoRegister { offset } => match offset & !1 {
                VIDEO_ENABLE => Some(self.video_enable),
                VIDEO_STATUS => Some(core::mem::take(&mut self.video_status)),
                VIDEO_TIMER => Some(self.video_timer),
                INTERRUPT_CONTROL => Some(self.interrupt_control),
                _ => None,
            },
            _ => None,
        }
    }

    /// Applies a register write inside `0xE00000..=0xE3FFFF`. `lanes` is
    /// `0xFFFF` for a word write, `0xFF00` for an even byte, `0x00FF` for an
    /// odd byte.
    pub fn write_register(&mut self, target: Target, value: u16, lanes: u16, at: u64) {
        if !self.installed {
            return;
        }
        match target {
            Target::PixelClock { .. } => {
                if lanes & 0x00ff != 0 {
                    self.pixel_clock = if value & 1 != 0 {
                        PixelClock::VideoCd
                    } else {
                        PixelClock::Cdi
                    };
                }
            }
            Target::VideoRegister { offset } => {
                let merge = |old: u16| (old & !lanes) | (value & lanes);
                match offset & !1 {
                    VIDEO_ENABLE => self.video_enable = merge(self.video_enable),
                    VIDEO_TIMER => {
                        self.video_timer = merge(self.video_timer);
                        self.timer_start = at;
                    }
                    TIMER_RELOAD => self.timer_start = at,
                    INTERRUPT_CONTROL => self.interrupt_control = merge(self.interrupt_control),
                    _ => {}
                }
            }
            Target::AudioRegister { offset } => {
                self.audio.write(offset & !1, value, lanes);
            }
            Target::OtherRegister { .. } => {}
            Target::SystemRam { .. } | Target::Rom { .. } | Target::DecoderDram { .. } => return,
        }
        if self.register_writes < DECODER_DRAM_UNLOCK_WRITES {
            self.register_writes += 1;
        }
    }

    /// Whether these scalars can be reached by a valid machine state.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if !self.installed {
            return *self == Self::ABSENT;
        }
        let Some(elapsed) = self.timer_start.checked_sub(self.clock_origin) else {
            return false;
        };
        let reprogrammed =
            self.video_timer != Self::RESET.video_timer || elapsed % self.period() != 0;
        let changed = u8::from(self.pixel_clock == PixelClock::VideoCd)
            + u8::from(self.video_enable != 0)
            + u8::from(self.interrupt_control != 0)
            + u8::from(reprogrammed)
            + self.audio.minimum_writes();
        changed <= self.register_writes
            && self.register_writes <= DECODER_DRAM_UNLOCK_WRITES
            && self.video_status & !(VSYNC | TIM) == 0
            && self.audio.valid()
    }

    /// At an exclusive cut, the current period has started and its end
    /// has yet to run. Reset can also start a period at the cut itself.
    #[must_use]
    pub fn valid_at(&self, cut: u64) -> bool {
        (self.timer_start < cut || self.clock_origin == cut && self.timer_start == cut)
            && cut <= self.next_timer()
    }
}
