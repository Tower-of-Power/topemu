// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit media images: ATR and XFD sector disks, ATX protected disks,
//! CAS cassette tapes and XEX executables.
//!
//! # Used in
//!
//! Atari 400/800/XL/XE/XEGS SIO peripherals (disk drive, cassette recorder) and
//! the executable loader that runs from a virtual disk. The formats are host
//! files, not hardware: nothing here depends on the console model or region.
//! Drive behaviour belongs to `top_a8::drive`, recorder and bus behaviour to
//! the crate root header, not to this module.
//!
//! # Overview
//!
//! A parser turns a byte slice into a disk (sectors with controller status and
//! angular position), a tape (timed marks, spaces and bytes) or a program
//! (ordered segments). It never modifies the source bytes. All multi-byte
//! fields are little-endian. `top_a8::drive` owns the drive and the crate root
//! header the recorder: they consume the sector copies and tape levels defined
//! here, and the drive defines sector placement for images without timing. The
//! reference for every choice is Altirra 4.40
//! \[1]-\[6]; Atari800 \[7]-\[9] is compared where it matters. Where Altirra
//! would fault on a malformed file, this contract returns a typed error
//! instead; those cases are marked "(ours)".
//!
//! ## Kind detection
//!
//! | Order | Test | Kind |
//! |-------|------|------|
//! | 1 | extension `.xfd` | XFD |
//! | 2 | bytes `FF FF` | XEX |
//! | 3 | bytes `41 54 38 58` (`AT8X`) | ATX |
//! | 4 | bytes `96 02` | ATR |
//! | 5 | bytes `46 55 4A 49` (`FUJI`) | CAS |
//! | 6 | extension `.xex`, `.obx`, `.exe`, `.com` | XEX |
//! | 7 | extension `.atr`, length a multiple of 128 | XFD layout |
//! | 8 | anything else | `Unrecognised` |
//!
//! Content wins over extension except for `.xfd`. DCM, PRO, ARC, WAV and FLAC
//! are outside this contract and report `Unrecognised`. Rows 1-7 follow
//! Altirra (`consensus` with Atari800 on the signatures) \[1]\[4]\[6]\[7].
//!
//! # File layouts
//!
//! ## ATR
//!
//! ```text
//! Offset  Size  Field
//! 0       2     96 02
//! 2       2     image size / 16, low word
//! 4       2     sector size in bytes
//! 6       1     image size / 16, bits 16-23
//! 7       8     unused (flags, CRC in some tools; byte 7: U-3341)
//! 15      1     write-protect flag in some tools
//! 16      ...   sector data, sector 1 first
//! ```
//!
//! ## XFD
//!
//! No header. Sector 1 starts at byte 0.
//!
//! ## ATX
//!
//! ```text
//! File header, 48 bytes
//! 0   4  'AT8X'              16  2  image type
//! 4   2  major version (1)   18  1  density: 0 SD, 1 ED, 2 DD
//! 6   2  minor version (1)   20  4  image id
//! 8   2  creator             24  2  image version
//! 10  2  creator version     28  4  offset of the first track record
//! 12  4  flags               32  4  total size
//!
//! Track record header, 32 bytes, repeated back to back
//! 0   4  record size, header included
//! 4   2  record type (0 = track)
//! 8   1  track number
//! 9   1  side
//! 10  2  number of physical sectors (n)
//! 12  2  rate
//! 14  1  default sector size code: 128 << (code & 3)
//! 16  4  flags: 0x02 MFM, 0x04 long sectors stored in full,
//!        0x100 track skew not measured
//! 20  4  offset of the first chunk, from the record start
//!
//! Chunk header, 8 bytes, inside a track record
//! 0   4  chunk size, header included; 0 ends the chain
//! 4   1  type: 0x00 sector data, 0x01 sector list,
//!        0x10 weak sector, 0x11 extended sector header
//! 5   1  physical sector index (0x10 and 0x11)
//! 6   2  0x10: first weak byte; 0x11: size code in bits 0-1
//!
//! Sector list entry, 8 bytes, n of them after the chunk header
//! 0   1  sector number
//! 1   1  controller status, active high (table below)
//! 2   2  angular position, 26042 units per revolution (8 us at 288 rpm)
//! 4   4  data offset, from the track record start
//! ```
//!
//! ## CAS
//!
//! ```text
//! Chunk: id[4], length u16, aux u16, payload[length]
//!
//! id     aux                          payload
//! FUJI   unused                       description text (first chunk)
//! baud   bits per second              none expected
//! data   gap before the block, ms     bytes sent at the current rate
//! fsk    gap before the block, ms     u16 durations, 100 us units
//! pwms   bits 0-1 edge, bit 2 order   u16 sample rate in Hz (length 2)
//! pwmc   gap, ms                      records: width u8, count u16
//! pwml   gap, ms                      u16 pulse widths in samples
//! pwmd   low byte 0-bit width,        data bytes
//!        high byte 1-bit width
//! ```
//!
//! The `fsk ` id ends in a space. `pwm*` chunks are turbo formats.
//!
//! ## XEX
//!
//! ```text
//! [FF FF]                       optional before any segment, may repeat
//! start u16, end u16            end is inclusive
//! data[end - start + 1]
//! ...
//! $02E0-$02E1  RUNAD            run vector
//! $02E2-$02E3  INITAD           per-segment init vector
//! ```
//!
//! # Behaviour and quirks
//!
//! ## Typed errors
//!
//! | Error | Raised when |
//! |-------|-------------|
//! | `Unrecognised` | no kind matches |
//! | `Truncated` | a header, record or payload runs past the end of the file |
//! | `BadSectorSize` | ATR sector size 0 (ours) or above 8192 |
//! | `TooLarge` | more than 65535 sectors (ours), or a tape over 2^29 - 1 samples |
//! | `Empty` | a zero-length XFD (ours) |
//! | `BadRecordSize` | ATX track record shorter than 32 bytes, or chunk shorter than 8 |
//! | `DuplicateTrack` | two ATX records for one (track, side) |
//! | `UnterminatedChunks` | ATX chunk chain leaves the record without a zero size |
//! | `MissingSectorList` | ATX track record without chunk type 1 |
//! | `ShortSectorList` | ATX sector list smaller than 8 + 8n |
//! | `DataOutOfRange` | ATX sector data outside the sector data region |
//! | `BadSectorIndex` | ATX weak or extended chunk with index >= n |
//! | `BadChunkId` | CAS id byte outside `0x20..=0x7F` |
//! | `BadBaudRate` | CAS `baud` of 0 |
//! | `BadChunkLength` | CAS `fsk `/`pwml` odd, `pwms` not 2, `pwmc` not a multiple of 3 |
//! | `BadPwmParameter` | CAS rate 0, edge field 0 or 3, or a `pwmd` width of 0 |
//! | `NotAtariExecutable` | XEX that is a `SpartaDOS` X relocatable or an MS-DOS/Windows program |
//! | `XexAddressLimit` | XEX segment targets an address outside the virtual disk loader's supported RAM |
//! | `NoSegments` | XEX without one loadable segment (ours) |
//!
//! `TooLarge` for tapes follows Altirra's limit, counted at 1,789,772.5 / 56
//! samples per second (about 4.6 hours) \[4].
//!
//! ## ATR \[1]\[7]
//!
//! 1. The sector count comes from the file length, not from the size fields.
//!    A final partial sector is padded with zeros. Only the low size word is
//!    read, and only for rule 3. The write-protect byte is ignored (U-3341).
//!    A file under 16 bytes is `Truncated`; a header with no data is a disk
//!    with no sectors.
//! 2. Sector sizes up to 256 have three boot sectors that transfer 128 bytes.
//!    Larger sizes (512, 8192) have no short boot sectors. Atari800 accepts
//!    only 128 and 256.
//! 3. Double density (256) has three layouts. If the low size word is not a
//!    multiple of 16 paragraphs, sectors 1-3 take 128 bytes each and sector 4
//!    starts at data byte 384. If it is a multiple, sectors 1-3 take 256 bytes
//!    each (first 128 used) and sector 4 starts at byte 768. Sub-case
//!    "packed": if data bytes 144..272 are not all zero and bytes 528..656
//!    are all zero, sectors 1-3 are at 0, 128 and 256, and sector 4 stays at
//!    768. A file too short to hold both windows is not packed (U-3340).
//! 4. A data area shorter than the three 128-byte boot sectors reduces the
//!    boot count to the whole 128-byte sectors present, then pads the rest as
//!    one sector of the declared size.
//! 5. Every sector has status good, no weak data and one physical copy.
//!
//! ## XFD \[1]\[7]
//!
//! 6. A length that is a multiple of 256 and at least 720 * 256 is double
//!    density: 256-byte slots, boot sectors in full slots. Any other length is
//!    128-byte sectors, and trailing bytes short of a sector are dropped.
//!    Atari800 instead switches to 256 above 1040 * 128 and accepts packed
//!    boot sectors (U-3342).
//! 7. 1040 * 128 bytes is enhanced density (MFM). 256-byte disks are MFM;
//!    other 128-byte disks are FM.
//!
//! ## Geometry and sector positions of ATR and XFD \[1]
//!
//! 8. Geometry from (sector size, count). 128 bytes: up to 720 is 18 sectors
//!    per track, one side; 1040 is 26, one side, MFM; 1440 and 2880 are 18,
//!    two sides; 2002 and 4004 are 8-inch, 26, one and two sides; other counts
//!    above 720 are one track. 256 bytes: 720 is 18 x 1 side; 1440 and 2880 are
//!    18 x 2; 2002 and 4004 are 8-inch 26 x 1 and x 2; 4640 is 29 x 2 and 5760
//!    is 36 x 2 (high density); other counts are one track. 512 bytes: up to
//!    320 is 8 x 1, up to 360 is 9 x 1, up to 1440 is 9 x 2, up to 2400 is
//!    15 x 2, up to 2880 is 18 x 2, above is one track. Tracks are the count
//!    divided by sectors per track, rounded up, then halved (rounded up) for
//!    two sides.
//! 9. These images store no angles. For 5.25-inch FM, enhanced and 256-byte
//!    geometries the placement is the one in `top_a8::drive` ("Sector
//!    positions"); it is not restated here. That header has no row for
//!    sectors of 512 bytes or more or for the high-density geometries of rule
//!    8. For those, follow Altirra (`single-source (Altirra)`): 512 bytes or
//!    more puts sector `i` at `(i mod s) / s` of a revolution, `s` sectors per
//!    track; high density below 512 bytes uses its 8-inch 26-slot tables \[1].
//!
//! ## ATX \[2]\[8]
//!
//! 10. Only the signature and the track data offset are used from the file
//!     header; density is derived from track 0. Track records are read until
//!     the end of the file. A tail shorter than 32 bytes is accepted if it is
//!     empty, or at least 4 bytes with a zero size; otherwise `Truncated`.
//! 11. Records of another type, and sides above 1, are skipped by size.
//! 12. A zero chunk size ends the chain. If no sector data chunk appeared,
//!     the region from that terminator to the record end holds sector data.
//!     A data offset must start inside the region and end within it.
//! 13. Status byte of the file, active high:
//!
//! ```text
//! file bit  meaning
//! 0x02      data request pending (long sector)
//! 0x04      lost data (long sector)
//! 0x08      CRC error
//! 0x10      record not found: no data field, no bytes stored
//! 0x20      deleted or user data mark
//! 0x08+0x10 CRC error in the address field
//! ```
//!
//!     File bits 6 and 7 are ignored (U-3343). Rule 19 gives the value the
//!     parser hands to the drive.
//! 14. Physical size is the default size, or twice it (at most 1024) when file
//!     bit 0x04 is set. An extended header with size code 2 or 3 raises a
//!     0x04 sector to 512 or 1024. Stored bytes per sector are the physical
//!     size when track flag 0x04 is set, else the default size; reads beyond
//!     the stored bytes return zero. A sector with file bit 0x10 stores none.
//! 15. A weak chunk marks the region from the given byte to the end of the
//!     sector. The drive supplies deterministic weak data for eligible reads.
//!     An offset at or past the physical size is ignored.
//! 16. Disk sector size. If track 0 is FM it is 128. If MFM, look at track 0
//!     sectors 1-9: 512 if none is 128 or 256 and some are 512; 256 if none of
//!     1-3 is 512 or 1024, none of 4-9 is 128 and some of 4-9 is 256; else 128.
//!     After that decision every sector drops the data-request and lost-data
//!     conditions, then regains "long" only if its physical size exceeds the
//!     disk sector size. Boot sectors 1-3 still transfer 128 bytes.
//! 17. Logical disk: 26 sectors per track if track 0 is MFM with 128-byte
//!     sectors, else 18; at least 40 tracks, extended to the highest track
//!     with sectors; two sides if side 1 has any, and then at least 80 tracks
//!     if more than 40. Side 0 sector `s` of track `t` is logical sector
//!     `t * spt + s`; side 1 counts down from the end of the disk with the
//!     same formula. Sector numbers 0 or above `spt` are dropped (Atari800
//!     instead rejects the image for numbers above 18).
//! 18. Several entries with one sector number are physical copies of one
//!     logical sector (duplicates). No entry is a missing sector. Each copy
//!     keeps its own status, angle, size, data and weak offset. Copies are
//!     ordered last file entry first.
//!
//! ## Sector copies handed to the drive \[3]\[10]
//!
//! Copy protection is visible only through these per-copy facts. Which copy a
//! read finds, retries, command timing, the status of other drive profiles and
//! the bytes of a weak sector are behaviour of `top_a8::drive` ("Read").
//!
//! 19. Status is supplied as a 1050 reports it, active low: start from `$FF`,
//!     clear bit 5 for a deleted mark, bit 3 for a CRC error and bit 4 for a
//!     missing record, and clear bits 1 and 2 for a long sector (rule 16). An
//!     address-field CRC error never counts as long. ATR and XFD copies are
//!     always `$FF`.
//!
//! ```text
//! copy                          status
//! good                          $FF
//! CRC error                     $F7
//! deleted mark                  $DF
//! deleted with CRC error        $D7
//! long                          $F9
//! long with CRC error           $F1
//! deleted long                  $D9
//! address field CRC error       $E7
//! missing data field            $EF
//! ```
//!
//!     A weak chunk does not change the status; the file sets the CRC bit.
//! 20. Each copy also has its density (FM or MFM), physical size, stored
//!     bytes, weak offset and angle. An ATX angle is the file value modulo
//!     26042, in 1/26042 of a revolution; the drive rounds it to its own
//!     revolution length. So code that times reads measures these angles, or
//!     the placement of rule 9.
//!
//! ## CAS \[4]\[6]\[9]
//!
//! 21. The file must start with `FUJI`. Fewer than 8 bytes left ends the tape
//!     silently. A payload that runs past the end is `Truncated`. A chunk with
//!     an unknown printable id is skipped by its length. The `FUJI` text and
//!     a `baud` payload are skipped.
//! 22. The rate is 600 until a `baud` chunk changes it. A `data` block is its
//!     gap of mark tone, then each byte as start bit 0, bits 0 to 7, stop bit
//!     1, with no space between bytes. An empty block is only the gap.
//! 23. The gap before the first `data` chunk is at least 10 s, unless an `fsk `
//!     or `pwml` chunk came earlier. Two seconds of mark follow the last
//!     chunk. Atari800 uses only the file's gaps (U-3345).
//! 24. An `fsk ` block is its gap of mark, then levels alternating from space
//!     (0) for each duration; a zero duration merges its neighbours.
//! 25. Output is one level per tape sample of 56 machine cycles, as the
//!     recorder in the crate root header reads it: 1 = mark (5327 Hz on
//!     tape), 0 = space (3995 Hz) \[10] (official). The level, not the tone,
//!     is delivered.
//! 26. Time converts to samples at `R` = 3,579,545 / 112 per second (1,789,772.5
//!     / 56), in PAL too \[4]. With integers: a gap of `g` ms is
//!     `(g * 3579545 + 56000) / 112000` samples. A `data` block of `n` bytes at
//!     `b` baud has `floor(n * 10 * 3579545 / (112 * b))` samples, and sample
//!     `p` is bit `floor(p * 112 * b / 3579545)` of its framed bit stream.
//!     A block with no gap at the same rate continues the previous stream.
//!     `fsk ` edges fall at the rounded running total of all durations so far
//!     (`d` units are `d * 3579545 / 1120000` samples); gaps round on their
//!     own.
//! 27. PWM. `pwms` sets sample rate, edge (1 rising: first half is
//!     level 0; 2 falling: level 1) and bit order (0x04: most significant
//!     first). A `pwmc` record is `count` pulses of `width` samples, a `pwmd`
//!     bit is one pulse of its width, each pulse two equal halves. `pwml` is a
//!     list of alternating half-pulses starting at the edge level.
//!     The `pwm*` rate defaults to 2000 Hz before any `pwms`. The gap of
//!     `pwmc` and `pwml` is mark, the edge and order before any `pwms` are
//!     rising and least significant bit first, and edges fall at the rounded
//!     running total of their chunk, as for `fsk ` (U-3348).
//!
//! ## XEX \[5]\[11]
//!
//! 28. Rejected at mount: a file starting `FA FF` or `FE FF`, and a file over
//!     28 bytes starting `MZ` whose u16 at offset 2 is at most 512.
//! 29. Parsing stops, keeping the earlier segments, when fewer than 4 bytes
//!     remain or `end < start`. A last segment longer than the file is loaded
//!     short. The leading `FF FF` is not required once the kind is XEX
//!     (Atari800 requires it).
//! 30. Loading order (the loader must reproduce it): set RUNAD and INITAD to
//!     sentinels. For each segment: if RUNAD still holds its sentinel, set it
//!     to this start; copy the bytes; if INITAD changed, JSR through it; then
//!     restore the INITAD sentinel. At the end JMP through RUNAD. A segment
//!     that writes RUNAD therefore overrides the default.
//! 31. State at launch (`single-source (Altirra)`, U-3346): `COLDST` = 0, bit
//!     0 of `BOOT?` set, `DOSINI` pointing to an RTS; before the run jump
//!     X = `$20`, Y = `$03`, P = `$03` and `STATUS` = 1. Before an init call
//!     A = 0, X = `$10`, Y = 1 (3 after the last byte), P = `$03`.
//!
//! # Known unknowns
//!
//! - U-3340: detection window of packed double-density boot sectors.
//! - U-3341: the ATR write-protect byte and high size fields.
//! - U-3342: XFD double density with 128-byte boot sectors.
//! - U-3343: ATX status bits 6 and 7 and unused header fields.
//! - U-3344: whether real weak sectors have a repeatable pattern.
//! - U-3345: CAS leader and trailer lengths.
//! - U-3346: processor and OS state an executable expects at launch.
//! - U-3347: ATX files the layout does not settle.
//! - U-3348: PWM gap level, format before `pwms`, rounding and playback.
//!
//! # References
//!
//! Altirra 4.40 source release, Avery Lee, <https://virtualdub.org/altirra.html>.
//! Atari800 at `c85992c782f0ba04133e437e7d676b9f409c9936`,
//! <https://github.com/atari800/atari800>.
//!
//! 1. Altirra `ATIO/source/diskimage.cpp:410-550` (detection, XFD), `:1353-1456`
//!    (ATR), `:2210-2214`, `:3063-3289` (geometry, interleave, positions).
//! 2. Altirra `ATIO/source/diskimage.cpp:155-213, 744-1153` (ATX).
//! 3. Altirra `Altirra/source/disk.cpp:1255-1360, 1719-1729` (angles, status,
//!    weak data).
//! 4. Altirra `ATIO/source/cassetteimage.cpp:868-923, 1790-2125`,
//!    `h/at/atio/cassetteimage.h:39-49`, `ATIO/source/cassetteblock.cpp:474-551`,
//!    `ATIO/source/tapepiecetable.cpp:224-299`.
//! 5. Altirra `Altirra/source/hleprogramloader.cpp:277-287, 489-670`.
//! 6. Altirra `ATIO/source/image.cpp:70-160` (kind detection).
//! 7. Atari800 `src/afile.c:60-165`, `src/sio.c:218-341, 570-600`.
//! 8. Atari800 `src/sio.c:342-520` (ATX).
//! 9. Atari800 `src/img_tape.c:165-230, 340-440`.
//! 10. A. Lee, *Altirra Hardware Reference Manual* (PDF SHA-256
//!     `1909927618a7f4a6771d2dc7ef1785ba9b13453edba57122165f57c1504d1c89`):
//!     §10.6 pp. 294-297 (disk anomalies, Table 54), two-tone mode p. 122,
//!     §C.1 p. 486.
//! 11. Atari800 `src/binload.c:57-220`.

