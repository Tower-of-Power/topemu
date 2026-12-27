// SPDX-License-Identifier: MPL-2.0
//! # CDIC, the CD-i disc interface chip (IMS66490)
//!
//! ## Used in
//!
//! Philips CD-i players with the first board generations (Mono-I among
//! them), between the drive and the processor. Wired by
//! `top-machine-cdi`.
//!
//! ## Overview
//!
//! The chip takes sectors from the drive, selects them by file and channel,
//! places data sectors in two buffers for the processor, decodes ADPCM
//! from two more and sends CD-DA samples straight to the sound path.
//! No datasheet or technical summary is public.
//! The address map comes from a write-up made by studying the players' disc
//! drivers \[1]; what the registers do comes from one reference model
//! \[2]\[3], which this crate takes as its contract. Confidence of every
//! statement without its own mark: **single source, low**.
//!
//! The crate works on bytes. The machine moves the disc image, calls
//! [`Cdic::tick`] 75 times a second, passes the requested sector to
//! [`Cdic::deliver`], and services DMA requests one operand at a time. When an
//! [`AudioSector`] starts to play, [`Cdic::decode`] returns its samples; the
//! attenuator, de-emphasis and rate conversion come after the chip.
//!
//! ## Register map
//!
//! Offsets from the chip base. The chip is 16 bits wide and has no lowest
//! address line: every address is even. Names and offsets \[1], reset
//! values \[3].
//!
//! | Offset | Name | Reset | Contents |
//! |---|---|---|---|
//! | `0x0000–0x09FF` | data buffer 0 | — | 2560 bytes |
//! | `0x0A00–0x13FF` | data buffer 1 | — | 2560 bytes |
//! | `0x1400–0x27FF` | — | — | not described, plain memory here |
//! | `0x2800–0x31FF` | ADPCM buffer 0 | — | 2560 bytes |
//! | `0x3200–0x3BFF` | ADPCM buffer 1 | — | 2560 bytes |
//! | `0x3C00` | CMD | `0000` | command code, see below |
//! | `0x3C02` | TIME | `00000000` | BCD minute, second, frame, unused byte |
//! | `0x3C06` | FILE | `0000` | file number in the upper byte |
//! | `0x3C08` | CHAN | `FFFFFFFF` | bit *n* selects channel *n* |
//! | `0x3C0C` | ACHAN | `FFFF` | bit *n* sends channel *n* to the decoder |
//! | `0x3C80` | DSEL | — | not described, plain memory here |
//! | `0x3FF4` | ABUF | `0000` | bit 15: an audio buffer was started |
//! | `0x3FF6` | XBUF | `0000` | bit 15: a sector arrived |
//! | `0x3FF8` | DMACTL | — | write requests DMA at chip address bits 13–1, reads zero |
//! | `0x3FFA` | AUDCTL | `0000` | bit 13 play, bit 11 playing, bit 0 finished |
//! | `0x3FFC` | IVEC | `000F` | low byte supplies the acknowledge vector, ordinary reads return zero |
//! | `0x3FFE` | DBUF | `0000` | bit 15 run command, bit 14 reading, bits 2 and 0 last buffer |
//!
//! Command codes \[3]:
//!
//! | Code | Name | Effect here |
//! |---|---|---|
//! | `23`, `24` | reset mode 1, reset mode 2 | start an unfiltered read only if idle. End after storage while either code is in CMD |
//! | `27` | read contents | lead-in frames; the contents are in the Q channel |
//! | `28` | play CD-DA | audio frames |
//! | `29` | read mode 1 | every sector |
//! | `2A` | read mode 2 | sectors selected by file and channel |
//! | `2B` | stop | cancel the active read or seek immediately |
//! | `2C` | seek | as `29`, including subsequent sectors |
//! | `2E` | update | keep the read running with the buffer selection in quirk 6 |
//!
//! ## Behaviour and quirks
//!
//! 1. **Access width.** Writes are word or long-word aligned; byte reads
//!    are possible. The drivers use word access except for TIME and CHAN.
//!    Write-up \[1]. The model merges byte lanes on a write.
//! 2. **Register area is partly memory.** A low-level test is reported to
//!    find chip memory from `0x0000` to `0x3C7F`. Write-up \[1]. Offsets
//!    with no name keep the word written to them; the reference returns 0
//!    for those above `0x3C00`.
//! 3. **Running a command.** A write to DBUF with bit 15 set runs the code
//!    in CMD and the bit falls at once. STOP leaves the pending sector
//!    interrupt alone. After command processing, a DBUF write with bit 14
//!    clear stops the drive and drops that interrupt, even if the same
//!    write just started a read. Neither action clears ABUF. Single source
//!    \[3].
//! 4. **Start position.** TIME is the absolute disc time. When bit 7 of the
//!    frame byte is set the frame counts as 0. A new read or seek captures
//!    TIME and skips the next six 75 Hz edges. The **seventh** edge requests
//!    that frame, then each edge requests another. The clock runs from chip
//!    reset, so the first delay depends on command phase, not seek distance.
//!    Another read or seek starts the wait over. UPDATE and the two reset
//!    commands during a read leave it alone. STOP cancels it. This is the
//!    reference contract \[3] (single source), with a compatibility delay
//!    chosen by the reference author. Physical timing is unknown ([U-4643]).
//! 5. **Sector selection.** During a Mode 2 read, a sector with mode byte 2
//!    must match FILE (file number shifted left eight bits). End of file,
//!    trigger or end of record then bypass CHAN. Otherwise the sector needs
//!    a data, audio or video bit and a selected channel. A rejection advances
//!    the frame alone. An accepted end of file stops the read. The chip
//!    samples the masks at delivery and uses the second subheader for all
//!    decisions ([U-4696]). A channel beyond a mask's width has no bit here
//!    (choice for reserved numbers). Single source \[3].
//! 6. **Direct audio and buffer selection.** Form 2 audio with its ACHAN
//!    bit set has two independent effects \[3] (single source, [U-4640]).
//!    The active Mode 2 read plays the accepted Mode 2 sector. Separately,
//!    the live CMD word selects the memory destination for a Mode 2 sector.
//!    With CMD = `002A`, the header and first subheader stay in the data
//!    buffer, and the second subheader through the Q words go `0x2800` bytes
//!    higher. The memory decision looks at the subheader bytes of a Mode 2
//!    sector even during another read mode; non-Mode-2 sectors (such as
//!    Mode 1) carry no subheader and stay intact in the data buffer
//!    ([U-4649]). With any other CMD the entire sector stays together. Thus
//!    writing UPDATE during playback can clear DBUF bit 2 on the next sector
//!    while the decoder still plays its samples.
//! 7. **Buffer contents.** The 12 sync bytes are not stored. Bytes 12–2351
//!    come first, then the 12 bytes of the Q channel, one per word in the
//!    low half. For CD-DA with pack data, the 96 pack bytes replace the
//!    first 96 words of the payload bank, one per word, six bits each.
//!    This follows DBUF bits 2 and 0 even if a pending Mode 2 command
//!    split the sector (quirk 6). Single source \[3].
//! 8. **Buffer switch.** The buffer number in DBUF bit 0 flips before each
//!    stored sector; bit 2 says the audio went to the ADPCM buffer. Bit 14
//!    is set again by every stored sector.
//! 9. **Audio map.** Setting AUDCTL bit 13 arms the next 75 Hz edge. A new
//!    map starts at the address in bits 13, 12, 11 and 9. Each fetch reads
//!    the coding byte at offset 11 and the sound groups at offset 12 from
//!    chip RAM, then alternates banks (`2800` and `3200` for the usual
//!    pair). The processor may refill the other bank during playback.
//!    A coding byte of `FF` ends the map and sets AUDCTL bit 0. Clearing
//!    bit 13 stops further fetches but keeps the next address for a resume.
//!    Reasserting play while running leaves the sequence alone. Single
//!    source \[2]\[3].
//! 10. **Audio pace.** One stored audio sector lasts a whole number of
//!     sector periods, [`sector_periods`]: 2 for level A stereo, doubled for
//!     4-bit samples, for the low rate and for mono.
//! 11. **AUDCTL status.** Reading clears bit 0. Bit 11 reads as 1 while a
//!     map plays. A write with bit 13 clear and bit 11 set asks for status:
//!     bit 0 is set if nothing is playing.
//! 12. **Interrupt.** A map turnover sets ABUF bit 15, including the turn
//!     onto the end marker. A stored sector sets XBUF bit 15. Either flag
//!     holds the line. A word or byte read clears only the addressed flag,
//!     after sampling the word. Interrupt acknowledge takes the current
//!     low byte of IVEC without consuming either flag. An ordinary IVEC
//!     read returns zero \[3] (single source). Here a software write to
//!     either flag also drives the line immediately (choice, [U-4641]).
//! 13. **DMA.** A DMACTL write supplies an even address in chip RAM. The
//!     processor's first DMA channel supplies the direction, count and
//!     memory address \[3] (single source). The device side accesses RAM
//!     even under the register window, so passing ABUF or XBUF does not
//!     service an interrupt. The machine holds the request and wraps the
//!     byte address at 16 KiB (choice, [U-4642]). The reference moves
//!     words in one block and gives no handshake or stall timing.
//! 14. **Decoder.** The arithmetic is that of `top-xa-adpcm`, with ranges
//!     13–15 treated as 12. A map start or resume clears both predictors
//!     and de-emphasis histories. Successive sectors share predictors,
//!     even across a switch from a map to direct sound. Single source \[3].
//! 15. **Completion samples CMD again.** The active read determines the
//!     filter, sound and subcode. After a sector is stored, either reset
//!     code in the live CMD word ends that read, even without a new DBUF
//!     strobe. A rejected sector does not count. Replacing a reset code
//!     with UPDATE before delivery lets its unfiltered read continue.
//!     The last buffer and XBUF interrupt remain available. Single source
//!     \[3], low confidence ([U-4640]).
//! 16. **Routing.** Both sources use the second coding byte. Bit 7 is
//!     reserved \[4] and ignored by the decoder \[2]\[3]. The byte in RAM
//!     stays intact. The sector timer also counts 16-bit and 44.1 kHz
//!     formats \[3]. They produce no ADPCM here (choice, [U-4645]).
//!     A selected direct sector takes the decoder and discards the map
//!     cursor even if its coding cannot play. Other sectors leave the map
//!     alone. At a shared edge the map is decoded before disc delivery
//!     can overwrite its RAM. The direct sector then supplies the samples
//!     (ordering inferred from \[3], [U-4645]).
//! 17. **CD-DA.** At 75 frames/s \[1], 16-bit two's-complement stereo at
//!     44,100 Hz \[4]\[5] (official) gives 588 left/right pairs per frame.
//!     PLAY feeds the entire main channel to the audio path, including
//!     the first three pairs missing from RAM. Pack writes cannot change
//!     the sound. Each delivery cancels the map and reloads the AUDCTL
//!     status timer with **two** periods. This counter does not pace the
//!     samples. STOP prevents further deliveries and lets the last frame
//!     finish (single source \[3], [U-4646]).
//! 18. **Q delivery.** On the same edge, the payload bank receives Q in
//!     twelve words at byte offsets 2340–2363 (quirk 7). The order is
//!     CONTROL/ADR, nine content bytes and the two check bytes \[6].
//!     The bank switch and XBUF interrupt cover both main channel and Q.
//!     There is no separate Q interrupt or ABUF request for CD-DA. An
//!     unread XBUF stays set across further switches. Rejected Mode 2
//!     frames update neither bank nor flag (single source \[3], [U-4646]).
//! 19. **Error paths, mode mismatches and lid open.** No undocumented error
//!     bit is invented in `DBUF`, `XBUF` or `DSEL` (`choice`, [U-4649],
//!     [U-4678], [U-4685]). When the drive reports an unreadable/missing
//!     sector or a lid-open / disc-absent condition via [`Cdic::abort_read`],
//!     an active drive command stops and `DBUF` bit 14 clears without
//!     flipping `DBUF` bit 0, writing chip RAM, raising `XBUF`, or disturbing
//!     pending `XBUF`/`ABUF` flags or an independent memory sound map. When
//!     the drive is already idle (for example after a reset-mode completion,
//!     quirk 15), `DBUF` bit 14 is left alone. On [`SectorError::NoDisc`], a
//!     disc-sourced audio timer (`!map_playing && audio_periods != 0`) also
//!     clears immediately so `AUDCTL` reports finished; on
//!     [`SectorError::Unreadable`], the timer finishes its normal countdown
//!     (preserving quirk 17's busy window at end of disc). Unsynced audio
//!     frames delivered during a data command via [`Cdic::deliver_unsynced`]
//!     land in the data buffer without Mode 2 subheader interpretation or
//!     `ADPCM_BUFFER` splitting.
//!
//! ## Known unknowns
//!
//! - [U-4640]: second source for the register bits and commands; DSEL, the
//!   unused bits, seek time, commands with no effect here.
//! - [U-4641]: second source for the interrupt causes.
//! - [U-4642]: DMA handshake and processor stall.
//! - [U-4643]: actual seek and spin-up times and the phase after reset.
//! - [U-4645]: decoder handover and nonstandard audio coding on hardware.
//! - [U-4646]: phase of Q, CD-DA samples and decoder status on hardware.
//! - [U-4649]: CDIC error reporting on unreadable sectors, mode mismatches
//!   and lid-open transitions.
//! - [U-4678]: reads outside the program area and cross-mode frames.
//! - [U-4685]: tray-open notifications and active read abort on hardware.
//! - [U-4696]: which subheader copy wins on damaged media.
//!
//! ## References
//!
//! - \[1] cdifan, *cdichips*, `ims66490cdic.md:37-65`, `:73-91`.
//!   <https://github.com/cdifan/cdichips/blob/c1cf836421146bc20b2972d8ee7f608da39030a0/ims66490cdic.md>
//! - \[2] MAME, `src/mame/philips/cdicdic.h:55-190` at commit
//!   `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`. Behaviour read; no code
//!   taken.
//! - \[3] MAME, `src/mame/philips/cdicdic.cpp`, same commit: audio pace
//!   498–571 and 717–761, selection 627–678, storage 1016–1051, registers
//!   1053–1268, commands 1274–1360, reset 1431–1476.
//!   In particular, `cdicdic.cpp:680-706` (sector edges), `:819-837`
//!   (playback), `:1018-1051` (buffer split, packs and completion),
//!   `:1131-1168` (live CMD and masks), `:1240-1256` (DBUF), `:1274-1328`
//!   (command effects), `:1464-1465` (timer phase). For interrupts and
//!   DMA, `cdicdic.cpp:530-568`, `:1045-1047`, `:1087-1122`, `:1170-1202`,
//!   `:1235-1238`, `:1449`, `:1491-1494`.
//!   For sound maps and direct audio, `cdicdic.h:85-104`, `:122-140`,
//!   `cdicdic.cpp:319-349`, `:369-428`, `:496-560`, `:708-761`, `:819-836`,
//!   `:1105-1112`, `:1204-1232`, `:1464-1465`.
//!   For CD-DA and Q, `cdicdic.cpp:351-367`, `:496-513`, `:838-862`,
//!   `:975-1013`, `:1032-1051`, `:1204-1219`, `:1305-1317`.
//! - \[4] Philips, *CD-i Full Functional Specification* (Green Book),
//!   chapter IV figure IV.2, §§3.2.4 and 5.2.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>
//! - \[5] Green Book, chapter II §§2.1 and 2.5.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap2>
//! - \[6] ECMA-130, clause 22, Q channel format.
//!
//! [U-4640]: ../../../docs/unknowns/U-4640-cdi-cdic-register-bits.md
//! [U-4641]: ../../../docs/unknowns/U-4641-cdi-cdic-interrupt.md
//! [U-4642]: ../../../docs/unknowns/U-4642-cdi-cdic-dma-and-stall.md
//! [U-4643]: ../../../docs/unknowns/U-4643-cdi-cdic-seek-timing.md
//! [U-4645]: ../../../docs/unknowns/U-4645-cdi-cdic-audio-handover.md
//! [U-4646]: ../../../docs/unknowns/U-4646-cdi-cdic-cdda-and-q.md
//! [U-4649]: ../../../docs/unknowns/U-4649-cdi-cdic-error-paths.md
//! [U-4678]: ../../../docs/unknowns/U-4678-cdi-cdic-outside-the-program.md
//! [U-4685]: ../../../docs/unknowns/U-4685-cdi-change-of-disc.md
//! [U-4696]: ../../../docs/unknowns/U-4696-cdi-subheader-copies.md

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, ordered_blocks, pod_struct};
use top_xa_adpcm::{
    Coding, GROUP_BYTES, Predictor, ReservedRange, SAMPLES_PER_UNIT, SOUND_GROUPS, decode_unit,
};

