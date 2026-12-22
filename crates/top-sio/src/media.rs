// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit media images: ATR and XFD sector disks, ATX protected disks,
//! CAS cassette tapes and XEX executables.
//!
//! # Used in
//!
//! Atari 400/800/XL/XE/XEGS SIO peripherals (disk drive, cassette recorder) and
//! the executable loader that runs from a virtual disk. The formats are host
//! files, not hardware: nothing here depends on the console model or region.
//! Drive, recorder and bus behaviour belong to the crate root header, not to
//! this module.
//!
//! # Overview
//!
//! A parser turns a byte slice into a disk (sectors with controller status and
//! angular position), a tape (timed marks, spaces and bytes) or a program
//! (ordered segments). It never modifies the source bytes. All multi-byte
//! fields are little-endian. The crate root header owns the drive and recorder:
//! it consumes the sector copies and tape levels defined here, and it defines
//! sector placement for images without timing. The reference for every choice
//! is Altirra 4.40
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
//! The `fsk ` id ends in a space. `pwm*` chunks are turbo formats, implemented
//! in phase 4 of the M-A8 plan.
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
//! | `NotAtariExecutable` | XEX that is a SpartaDOS X relocatable or an MS-DOS/Windows program |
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
//!    geometries the placement is the one in the crate root header ("Sector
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
//! the bytes of a weak sector are behaviour of the crate root header ("Read").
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
//! 27. PWM (phase 4). `pwms` sets sample rate, edge (1 rising: first half is
//!     level 0; 2 falling: level 1) and bit order (0x04: most significant
//!     first). A `pwmc` record is `count` pulses of `width` samples, a `pwmd`
//!     bit is one pulse of its width, each pulse two equal halves. `pwml` is a
//!     list of alternating half-pulses starting at the edge level.
//!     The `pwm*` rate defaults to 2000 Hz before any `pwms`.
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