mod atx;
pub mod cas;
pub mod xex;

pub use cas::TapeImage;
pub use xex::{XexProgram, parse_xex};

use alloc::{vec, vec::Vec};
use core::fmt;

use top_state::pod_struct;

/// Sector angles of a timed image are in this many units per revolution.
pub const ANGLE_UNITS: u32 = 26_042;

/// Controller status of a good copy, active low as a 1050 reports it.
pub const STATUS_GOOD: u8 = 0xff;

/// The image kind of the "Kind detection" table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaKind {
    Xfd,
    Xex,
    Atx,
    Atr,
    Cas,
}

/// The typed errors of the "Typed errors" table, and the two outcomes of a
/// well-formed file that cannot be used as a disk here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaError {
    Unrecognised,
    Truncated,
    BadSectorSize,
    TooLarge,
    Empty,
    BadRecordSize,
    DuplicateTrack,
    UnterminatedChunks,
    MissingSectorList,
    ShortSectorList,
    DataOutOfRange,
    BadSectorIndex,
    BadChunkId,
    BadBaudRate,
    BadChunkLength,
    BadPwmParameter,
    NotAtariExecutable,
    NoSegments,
    XexAddressLimit {
        start: u16,
        end: u16,
    },
    /// A supported kind whose parser is not implemented yet.
    Pending(MediaKind),
    /// Media for another launch path, such as a tape or an XEX program.
    NotADisk(MediaKind),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Atari 8-bit media: {self:?}")
    }
}