/// Implemented byte address bits in chip RAM, including the DMA cursor.
pub const ADDRESS_MASK: u16 = 0x3fff;
const WORD_MASK: u16 = ADDRESS_MASK & !1;
/// Bytes of the chip's address range.
pub const SIZE: usize = ADDRESS_MASK as usize + 1;

/// Bytes of one data or ADPCM buffer.
pub const BUFFER_BYTES: usize = 0x0a00;

/// Buffer offsets.
pub const DATA_BUFFER_0: u16 = 0x0000;
pub const DATA_BUFFER_1: u16 = 0x0a00;
pub const ADPCM_BUFFER_0: u16 = 0x2800;
pub const ADPCM_BUFFER_1: u16 = 0x3200;

/// First offset of the register area.
pub const REGISTER_AREA: u16 = 0x3c00;

/// A named register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Command,
    /// Upper and lower word of the disc time. The processor is big-endian,
    /// so the upper word of a long-word access is at the lower address.
    TimeHigh,
    TimeLow,
    File,
    /// Upper and lower word of the channel mask.
    ChannelHigh,
    ChannelLow,
    AudioChannel,
    DataSelect,
    AudioBuffer,
    ExtraBuffer,
    DmaControl,
    AudioControl,
    InterruptVector,
    DataBuffer,
}