impl core::error::Error for MediaError {}

/// Detects the image kind from its first bytes and its extension, given
/// without the dot.
///
/// # Errors
/// Returns [`MediaError::Unrecognised`] when no row of the table matches.
pub fn detect(bytes: &[u8], extension: Option<&str>) -> Result<MediaKind, MediaError> {
    let named = |name: &str| extension.is_some_and(|ext| ext.eq_ignore_ascii_case(name));
    if named("xfd") {
        Ok(MediaKind::Xfd)
    } else if bytes.starts_with(&[0xff, 0xff]) {
        Ok(MediaKind::Xex)
    } else if bytes.starts_with(b"AT8X") {
        Ok(MediaKind::Atx)
    } else if bytes.starts_with(&[0x96, 0x02]) {
        Ok(MediaKind::Atr)
    } else if bytes.starts_with(b"FUJI") {
        Ok(MediaKind::Cas)
    } else if ["xex", "obx", "exe", "com"].into_iter().any(named) {
        Ok(MediaKind::Xex)
    } else if named("atr") && bytes.len() % 128 == 0 {
        Ok(MediaKind::Xfd)
    } else {
        Err(MediaError::Unrecognised)
    }
}

/// Parses a disk image. The source bytes are copied, never modified.
///
/// # Errors
/// Returns the typed error of a malformed or unusable file.
pub fn parse_disk(bytes: &[u8], extension: Option<&str>) -> Result<DiskImage, MediaError> {
    match detect(bytes, extension)? {
        MediaKind::Atr => parse_atr(bytes),
        MediaKind::Xfd => parse_xfd(bytes),
        MediaKind::Atx => atx::parse(bytes),
        kind @ (MediaKind::Cas | MediaKind::Xex) => Err(MediaError::NotADisk(kind)),
    }
}

/// The logical layout of a disk (rules 2, 4, 7 and 8).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Geometry {
    pub sector_size: u16,
    pub sectors: u16,
    pub sectors_per_track: u16,
    pub sides: u8,
    pub tracks: u16,
    pub mfm: bool,
    /// Leading sectors that transfer 128 bytes.
    pub boot_sectors: u8,
}

pod_struct!(Geometry {
    1 => sector_size: u16,
    2 => sectors: u16,
    3 => sectors_per_track: u16,
    4 => sides: u8,
    5 => tracks: u16,
    6 => mfm: bool,
    7 => boot_sectors: u8,
});

impl Geometry {
    /// The geometry of an image without one of its own (rules 7 and 8).
    #[must_use]
    pub fn untimed(sector_size: u16, sectors: u16, boot_sectors: u8) -> Self {
        let track = match sector_size {
            128 => match sectors {
                0..=720 => Some((18, 1)),
                1040 | 2002 => Some((26, 1)),
                1440 | 2880 => Some((18, 2)),
                4004 => Some((26, 2)),
                _ => None,
            },
            256 => match sectors {
                720 => Some((18, 1)),
                1440 | 2880 => Some((18, 2)),
                2002 => Some((26, 1)),
                4004 => Some((26, 2)),
                4640 => Some((29, 2)),
                5760 => Some((36, 2)),
                _ => None,
            },
            512 => match sectors {
                0..=320 => Some((8, 1)),
                321..=360 => Some((9, 1)),
                361..=1440 => Some((9, 2)),
                1441..=2400 => Some((15, 2)),
                2401..=2880 => Some((18, 2)),
                _ => None,
            },
            _ => None,
        };
        let (sectors_per_track, sides) = track.unwrap_or((sectors.max(1), 1));
        let tracks = sectors
            .div_ceil(sectors_per_track)
            .div_ceil(u16::from(sides));
        Self {
            sector_size,
            sectors,
            sectors_per_track,
            sides,
            tracks,
            mfm: sector_size >= 256 || (sector_size == 128 && sectors == 1040),
            boot_sectors,
        }
    }