/// What an offset inside the chip addresses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// Data buffer 0 or 1.
    DataBuffer(u8),
    /// ADPCM buffer 0 or 1.
    AdpcmBuffer(u8),
    Register(Register),
    /// Inside the chip's range with no description in the write-up.
    Undescribed,
}

/// Decodes an offset from the chip base. The lowest bit is ignored and the
/// offset wraps at the chip's range.
#[must_use]
pub const fn decode(offset: u16) -> Region {
    let offset = offset & WORD_MASK;
    match offset {
        0x0000..=0x09ff => Region::DataBuffer(0),
        0x0a00..=0x13ff => Region::DataBuffer(1),
        0x2800..=0x31ff => Region::AdpcmBuffer(0),
        0x3200..=0x3bff => Region::AdpcmBuffer(1),
        0x3c00 => Region::Register(Register::Command),
        0x3c02 => Region::Register(Register::TimeHigh),
        0x3c04 => Region::Register(Register::TimeLow),
        0x3c06 => Region::Register(Register::File),
        0x3c08 => Region::Register(Register::ChannelHigh),
        0x3c0a => Region::Register(Register::ChannelLow),
        0x3c0c => Region::Register(Register::AudioChannel),
        0x3c80 => Region::Register(Register::DataSelect),
        0x3ff4 => Region::Register(Register::AudioBuffer),
        0x3ff6 => Region::Register(Register::ExtraBuffer),
        0x3ff8 => Region::Register(Register::DmaControl),
        0x3ffa => Region::Register(Register::AudioControl),
        0x3ffc => Region::Register(Register::InterruptVector),
        0x3ffe => Region::Register(Register::DataBuffer),
        _ => Region::Undescribed,
    }
}