    /// The transfer length of logical sector `sector`, counted from 1.
    #[must_use]
    pub fn sector_len(&self, sector: u16) -> u16 {
        if sector <= u16::from(self.boot_sectors) {
            128
        } else {
            self.sector_size
        }
    }
}

/// One physical copy of a logical sector (rules 19 and 20).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SectorCopy<'a> {
    /// Position in [`ANGLE_UNITS`], or `None` for an image without timing,
    /// whose placement belongs to the drive.
    pub angle: Option<u16>,
    pub mfm: bool,
    /// Physical size on the track.
    pub size: u16,
    /// Controller status, active low, as a 1050 reports it.
    pub status: u8,
    /// First byte that reads back as weak data.
    pub weak: Option<u16>,
    /// Stored bytes; reads beyond them return zero.
    pub data: &'a [u8],
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Record {
    sector: u16,
    angle: Option<u16>,
    mfm: bool,
    size: u16,
    status: u8,
    weak: Option<u16>,
    offset: usize,
    len: usize,
}

/// An immutable disk: its geometry and the ordered copies of every sector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiskImage {
    geometry: Geometry,
    records: Vec<Record>,
    data: Vec<u8>,
}

impl DiskImage {
    /// Builds a disk from sector copies. Copies of one sector keep the order
    /// given here, which is the copy order of rule 18.
    #[must_use]
    pub fn from_copies<'a>(
        geometry: Geometry,
        copies: impl IntoIterator<Item = (u16, SectorCopy<'a>)>,
    ) -> Self {
        let mut records = Vec::new();
        let mut data = Vec::new();
        for (sector, copy) in copies {
            records.push(Record {
                sector,
                angle: copy.angle,
                mfm: copy.mfm,
                size: copy.size,
                status: copy.status,
                weak: copy.weak,
                offset: data.len(),
                len: copy.data.len(),
            });
            data.extend_from_slice(copy.data);
        }
        records.sort_by_key(|record| record.sector);
        Self {
            geometry,
            records,
            data,
        }
    }

    #[must_use]
    pub const fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// The physical copies of `sector`, none for a missing one.
    pub fn copies(&self, sector: u16) -> impl Iterator<Item = SectorCopy<'_>> {
        let first = self.records.partition_point(|r| r.sector < sector);
        self.records[first..]
            .iter()
            .take_while(move |r| r.sector == sector)
            .map(|r| SectorCopy {
                angle: r.angle,
                mfm: r.mfm,
                size: r.size,
                status: r.status,
                weak: r.weak,
                data: &self.data[r.offset..r.offset + r.len],
            })
    }
}

/// A disk without timing: sector `i` (from 0) starts at `offset(i)` in `data`,
/// padded with zeros.
fn untimed(geometry: Geometry, data: &[u8], offset: impl Fn(usize) -> usize) -> DiskImage {
    let mut records = Vec::with_capacity(usize::from(geometry.sectors));
    let mut stored = Vec::new();
    for sector in 1..=geometry.sectors {
        let len = geometry.sector_len(sector);
        let at = offset(usize::from(sector - 1));
        let mut bytes = vec![0; usize::from(len)];
        let tail = data.get(at..).unwrap_or_default();
        let present = tail.len().min(bytes.len());
        bytes[..present].copy_from_slice(&tail[..present]);
        records.push(Record {
            sector,
            angle: None,
            mfm: geometry.mfm,
            size: len,
            status: STATUS_GOOD,
            weak: None,
            offset: stored.len(),
            len: bytes.len(),
        });
        stored.extend_from_slice(&bytes);
    }
    DiskImage {
        geometry,
        records,
        data: stored,
    }
}