/// Bytes of one raw sector.
pub const SECTOR_BYTES: usize = 2352;
/// Stereo pairs on the 44.1 kHz output per 75 Hz frame (quirk 17).
pub const CDDA_FRAMES: usize = SECTOR_BYTES / 4;
/// Sync bytes at the start of a sector, not stored (quirk 7).
const SYNC_BYTES: usize = 12;
/// Byte offset of the first Q word in the payload bank (quirk 18).
const BUFFER_Q: usize = SECTOR_BYTES - SYNC_BYTES;
/// Offsets inside a sector: mode byte and the second subheader.
const MODE: usize = 15;
const SUBHEADER: usize = 20;
/// Offsets inside a buffer: coding byte of the second subheader, sound data.
const BUFFER_CODING: u16 = 11;
const BUFFER_SOUND: u16 = 12;

/// Submode bits.
const END_OF_FILE: u8 = 0x80;
const FORM_2: u8 = 0x20;
const TRIGGER: u8 = 0x10;
const DATA: u8 = 0x08;
const AUDIO: u8 = 0x04;
const VIDEO: u8 = 0x02;
const END_OF_RECORD: u8 = 0x01;

/// Bit 15 of ABUF, XBUF and DBUF.
pub const FLAG: u16 = 0x8000;
/// DBUF: the drive is reading.
pub const DBUF_READING: u16 = 0x4000;
/// DBUF: the audio of the last sector went to the ADPCM buffer.
pub const DBUF_AUDIO: u16 = 0x0004;
/// DBUF: number of the buffer filled last.
pub const DBUF_BUFFER: u16 = 0x0001;
/// AUDCTL: play the audio map.
pub const AUDCTL_PLAY: u16 = 0x2000;
/// AUDCTL: a map is playing; on a write, ask for status.
pub const AUDCTL_PLAYING: u16 = 0x0800;
/// AUDCTL: playing has finished.
pub const AUDCTL_FINISHED: u16 = 0x0001;

/// Address bits a map start takes from AUDCTL, and the bits that differ
/// between the two ADPCM buffers.
const MAP_ADDRESS: u16 = 0x3a00;
const MAP_SWITCH: u16 = ADPCM_BUFFER_0 ^ ADPCM_BUFFER_1;
/// No map buffer is due.
const NO_MAP: u16 = 0xffff;
/// Coding byte that ends a map.
const MAP_END: u8 = 0xff;

/// Sector clock edges skipped before the first request (quirk 4).
pub const SEEK_PERIODS: u8 = 6;
/// AUDCTL stays busy longer than the samples last (quirk 17).
const CDDA_BUSY_PERIODS: u8 = 2;
/// Longest value of [`sector_periods`].
const MAX_PERIODS: u8 = 16;

/// Most sample frames one audio sector holds: 4-bit mono.
pub const MAX_FRAMES: usize = SOUND_GROUPS * 8 * SAMPLES_PER_UNIT;

/// Command codes.
pub mod command {
    pub const RESET_MODE_1: u8 = 0x23;
    pub const RESET_MODE_2: u8 = 0x24;
    pub const READ_CONTENTS: u8 = 0x27;
    pub const PLAY_CDDA: u8 = 0x28;
    pub const READ_MODE_1: u8 = 0x29;
    pub const READ_MODE_2: u8 = 0x2a;
    pub const STOP: u8 = 0x2b;
    pub const SEEK: u8 = 0x2c;
    pub const UPDATE: u8 = 0x2e;
}

/// What the drive has to supply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadKind {
    /// Lead-in frames, whose Q channel carries the table of contents.
    Contents,
    Cdda,
    Mode1,
    Mode2,
}

/// Kind of read a command starts. `None` for the other codes.
#[must_use]
pub const fn read_kind(code: u8) -> Option<ReadKind> {
    match code {
        command::READ_CONTENTS => Some(ReadKind::Contents),
        command::PLAY_CDDA => Some(ReadKind::Cdda),
        command::RESET_MODE_1 | command::RESET_MODE_2 | command::READ_MODE_1 | command::SEEK => {
            Some(ReadKind::Mode1)
        }
        command::READ_MODE_2 => Some(ReadKind::Mode2),
        _ => None,
    }
}