fn parse_atr(bytes: &[u8]) -> Result<DiskImage, MediaError> {
    let (header, data) = bytes.split_at_checked(16).ok_or(MediaError::Truncated)?;
    let paragraphs = u16::from_le_bytes([header[2], header[3]]);
    let size = u16::from_le_bytes([header[4], header[5]]);
    if size == 0 || size > 8192 {
        return Err(MediaError::BadSectorSize);
    }
    let len = data.len();
    let sector = usize::from(size);

    // Offsets: `boot` leading sectors every `stride` bytes, then the rest
    // from `rest`.
    let (boot, stride, rest, count) = if size > 256 {
        (0, 0, 0, len.div_ceil(sector))
    } else if len < 3 * 128 {
        let whole = len / 128;
        let partial = usize::from(len % 128 != 0);
        (whole, 128, whole * 128, whole + partial)
    } else {
        let full = size == 256 && paragraphs % 16 == 0;
        let packed = full
            && len >= 656
            && data[144..272].iter().any(|&b| b != 0)
            && data[528..656].iter().all(|&b| b == 0);
        let stride = if full && !packed { 256 } else { 128 };
        let rest = if full { 768 } else { 3 * 128 };
        let count = if len >= rest {
            3 + (len - rest).div_ceil(sector)
        } else {
            len.div_ceil(stride).min(3)
        };
        (3, stride, rest, count)
    };

    let count = u16::try_from(count).map_err(|_| MediaError::TooLarge)?;
    let boot_sectors = if size > 256 {
        0
    } else {
        u8::try_from(boot.min(usize::from(count))).unwrap_or(3)
    };
    let geometry = Geometry::untimed(size, count, boot_sectors);
    Ok(untimed(geometry, data, |index| {
        if index < boot {
            index * stride
        } else {
            rest + (index - boot) * sector
        }
    }))
}