/// A sector the chip wants now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SectorRequest {
    pub kind: ReadKind,
    /// Absolute disc time in frames. Program time 00:00 is frame 150.
    pub frame: u32,
}

/// A sector from the drive.
#[derive(Clone, Copy, Debug)]
pub struct Sector<'a> {
    /// All 2352 bytes, descrambled.
    pub raw: &'a [u8; SECTOR_BYTES],
    /// The Q channel, checksum included.
    pub q: &'a [u8; 12],
    /// The other six subcode channels of a CD-DA frame, if the image has
    /// them.
    pub packs: Option<&'a [u8; 96]>,
}

impl Sector<'_> {
    /// CD-DA bypasses the RAM window and the ADPCM decoder. The drive
    /// presents the high byte of each word first (quirk 17).
    #[must_use]
    pub fn cdda_samples(&self) -> [[i16; 2]; CDDA_FRAMES] {
        core::array::from_fn(|pair| {
            let at = pair * 4;
            [
                i16::from_be_bytes([self.raw[at], self.raw[at + 1]]),
                i16::from_be_bytes([self.raw[at + 2], self.raw[at + 3]]),
            ]
        })
    }

    /// CONTROL bit 0 requests de-emphasis only on an audio track.
    #[must_use]
    pub const fn cdda_emphasis(&self) -> bool {
        const DATA_TRACK: u8 = 0x40;
        const EMPHASIS: u8 = 0x10;
        self.q[0] & (DATA_TRACK | EMPHASIS) == EMPHASIS
    }
}

/// An ADPCM sector in chip memory that starts to play.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioSector {
    /// Chip address of the first sound group; the 18 groups follow.
    pub address: u16,
    /// Format shared by the decoder and the board's output stage.
    pub coding: Coding,
    /// The board starts de-emphasis from silence for this buffer (quirk 14).
    pub first_in_map: bool,
}

/// What a delivered sector plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Playback {
    /// Nothing starts; audio that is playing goes on.
    None,
    /// The sector's own 2352 bytes are samples.
    Cdda,
    Adpcm(AudioSector),
}

/// Reason a requested sector could not be delivered by the drive (quirk 19).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorError {
    /// The tray is open or no disc is loaded.
    NoDisc,
    /// The requested frame is missing (past lead-out or in an unrecorded gap)
    /// or failed data-sector sync or Form 1 error correction.
    Unreadable,
}

/// Result of one sector period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tick {
    /// A map buffer that starts to play.
    pub audio: Option<AudioSector>,
    /// The sector to pass to [`Cdic::deliver`] in this period.
    pub request: Option<SectorRequest>,
}

/// Sector timer duration (quirks 10 and 16). Some timed formats are
/// outside the ADPCM decoder's range.
#[must_use]
pub const fn sector_periods(coding: u8) -> u8 {
    let width = match (coding >> 4) & 3 {
        0 => 2,
        1 | 2 => 1,
        _ => return 0,
    };
    let rate = match (coding >> 2) & 3 {
        0 | 3 => 1,
        1 => 2,
        _ => return 0,
    };
    let channels = match coding & 3 {
        0 => 2,
        1 => 1,
        _ => return 0,
    };
    2 * width * rate * channels
}

const fn from_bcd(value: u8) -> u32 {
    (value >> 4) as u32 * 10 + (value & 0xf) as u32
}

/// Frame number of a TIME value (quirk 4).
#[must_use]
pub const fn frame_of_time(time: u32) -> u32 {
    let [minutes, seconds, frames, _] = time.to_be_bytes();
    let frames = if frames & 0x80 == 0 {
        from_bcd(frames)
    } else {
        0
    };
    (from_bcd(minutes) * 60 + from_bcd(seconds)) * 75 + frames
}

const MEMORY: MemId = MemId {
    path: *b"CDIC",
    key: 1,
};

/// Registers and sequencer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    command: u16,
    time: u32,
    file: u16,
    channels: u32,
    audio_channels: u16,
    audio_buffer: u16,
    extra_buffer: u16,
    audio_control: u16,
    vector: u16,
    data_buffer: u16,
    /// Command the drive is executing, 0 when idle.
    reading: u8,
    seek_periods: u8,
    frame: u32,
    /// Periods left of the sector that is playing.
    audio_periods: u8,
    /// The last map buffer occupied the sector timer.
    map_started: bool,
    map_playing: bool,
    map_address: u16,
    /// Left and right; mono uses the first.
    predictors: [Predictor; 2],
}

pod_struct!(State {
    1 => command: u16,
    2 => time: u32,
    3 => file: u16,
    4 => channels: u32,
    5 => audio_channels: u16,
    6 => audio_buffer: u16,
    7 => extra_buffer: u16,
    8 => audio_control: u16,
    9 => vector: u16,
    10 => data_buffer: u16,
    11 => reading: u8,
    12 => seek_periods: u8,
    13 => frame: u32,
    14 => audio_periods: u8,
    15 => map_started: bool,
    16 => map_playing: bool,
    17 => map_address: u16,
    18 => predictors: [Predictor; 2],
});

impl Default for State {
    fn default() -> Self {
        Self::RESET
    }
}

impl State {
    pub const RESET: Self = Self {
        command: 0,
        time: 0,
        file: 0,
        channels: u32::MAX,
        audio_channels: u16::MAX,
        audio_buffer: 0,
        extra_buffer: 0,
        audio_control: 0,
        vector: 0x000f,
        data_buffer: 0,
        reading: 0,
        seek_periods: 0,
        frame: 0,
        audio_periods: 0,
        map_started: false,
        map_playing: false,
        map_address: NO_MAP,
        predictors: [Predictor::RESET; 2],
    };

    /// Level of the interrupt output in a saved state (quirk 12).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        (self.audio_buffer | self.extra_buffer) & FLAG != 0
    }

    fn stop_drive(&mut self) {
        self.reading = 0;
        self.seek_periods = 0;
        self.frame = 0;
    }

    /// Sampled both at the command strobe and at sector completion (quirk 15).
    fn reset_command(&self) -> bool {
        matches!(
            self.command.to_be_bytes(),
            [0, command::RESET_MODE_1 | command::RESET_MODE_2]
        )
    }

    /// Runs the code in CMD (quirk 3).
    fn run_command(&mut self) {
        let [0, code] = self.command.to_be_bytes() else {
            return;
        };
        if code == command::STOP {
            self.stop_drive();
        } else if read_kind(code).is_some() && (self.reading == 0 || !self.reset_command()) {
            self.reading = code;
            self.seek_periods = SEEK_PERIODS;
            self.frame = frame_of_time(self.time);
        }
    }

    /// Selection of a mode 2 sector (quirk 5), from its second subheader.
    fn selects(&self, [file, channel, submode, _]: [u8; 4]) -> bool {
        if self.file != u16::from_be_bytes([file, 0]) {
            return false;
        }
        if submode & (END_OF_FILE | TRIGGER | END_OF_RECORD) != 0 {
            return true;
        }
        submode & (DATA | AUDIO | VIDEO) != 0
            && self
                .channels
                .checked_shr(u32::from(channel))
                .is_some_and(|mask| mask & 1 != 0)
    }

    /// Form and audio channel test shared by playback and storage (quirk 6).
    fn selects_audio(&self, [_, channel, submode, _]: [u8; 4]) -> bool {
        submode & (FORM_2 | AUDIO) == FORM_2 | AUDIO
            && self
                .audio_channels
                .checked_shr(u32::from(channel))
                .is_some_and(|mask| mask & 1 != 0)
    }

    /// Ends a map because audio from the disc takes the decoder.
    fn drop_map(&mut self) {
        self.map_playing = false;
        self.map_started = false;
        self.map_address = NO_MAP;
    }

    /// The timer and the ADPCM decoder see the same coding fields, but
    /// the timer also counts non-ADPCM formats (quirk 16).
    fn route_audio(&mut self, buffer: u16, byte: u8, first_in_map: bool) -> Option<AudioSector> {
        self.audio_periods = sector_periods(byte);
        Some(AudioSector {
            address: buffer + BUFFER_SOUND,
            coding: Coding::from_byte(byte & 0x7f)?,
            first_in_map,
        })
    }

    fn write_audio_control(&mut self) {
        if self.audio_control & AUDCTL_PLAY == 0 {
            if self.audio_control & AUDCTL_PLAYING != 0 && self.audio_periods == 0 {
                self.audio_control |= AUDCTL_FINISHED;
            }
            if self.map_playing {
                self.map_playing = false;
                self.audio_periods = 0;
                self.map_started = false;
            }
        } else if !self.map_playing || self.map_address == NO_MAP {
            if self.map_address == NO_MAP {
                self.map_address = self.audio_control & MAP_ADDRESS;
            }
            self.map_started = false;
            self.map_playing = true;
            self.predictors = [Predictor::RESET; 2];
            self.audio_periods = 1;
        }
    }
}

/// Replaces the byte lanes of `old` that are set in `lanes`.
const fn merge(old: u16, value: u16, lanes: u16) -> u16 {
    (old & !lanes) | (value & lanes)
}

/// Replaces one word of a long register.
const fn merge_long(old: u32, high: bool, value: u16, lanes: u16) -> u32 {
    let shift = if high { 16 } else { 0 };
    (old & !((lanes as u32) << shift)) | (((value & lanes) as u32) << shift)
}

const fn high(value: u32) -> u16 {
    let [a, b, _, _] = value.to_be_bytes();
    u16::from_be_bytes([a, b])
}

const fn low(value: u32) -> u16 {
    let [_, _, a, b] = value.to_be_bytes();
    u16::from_be_bytes([a, b])
}

/// The chip.
pub struct Cdic {
    memory: MemBlock,
    state: State,
}

impl Default for Cdic {
    fn default() -> Self {
        Self::new()
    }
}

impl Cdic {
    /// The chip after reset with its memory zero. The memory contents at
    /// power-on are not documented.
    #[must_use]
    pub fn new() -> Self {
        Self {
            memory: MemBlock::new(MEMORY, MemClass::Volatile, SIZE),
            state: State::RESET,
        }
    }

    /// The reset input. Memory is kept.
    pub fn reset(&mut self) {
        self.state = State::RESET;
    }