fn parse_xfd(bytes: &[u8]) -> Result<DiskImage, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Empty);
    }
    let len = bytes.len();
    let size: u16 = if len % 256 == 0 && len >= 720 * 256 {
        256
    } else {
        128
    };
    let slot = usize::from(size);
    let count = u16::try_from(len / slot).map_err(|_| MediaError::TooLarge)?;
    let boot = u8::try_from(count.min(3)).unwrap_or(3);
    let geometry = Geometry::untimed(size, count, boot);
    Ok(untimed(geometry, bytes, |index| index * slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atr(size: u16, paragraphs: u16, data: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 16];
        file[..2].copy_from_slice(&[0x96, 0x02]);
        file[2..4].copy_from_slice(&paragraphs.to_le_bytes());
        file[4..6].copy_from_slice(&size.to_le_bytes());
        file.extend_from_slice(data);
        file
    }

    /// Every 128-byte run holds its own number, counted from 1.
    fn numbered(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| u8::try_from((i / 128 + 1) % 251).unwrap())
            .collect()
    }

    fn first_bytes(disk: &DiskImage, sector: u16) -> (u8, usize) {
        let copy = disk.copies(sector).next().unwrap();
        (copy.data[0], copy.data.len())
    }

    #[test]
    fn detection_order() {
        let kind = |bytes: &[u8], ext| detect(bytes, Some(ext));
        assert_eq!(kind(&[0x96, 0x02], "XFD"), Ok(MediaKind::Xfd));
        assert_eq!(kind(&[0xff, 0xff], "atr"), Ok(MediaKind::Xex));
        assert_eq!(kind(b"AT8X", "atr"), Ok(MediaKind::Atx));
        assert_eq!(kind(&[0x96, 0x02], "bin"), Ok(MediaKind::Atr));
        assert_eq!(kind(b"FUJI", "atr"), Ok(MediaKind::Cas));
        assert_eq!(kind(&[0, 0], "Obx"), Ok(MediaKind::Xex));
        assert_eq!(kind(&[0; 256], "atr"), Ok(MediaKind::Xfd));
        assert_eq!(kind(&[0; 100], "atr"), Err(MediaError::Unrecognised));
        assert_eq!(detect(&[0; 128], None), Err(MediaError::Unrecognised));
        assert_eq!(parse_disk(b"AT8X", None), Err(MediaError::Truncated));
    }

    #[test]
    fn single_density_atr_pads_a_partial_sector() {
        let disk = parse_disk(&atr(128, 0, &numbered(720 * 128 - 100)), None).unwrap();
        let geometry = disk.geometry();
        assert_eq!(
            (
                geometry.sectors,
                geometry.sectors_per_track,
                geometry.sides,
                geometry.tracks,
                geometry.mfm,
                geometry.boot_sectors
            ),
            (720, 18, 1, 40, false, 3)
        );
        let last = disk.copies(720).next().unwrap();
        assert_eq!((last.data.len(), last.data[127]), (128, 0));
        assert_eq!(last.status, STATUS_GOOD);
        assert_eq!(disk.copies(721).count(), 0);
        assert_eq!(disk.copies(0).count(), 0);
    }

    #[test]
    fn double_density_boot_layouts() {
        // Short boot sectors: sector 4 starts at data byte 384.
        let data = numbered(384 + 717 * 256);
        let paragraphs = u16::try_from(data.len() / 16).unwrap();
        let disk = parse_disk(&atr(256, paragraphs, &data), None).unwrap();
        assert_eq!(disk.geometry().sectors, 720);
        assert_eq!(first_bytes(&disk, 2), (2, 128));
        assert_eq!(first_bytes(&disk, 4), (4, 256));

        // Full slots: sector 2 at 256, sector 4 at 768.
        let data = numbered(720 * 256);
        let disk = parse_disk(&atr(256, 11_520, &data), None).unwrap();
        assert_eq!(disk.geometry().sectors, 720);
        assert_eq!(first_bytes(&disk, 2), (3, 128));
        assert_eq!(first_bytes(&disk, 4), (7, 256));

        // Packed: bytes 144..272 used and 528..656 blank.
        let mut data = numbered(720 * 256);
        data[528..656].fill(0);
        let disk = parse_disk(&atr(256, 11_520, &data), None).unwrap();
        assert_eq!(first_bytes(&disk, 2), (2, 128));
        assert_eq!(first_bytes(&disk, 3), (3, 128));
        assert_eq!(first_bytes(&disk, 4), (7, 256));
    }

    #[test]
    fn short_atr_and_errors() {
        let disk = parse_disk(&atr(256, 0, &numbered(300)), None).unwrap();
        assert_eq!(disk.geometry().boot_sectors, 2);
        assert_eq!(disk.geometry().sectors, 3);
        assert_eq!(first_bytes(&disk, 3), (3, 256));
        let empty = parse_disk(&atr(128, 0, &[]), None).unwrap();
        assert_eq!(empty.geometry().sectors, 0);
        assert_eq!(parse_disk(&[0x96, 0x02], None), Err(MediaError::Truncated));
        for size in [0, 8193] {
            assert_eq!(
                parse_disk(&atr(size, 0, &[]), None),
                Err(MediaError::BadSectorSize)
            );
        }
        assert_eq!(
            parse_disk(&atr(128, 0, &vec![0; 65_536 * 128]), None),
            Err(MediaError::TooLarge)
        );
        let large = parse_disk(&atr(512, 0, &numbered(720 * 512)), None).unwrap();
        assert_eq!(large.geometry().boot_sectors, 0);
        assert_eq!(first_bytes(&large, 2), (5, 512));
    }

    #[test]
    fn xfd_densities() {
        let single = parse_disk(&numbered(1040 * 128 + 5), Some("xfd")).unwrap();
        assert_eq!(single.geometry().sectors, 1040);
        assert_eq!(single.geometry().sectors_per_track, 26);
        assert!(single.geometry().mfm);
        let double = parse_disk(&numbered(720 * 256), Some("xfd")).unwrap();
        assert_eq!(double.geometry().sector_size, 256);
        assert_eq!(first_bytes(&double, 2), (3, 128));
        assert_eq!(first_bytes(&double, 4), (7, 256));
        assert_eq!(parse_disk(&[], Some("xfd")), Err(MediaError::Empty));
    }
}