    /// Level of the interrupt output (quirk 12).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.state.interrupt()
    }

    /// Vector for the interrupt acknowledge cycle.
    #[must_use]
    pub const fn vector(&self) -> u8 {
        let [_, vector] = self.state.vector.to_be_bytes();
        vector
    }

    /// A word of chip memory, for DMA and for the decoder. The lowest bit
    /// is ignored and the address wraps at the chip's range.
    #[must_use]
    pub fn memory_word(&self, address: u16) -> u16 {
        let index = usize::from(address & WORD_MASK);
        let bytes = self.memory.bytes();
        u16::from_be_bytes([bytes[index], bytes[index + 1]])
    }

    /// Stores a word of chip memory, for DMA.
    pub fn set_memory_word(&mut self, address: u16, value: u16) {
        let stored = self.memory.set16(usize::from(address & WORD_MASK), value);
        debug_assert!(stored);
    }

    /// The word a read would return, without its side effects.
    #[must_use]
    pub fn peek(&self, offset: u16) -> u16 {
        let state = &self.state;
        let Region::Register(register) = decode(offset) else {
            return self.memory_word(offset);
        };
        match register {
            Register::Command => state.command,
            Register::TimeHigh => high(state.time),
            Register::TimeLow => low(state.time),
            Register::File => state.file,
            Register::ChannelHigh => high(state.channels),
            Register::ChannelLow => low(state.channels),
            Register::AudioChannel => state.audio_channels,
            Register::DataSelect => self.memory_word(offset),
            Register::AudioBuffer => state.audio_buffer,
            Register::ExtraBuffer => state.extra_buffer,
            Register::DmaControl | Register::InterruptVector => 0,
            Register::AudioControl => {
                let playing = state.map_playing && state.map_address != NO_MAP;
                let status = if playing { AUDCTL_PLAYING } else { 0 };
                (state.audio_control & !AUDCTL_PLAYING) | status
            }
            Register::DataBuffer => state.data_buffer,
        }
    }

    /// A processor read. Reading ABUF, XBUF or AUDCTL clears its flag
    /// (quirks 11 and 12).
    pub fn read(&mut self, offset: u16) -> u16 {
        let value = self.peek(offset);
        match decode(offset) {
            Region::Register(Register::AudioBuffer) => self.state.audio_buffer &= !FLAG,
            Region::Register(Register::ExtraBuffer) => self.state.extra_buffer &= !FLAG,
            Region::Register(Register::AudioControl) => {
                self.state.audio_control &= !AUDCTL_FINISHED;
            }
            _ => {}
        }
        value
    }

    /// A processor write of the byte lanes set in `lanes`. Returns the chip
    /// address of a DMA copy that the write starts (quirk 13).
    #[must_use]
    pub fn write(&mut self, offset: u16, value: u16, lanes: u16) -> Option<u16> {
        let state = &mut self.state;
        let register = match decode(offset) {
            Region::Register(register) if register != Register::DataSelect => register,
            _ => {
                let word = merge(self.memory_word(offset), value, lanes);
                self.set_memory_word(offset, word);
                return None;
            }
        };
        match register {
            Register::Command => state.command = merge(state.command, value, lanes),
            Register::TimeHigh => state.time = merge_long(state.time, true, value, lanes),
            Register::TimeLow => state.time = merge_long(state.time, false, value, lanes),
            Register::File => state.file = merge(state.file, value, lanes),
            Register::ChannelHigh => {
                state.channels = merge_long(state.channels, true, value, lanes);
            }
            Register::ChannelLow => {
                state.channels = merge_long(state.channels, false, value, lanes);
            }
            Register::AudioChannel => {
                state.audio_channels = merge(state.audio_channels, value, lanes);
            }
            // Handled above as memory.
            Register::DataSelect => {}
            Register::AudioBuffer => state.audio_buffer = merge(state.audio_buffer, value, lanes),
            Register::ExtraBuffer => state.extra_buffer = merge(state.extra_buffer, value, lanes),
            Register::DmaControl => return Some(value & WORD_MASK),
            Register::AudioControl => {
                state.audio_control = merge(state.audio_control, value, lanes);
                state.write_audio_control();
            }
            Register::InterruptVector => state.vector = merge(state.vector, value, lanes),
            Register::DataBuffer => {
                state.data_buffer = merge(state.data_buffer, value, lanes);
                if state.data_buffer & FLAG != 0 {
                    state.run_command();
                    state.data_buffer &= !FLAG;
                }
                if state.data_buffer & DBUF_READING == 0 {
                    state.stop_drive();
                    state.extra_buffer &= !FLAG;
                }
            }
        }
        None
    }

    /// One sector period, 1/75 second. Audio is served before the drive.
    pub fn tick(&mut self) -> Tick {
        let request = self.next_request();
        let audio = self.tick_audio();
        let state = &mut self.state;
        if request.is_none() && read_kind(state.reading).is_some() {
            state.seek_periods -= 1;
        }
        Tick { audio, request }
    }

    /// Active read kind, or `None` when the drive is idle.
    #[must_use]
    pub const fn reading_kind(&self) -> Option<ReadKind> {
        read_kind(self.state.reading)
    }

    /// Aborts an active drive read or seek due to a missing/unreadable sector
    /// or an open tray / absent disc (quirk 19, [U-4649]).
    ///
    /// When a read is active, clears [`DBUF_READING`] and stops further
    /// requests without flipping [`DBUF_BUFFER`], modifying chip RAM, raising
    /// [`Register::ExtraBuffer`], or disturbing pending interrupts or an
    /// active memory sound map. When the drive is already idle, `DBUF` is
    /// left alone. On [`SectorError::NoDisc`], clears a disc-sourced audio
    /// timer (`!map_playing && audio_periods != 0`); on
    /// [`SectorError::Unreadable`], leaves that timer to finish its normal
    /// countdown. Returns `true` when disc-sourced audio should be muted by
    /// the board.
    pub fn abort_read(&mut self, error: SectorError) -> bool {
        let active = self.state.reading != 0;
        let disc_audio = !self.state.map_playing && self.state.audio_periods != 0;
        if active {
            self.state.stop_drive();
            self.state.data_buffer &= !DBUF_READING;
        }
        let mute_disc = disc_audio && (active || error == SectorError::NoDisc);
        if disc_audio && error == SectorError::NoDisc {
            self.state.audio_periods = 0;
        }
        mute_disc
    }

    /// The sector that the next [`Self::tick`] asks for, so that the machine
    /// can have it ready before anything changes.
    #[must_use]
    pub fn next_request(&self) -> Option<SectorRequest> {
        let state = &self.state;
        read_kind(state.reading)
            .filter(|_| state.seek_periods == 0)
            .map(|kind| SectorRequest {
                kind,
                frame: state.frame,
            })
    }

    /// Quirks 9 and 10.
    fn tick_audio(&mut self) -> Option<AudioSector> {
        let state = &mut self.state;
        // A start or resume arms one edge. An untimed buffer also leaves
        // map_started clear, but has no countdown.
        let first = !state.map_started && state.audio_periods == 1;
        state.audio_periods = state.audio_periods.saturating_sub(1);
        if state.audio_periods != 0 || !state.map_playing {
            return None;
        }
        if state.map_address == NO_MAP {
            state.map_playing = false;
            state.map_started = false;
            return None;
        }
        let buffer = state.map_address;
        state.map_address ^= MAP_SWITCH;
        let turnover = state.map_started;
        let [_, coding] = self.memory_word(buffer | BUFFER_CODING).to_be_bytes();
        let state = &mut self.state;
        if turnover {
            state.audio_buffer |= FLAG;
        }
        if coding == MAP_END {
            state.map_address = NO_MAP;
            state.audio_control |= AUDCTL_FINISHED;
            return None;
        }
        let audio = state.route_audio(buffer, coding, first);
        state.map_started = state.audio_periods != 0;
        audio
    }

    /// Takes the sector asked for by the last [`Cdic::tick`] (quirks 5–8).
    /// Ignored while the drive is idle.
    pub fn deliver(&mut self, sector: Sector<'_>) -> Playback {
        let state = &mut self.state;
        let Some(kind) = read_kind(state.reading) else {
            return Playback::None;
        };
        let raw = sector.raw;
        let subheader = [
            raw[SUBHEADER],
            raw[SUBHEADER + 1],
            raw[SUBHEADER + 2],
            raw[SUBHEADER + 3],
        ];
        let mode2 = kind == ReadKind::Mode2 && raw[MODE] == 2;
        if mode2 && !state.selects(subheader) {
            state.frame += 1;
            return Playback::None;
        }
        let audio = raw[MODE] == 2 && state.selects_audio(subheader);
        state.data_buffer = (state.data_buffer ^ DBUF_BUFFER) & !DBUF_AUDIO;
        let buffer = if state.data_buffer & DBUF_BUFFER == 0 {
            DATA_BUFFER_0
        } else {
            DATA_BUFFER_1
        };
        // The live CMD selects the payload bank. Playback below follows
        // the read already in progress, even after an UPDATE (quirk 6).
        let payload = if audio && state.command == u16::from(command::READ_MODE_2) {
            state.data_buffer |= DBUF_AUDIO;
            buffer + ADPCM_BUFFER_0
        } else {
            buffer
        };
        let playback = if mode2 && audio {
            state.drop_map();
            state
                .route_audio(payload, subheader[3], false)
                .map_or(Playback::None, Playback::Adpcm)
        } else if kind == ReadKind::Cdda {
            state.drop_map();
            state.audio_periods = CDDA_BUSY_PERIODS;
            Playback::Cdda
        } else {
            Playback::None
        };
        self.store(buffer, payload, sector);
        // The same flag announces the main channel and all twelve Q words.
        self.state.data_buffer |= DBUF_READING;
        self.state.extra_buffer |= FLAG;
        // Even the last sector uses the active mode for sound and packs.
        // Only a stored sector samples CMD for a reset (quirk 15).
        if self.state.reset_command() || (mode2 && subheader[2] & END_OF_FILE != 0) {
            self.state.stop_drive();
        } else {
            self.state.frame += 1;
        }
        playback
    }

    /// Delivers an unsynced audio frame during a data read command without
    /// interpreting audio samples as a Mode 2 header, subheader, `END_OF_FILE`
    /// or ADPCM audio (quirk 19, [U-4649]). Ignored while the drive is idle.
    pub fn deliver_unsynced(&mut self, sector: Sector<'_>) {
        let state = &mut self.state;
        if read_kind(state.reading).is_none() {
            return;
        }
        state.data_buffer = (state.data_buffer ^ DBUF_BUFFER) & !DBUF_AUDIO;
        let buffer = if state.data_buffer & DBUF_BUFFER == 0 {
            DATA_BUFFER_0
        } else {
            DATA_BUFFER_1
        };
        self.store(buffer, buffer, sector);
        self.state.data_buffer |= DBUF_READING;
        self.state.extra_buffer |= FLAG;
        if self.state.reset_command() {
            self.state.stop_drive();
        } else {
            self.state.frame += 1;
        }
    }

    /// Decodes a sector that starts to play, into left and right samples at
    /// the sector's own rate, and returns the number of frames. Call it once
    /// per [`AudioSector`], in order: the predictors carry over (quirk 14).
    pub fn decode(&mut self, audio: AudioSector, out: &mut [[i16; 2]; MAX_FRAMES]) -> usize {
        let coding = audio.coding;
        let units = coding.width.units();
        let channels = if coding.stereo { 2 } else { 1 };
        let mut frames = 0;
        for index in 0..SOUND_GROUPS {
            let group = self.group(audio.address, index);
            for unit in 0..units {
                let channel = unit % channels;
                let samples = decode_unit(
                    &group,
                    coding.width,
                    unit,
                    ReservedRange::Twelve,
                    &mut self.state.predictors[channel],
                );
                let start = frames + unit / channels * SAMPLES_PER_UNIT;
                for (frame, sample) in out[start..].iter_mut().zip(samples) {
                    if coding.stereo {
                        frame[channel] = sample;
                    } else {
                        *frame = [sample; 2];
                    }
                }
            }
            frames += units / channels * SAMPLES_PER_UNIT;
        }
        frames
    }

    /// Sound group `index` of a sector whose first group is at `address`.
    fn group(&self, address: u16, index: usize) -> [u8; GROUP_BYTES] {
        let start = usize::from(address) + index * GROUP_BYTES;
        let bytes = self.memory.bytes();
        core::array::from_fn(|n| bytes[(start + n) % SIZE])
    }

    /// The header and first subheader go to `buffer`. From the second
    /// subheader on, use the same positions in `payload` (quirks 6 and 7).
    fn store(&mut self, buffer: u16, payload: u16, sector: Sector<'_>) {
        let start = usize::from(buffer);
        let payload = usize::from(payload);
        let rest = payload + SUBHEADER - SYNC_BYTES;
        let (head, tail) = sector.raw[SYNC_BYTES..].split_at(SUBHEADER - SYNC_BYTES);
        let mut stored = self.memory.write(start, head);
        stored &= self.memory.write(rest, tail);
        for (&value, at) in sector.q.iter().zip((payload + BUFFER_Q..).step_by(2)) {
            stored &= self.memory.set16(at, u16::from(value));
        }
        let packs = sector
            .packs
            .filter(|_| read_kind(self.state.reading) == Some(ReadKind::Cdda));
        for (&value, at) in packs.into_iter().flatten().zip((payload..).step_by(2)) {
            stored &= self.memory.set16(at, u16::from(value & 0x3f));
        }
        debug_assert!(stored);
    }
}

impl Stateful for Cdic {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"CDIC";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
        let drive = st.reading == 0 || read_kind(st.reading).is_some();
        let map = st.map_address == NO_MAP || st.map_address & !MAP_ADDRESS == 0;
        if drive && map && st.seek_periods <= SEEK_PERIODS && st.audio_periods <= MAX_PERIODS {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    ordered_blocks!(memory => MEMORY);
}
