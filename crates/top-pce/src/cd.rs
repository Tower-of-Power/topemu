// SPDX-License-Identifier: MPL-2.0
//! # PC Engine CD-ROM² interface (NEC CD controller, OKI MSM5205)
//!
//! **Used in:** PC Engine Interface Unit and TurboGrafx-CD dock, Super CD-ROM²
//! add-on, Duo family, and compatible combinations with System Cards, Arcade
//! Cards and Games Express firmware. LD-ROM² adds a separate interface.
//!
//! ## Overview
//!
//! The `HuC6280` reads a byte-wide SCSI-style target through the CD interface.
//! The drive supplies 2,048-byte data sectors or 588 stereo PCM frames per
//! audio sector. The interface also supplies CD work RAM, gated battery RAM
//! and 64 KiB of dedicated sample DRAM. The sample DRAM sits behind a CPU
//! port and a drive DMA path and feeds a 4-bit MSM5205 decoder. CD-DA and
//! mono ADPCM mix with the console's stereo PSG. The digital reference uses
//! a 21,477,270 Hz master clock and services the interface every three master
//! clocks, including while the CPU is in low-speed mode. \[1]\[2]\[3]\[8]
//!
//! ## Register map
//!
//! All I/O addresses below are offsets in physical bank `$FF`, independent of
//! which CPU page maps that bank. The base CD decode uses `$1800..$180F`.
//! Holes return `$FF` and ignore writes in Mesen2. Mednafen decodes the low
//! nibble much more broadly. Use the exact base addresses, the Super
//! signatures in §10 and the Arcade Card decode in §11. See U-1660. \[1]\[5]\[8]
//!
//! | Offset | Read | Write |
//! |---|---|---|
//! | `$1800` | D7 BSY, D6 REQ, D5 MSG, D4 C/D, D3 I/O, D2:D0 zero | Any byte pulses SEL. |
//! | `$1801` | Target byte in Data In, Status or Message In. Host byte otherwise. | Set host data byte, all eight bits. |
//! | `$1802` | D7 live ACK, D6:D0 mask latch | D7 ACK, D6 data, D5 status/message, D4 subcode, D3 ADPCM end, D2 ADPCM half. D1:D0 latch with no IRQ source. |
//! | `$1803` | D6:D2 source flags matching the mask. D1 is 1 for left, 0 for right. D7 and D0 zero. Read locks BRAM. | Ignored. |
//! | `$1804` | D3:D0 latch, D7:D4 zero | D1 drive reset, D3/D2/D0 latch with unknown function, D7:D4 ignored. |
//! | `$1805` | Latched CD-DA sample bits 7:0 | Any write attempts to switch channel and latch a sample. |
//! | `$1806` | Latched CD-DA sample bits 15:8 | Ignored. |
//! | `$1807` | Current raw subcode symbol, clears D4 IRQ | D7=1 unlocks BRAM, D7=0 locks it. D6:D0 ignored. |
//! | `$1808` | Bus data, with auto-ACK during Data In with REQ high | ADPCM address latch bits 7:0. |
//! | `$1809` | Zero | ADPCM address latch bits 15:8. |
//! | `$180A` | Previous ADPCM read latch, starts a new read | Schedule a byte write to sample RAM. |
//! | `$180B` | DMA control latch | D0 current block, D1 armed across blocks. D7:D2 latch without effect. |
//! | `$180C` | D7 sample RAM read pending, D3 playing, D2 write pending, D0 end, other bits zero | Ignored. |
//! | `$180D` | ADPCM control latch | D7 reset, D6 stop at length zero, D5 play, D4 length latch, D3 read pointer strobe, D2 read bias select, D1 write pointer strobe, D0 write bias select. |
//! | `$180E` | Rate latch | D3:D0 rate, D7:D4 readback only. |
//! | `$180F` | Fader latch | D3 enable, D2 fast, D1 selects ADPCM when set or CD-DA when clear. D7:D4 and D0 readback only. |
//!
//! Map confidence is consensus for the common bus signals, ACK, ADPCM
//! status and address/control roles. Readbacks, subcode and side effects
//! above follow Mesen2 where divergent. Debug peeks must leave these latches,
//! handshakes, RAM gates, pointers and pending IRQs undisturbed. \[1]\[2]\[3]\[5]
//!
//! ## Behaviour and quirks
//!
//! ### 1. Bus phases and timing
//!
//! | Phase | BSY | MSG | C/D | I/O | REQ on entry |
//! |---|---|---|---|---|---|
//! | Bus Free | 0 | 0 | 0 | 0 | 0 |
//! | Command | 1 | 0 | 1 | 0 | 1 |
//! | Busy (audio operation) | 1 | 0 | 0 | 0 | 0 |
//! | Data In | 1 | 0 | 0 | 1 | 0, then 1 when a byte is presented |
//! | Status | 1 | 0 | 1 | 1 | 1 |
//! | Message In | 1 | 1 | 1 | 1 | 1 |
//!
//! `REQ↑ → ACK↑ → REQ↓ → ACK↓` transfers one byte. Software writes
//! `$1801` before asserting ACK in Command. The target presents read data
//! before raising REQ in input phases. A read of `$1801` leaves REQ intact.
//! The `$1808` data path samples the byte first and asserts ACK for 21
//! master clocks. It triggers only when REQ and I/O are high and C/D low.
//! Status and Message In use manual ACK. Dropping ACK after the single
//! message byte returns to Bus Free. The command set below exposes the
//! host-to-target Command phase and the three target-to-host phases.
//! Data Out, Message Out and ATN have no guest-visible entry in this set.
//! Confidence: consensus for the handshake, single-source (Mesen2) for
//! selection and timings. Mednafen's auto-ACK is 45 master clocks. \[1]\[3]\[5]\[6]
//!
//! | Trigger | Reference delay and result |
//! |---|---|
//! | SEL outside Data In | 25,000 service ticks, 75,000 master clocks, then Command. |
//! | SEL in Data In | Enter Good Status immediately and replace the pending response with eight zero bytes. After the status handshake, the first seven are requested in Status and the eighth in Message In. Schedule Command after 300,000 service ticks (900,000 clocks). Taking another phase transition cancels that pending phase event in Mesen2. |
//! | ACK falls for a non-final command byte | 1,000 service ticks (3,000 clocks) before REQ for the next byte. |
//! | ACK falls for a final command byte | Dispatch immediately. The command can set the next phase or schedule it. |
//! | Next available Data In byte | Present when both REQ and ACK are low, with no added byte delay. |
//! | Final Data In byte and no sector remaining | 1,000 ticks (3,000 clocks) from ACK falling to Good Status. |
//! | Status ACK falls | Message In immediately, normally byte `$00`. |
//! | Message ACK falls | Bus Free immediately. |
//!
//! The service-tick counts above are approximations, distinct from the ACK
//! pulse and sector timers measured in master clocks. Mesen2 services ACK
//! expiry, the scheduled phase/REQ event and then the sector event, before
//! settling signal changes. ADPCM (including DMA) runs after the bus, then
//! CD-DA/subcode. SEL during Data In and drive reset details need captures
//! across variants (U-1660). Entering Command cancels an outstanding sector
//! load timer. \[2]\[3]
//!
//! ### 2. IRQ, reset and the sample latch
//!
//! Assert CPU IRQ2 when the bitwise AND of the `$1802` enable latch,
//! the active sources in `$1803` and the bitmask `$7C` is nonzero. An
//! enable write updates the line immediately and preserves source flags. In the
//! Mesen2 model, bus-phase IRQ flags refresh on phase transition and drive
//! reset. BSY+REQ+I/O sets D5 for C/D high or D6 for C/D low. A refresh
//! without that combination clears both. A same-phase byte handshake leaves
//! the flags alone. A sector READ enters Data In before its first REQ, so
//! D6 remains clear on this initial phase transition. Mednafen raises
//! D6 when a sector reaches its FIFO and clears it when drained.
//! Mednafen also clears D5/D6 on SEL, and reports completion independently
//! from the Status and Message In phases. See U-1661. \[1]\[3]\[5]\[6]
//!
//! A drive reset via `$1804.D1` aborts command/data, clears both bus byte
//! latches and the pending sector read, drops REQ/MSG/C/D/I/O/ACK, and stops
//! CD-DA. It selects Bus Free internally. Mesen2 leaves the BSY pin untouched
//! in its reset routine until the next phase transition. It clears D6:D4
//! in the IRQ **enable** latch and suppresses new flags while reset is held.
//! D5/D6 active flags clear through the bus refresh and active D4 still
//! clears on `$1807` read. Mednafen clears active D6:D4, keeping the mask.
//! For deterministic reset cancel old command deadlines and auto-ACK, and
//! preserve BRAM, CD RAM, sample RAM and fader state. ADPCM D2/D3 follow §8.
//! Confidence: single-source (Mesen2), with reset event cancellation a
//! TopEmu choice pending U-1660. \[1]\[2]\[3]\[5]
//!
//! Power-on sample latch is zero with left selected. An accepted write of
//! any byte to `$1805` toggles the channel first, then captures that channel's
//! signed 16-bit CD-DA sample before the fader. The first accepted write
//! therefore selects right. Ignore a subsequent write within 700 master
//! clocks. Reads neither re-latch nor toggle. Mednafen snapshots absolute
//! amplitudes after fading on a write to either `$1805` or `$1806`; reading
//! `$1803` toggles its selector. Confidence: single-source (Mesen2).
//! See U-1662. \[1]\[5]
//!
//! ### 3. Commands, status and sense
//!
//! Byte numbers in the command descriptor block (CDB) start with opcode
//! at byte 0. Unlisted parameters are ignored for the recognized commands.
//! A successful command ends with status `$00` and message `$00`. \[3]\[6]
//!
//! | Opcode | CDB size | Parameters and completion |
//! |---|---:|---|
//! | `$00` TEST UNIT READY | 6 | No parameters. Good after 150,000 service ticks (450,000 master clocks) with ready media. |
//! | `$03` REQUEST SENSE | 6 | No consumed parameters. Return 18 bytes then Good. The Mednafen fallback returns all 18 regardless of allocation byte 4. |
//! | `$08` READ(6) | 6 | 21-bit LBA, byte 1 D4:D0 followed by bytes 2 and 3, high byte first. Byte 4 is count, with zero meaning 256. Enter Data In immediately, then supply data with §4 timing. |
//! | `$D8` SET AUDIO START | 10 | Position below. Byte 1 zero seeks to pause, any nonzero value seeks to play. Busy until seek completion, then Good. |
//! | `$D9` SET AUDIO END | 10 | Position below, mode in byte 1. Modes 0/3 finish the command immediately. Modes 1/2 leave the bus Busy, with mode 2 issuing Good at the end. See §6. |
//! | `$DA` PAUSE | 10 | No parameters. Freeze audio position and return Good immediately. Mesen2 does this even when previously stopped. |
//! | `$DD` READ SUB-Q | 10 | No consumed parameters. Enter Data In after 1,000 service ticks and send 10 bytes from §5. |
//! | `$DE` GET DIRECTORY INFORMATION | 10 | Mode in byte 1, optional BCD track in byte 2. Enter Data In after 3,000 service ticks and send the four bytes in §5. |
//!
//! For `$D8/$D9` the two high bits in byte 9 choose position format.
//! `$00` uses unsigned binary LBA in bytes 3..5, high byte first. `$40`
//! uses BCD minute/second/frame in bytes 2..4, decoded to frames with
//! a subtraction of 150. `$80` reads a one-based BCD track from byte 2
//! and uses its INDEX 01 LBA. In the primary model exactly one beyond
//! the last track resolves to the last track's final sector, other invalid
//! tracks and the `$C0` format resolve to LBA zero. A start LBA outside
//! the disc returns Good without starting audio. \[3]\[8]
//!
//! Mesen2 falls through to immediate Good after the first command byte for
//! unimplemented commands, including REQUEST SENSE. It also returns Good
//! for an out-of-range initial READ LBA, and leaves unrecognized TOC modes
//! in Command without requesting another byte. For REQUEST SENSE and media
//! states missing from the primary oracle, use Mednafen `pce` semantics.
//! These are the byte layouts and error cases to preserve (single-source
//! Mednafen). Keep the primary profile's documented behaviour on its covered
//! ready-media paths. \[3]\[6]
//!
//! - Sense data are zero-filled except byte 0 `$70`, byte 2 sense key,
//!   byte 7 `$0A`, byte 12 ASC, byte 13 ASCQ and byte 14 FRU. Copy the
//!   pending record and clear it when REQUEST SENSE is accepted. Initial
//!   sense key, ASC, ASCQ and FRU are zero.
//! - Error status on the NEC bus is byte `$01`, then message `$00`.
//!   Check media in order on medium-dependent commands (all listed
//!   commands except REQUEST SENSE): tray open `02/0D`, closed with no
//!   disc `02/0B`, disc changed `06/28` once after insertion. Values
//!   are key/ASC in hex. ASCQ and FRU are zero unless specified.
//! - Secondary error mapping for diagnostic comparison: unsupported
//!   opcode `05/20` after the CDB, start/read beyond volume `05/25`
//!   for READ, initial audio track on a data read `03/1D`, image read
//!   failure `05/00`, uncorrectable raw-sector payload `03/11/05`
//!   (third byte ASCQ), invalid TOC track encoding `05/22`, pause when
//!   stopped `05/2C`. Mednafen's PCE table has no standard SEEK opcode.
//!   Its general CDB framing by high opcode nibble is six bytes for 0/1,
//!   twelve for A/B, and ten for the rest. The primary model uses only
//!   the supported sizes and one-byte fallback above. Error/media model
//!   differences are tracked in U-1663. \[3]\[6]
//!
//! ### 4. Mechanical seek and sector delivery
//!
//! Seek from the drive's current sector (CD-DA position unless its state
//! is Inactive). CD-DA and READ use the same distance model. The Mesen2
//! model comes from measured drive work by Dave Shadoff. The fitted timings
//! and bounds below are the reference contract, with hardware variation
//! tracked in U-1664. Each revolution band begins just after the previous
//! band's inclusive last LBA. The first band starts at zero. \[3]\[4]\[10]
//!
//! | Sectors per turn | Inclusive last LBA | Milliseconds per turn |
//! |---:|---:|---:|
//! | 10 | 12572 | 133.47 |
//! | 11 | 30244 | 146.82 |
//! | 12 | 49523 | 160.17 |
//! | 13 | 70408 | 173.51 |
//! | 14 | 92900 | 186.86 |
//! | 15 | 116998 | 200.21 |
//! | 16 | 142703 | 213.56 |
//! | 17 | 170014 | 226.90 |
//! | 18 | 198932 | 240.25 |
//! | 19 | 229456 | 253.60 |
//! | 20 | 261587 | 266.95 |
//! | 21 | 295324 | 280.29 |
//! | 22 | 330668 | 293.64 |
//! | 23 | 333012 | 306.99 |
//!
//! Let `d` be the absolute LBA difference. Estimate the number of turns
//! `t` by dividing that distance by sectors per turn within a single band.
//! For a cross-band seek, divide the source-to-outgoing-edge and
//! incoming-edge-to-target distances by their respective sectors per turn,
//! and add 1606.48 for each full intervening band. Each partial-band integer
//! quotient truncates before summation. A position beyond the table uses
//! band 10 (its sectors-per-turn label) in Mesen2. Let `h` be half the
//! destination band's turn time. Take the first applicable row.
//!
//! | Condition | Seek time in milliseconds before truncation |
//! |---|---|
//! | d < 2 | 150 |
//! | d < 5 | 150 + h |
//! | t <= 80 | 300 + h |
//! | t <= 160 | 366 + h |
//! | t <= 644 | 366 + h + (t - 161) × 16.66 / 80 |
//! | Otherwise | 800 + (t - 644) × 16.66 / 195 |
//!
//! Truncate to whole milliseconds, then convert to whole master clocks.
//! On READ, mark audio Inactive and wait seek time plus one sector period.
//! The sector period is 286,363 master clocks before service rounding
//! (75 sectors/s, 153,600 bytes/s). Stage one 2,048-byte payload at a time.
//! For Mode 1 raw frames the payload starts at byte 16, cooked frames start
//! at byte 0. A Mode 2 Form 1 raw payload starts at byte 24 (Mednafen
//! fallback where supported by the media layer). Mesen2 synthesizes zero
//! payload for an unmapped sector or failed chunk read. Its reads starting
//! on an audio track copy the first 2,048 raw bytes; Mednafen responds
//! with Not Data Track. On enqueue, advance the LBA modulo 2²¹ and
//! decrement remaining sectors. The data latch holds the first byte out
//! of the queue, so the queue can be empty before the final ACK. If the
//! next sector is due while queue bytes remain, retry the same LBA after
//! 290 ms, repeating that delay on further overruns. Mednafen's defaults
//! are 126,000 bytes/s, three sector periods of startup, and one period
//! per retry. Confidence: single-source (Mesen2) except where noted. \[3]\[6]\[8]
//!
//! ### 5. TOC, Sub-Q and raw subcode
//!
//! MSF fields are three packed-BCD bytes in minute/second/frame order.
//! There are 75 frames per second. For TOC, absolute time is LBA + 150.
//! Track positions are INDEX 01 and lead-out is the first LBA beyond the
//! program area. In the primary profile TOC command `$DE` returns:
//!
//! | Mode | Bytes 0..3 |
//! |---|---|
//! | `$00` | `01`, last track (BCD), `00 00` |
//! | `$01` | Lead-out absolute MSF, `00` |
//! | `$02` | Track start absolute MSF, control byte (`04` data, `00` audio/lead-out). Track zero selects track 1. Any number beyond last, including raw `$AA`, selects lead-out. |
//!
//! Mednafen mode 0/1 lengths are two and three bytes respectively. It
//! returns the full TOC control nibble for mode 2 and explicitly recognizes
//! `$AA` as lead-out. Confidence: single-source (Mesen2) for length and
//! fallback, consensus for the common fields. See U-1665. \[3]\[7]\[8]
//!
//! `$DD` returns the following ten bytes at the position sampled when
//! the command is accepted. Relative time is from the current track's
//! INDEX 01. The primary model's so-called absolute field here encodes
//! the current LBA directly, with zero bias. For example LBA 0 on track 1
//! is `00:00:00` here and `00:02:00` in the TOC. \[3]\[8]
//!
//! | Byte(s) | Meaning |
//! |---|---|
//! | 0 | Playing `00`, Inactive (data read/initial state) `01`, Paused `02`, Stopped `03`. |
//! | 1 | Control high nibble, ADR low nibble. Primary synthesized value `01` for audio, `41` for data. |
//! | 2 | One-based BCD track, or zero when there is no enclosing track. |
//! | 3 | Index `01` in the primary synthesized response. |
//! | 4..6 | Relative MSF, zero if no enclosing track. |
//! | 7..9 | Absolute MSF as defined for `$DD` above. |
//!
//! The Mednafen reply instead uses zero for byte 1 and the most recent
//! valid position Q frame for track/index and time. Raw position Q is
//! control/ADR, track, index, relative MSF, zero, absolute MSF, and two CRC
//! bytes. Mednafen drops that zero and both CRC bytes. Its normal absolute
//! Q time includes the 150-frame bias. Confidence: single-source (Mesen2)
//! for synthetic Sub-Q and Mednafen for its comparison path. \[3]\[6]\[7]
//!
//! Raw subcode read at `$1807` is independent of `$DD`. Each sector has
//! 98 symbols: sync `00`, sync `80`, then 96 symbols with P through W
//! in bits 7 through 0. On each sixth CD-DA sample-clock tick, set IRQ
//! D4 and advance the symbol cursor modulo 98, even while paused, stopped,
//! idle or seeking. Initial cursor is zero, with current and next subcode
//! sectors zero. On wrap outside a seek promote the previously queued
//! sector and queue the current drive sector. During seek, keep the old
//! sector, effectively repeating it through the seek and the pipeline
//! after it. Read the current byte without advancing the cursor, clearing
//! the IRQ on every read. With missing source symbols return zero.
//! Mednafen supplies a 16-byte FIFO during playback, with P masked in
//! ordinary symbols, and clears D4 on empty. Confidence: single-source
//! (Mesen2). See U-1665. \[1]\[4]\[5]\[6]\[8]
//!
//! The CD audio and transfer notes (§6–9 and §13) continue in `cd/audio.rs`.
//! The memory, Arcade Card and media notes (§10–12) continue in `cd/board.rs`.
//!
//! ## Known unknowns
//!
//! - U-1660: address mirrors, SEL re-selection, reset pins and phase delay calibration.
//! - U-1661: IRQ source clearing and sector-ready trigger.
//! - U-1662: CD-DA meter latch, selector and minimum re-latch interval.
//! - U-1663: sense/error, tray-change and unsupported command behaviour on drives.
//! - U-1664: seek fit and overrun retry across mechanisms.
//! - U-1665: TOC reply widths, Q bias, pregaps and raw subcode buffering.
//! - U-1666: CD-DA endpoint, command completion and playback filtering.
//! - U-1667: fader target, curve and repeat-write behaviour on real boards.
//! - U-1668: ADPCM RAM arbitration, count boundaries and rate phase.
//! - U-1669: DMA arming and end-of-block clearing.
//! - U-1670: Super signature decode and onboard enable on each provider.
//! - U-1671: BRAM default lock, D7=0, read multiplex and format revisions.
//! - U-1672: Arcade reserved registers, control D2, and ALU readback.
//! - U-1673: Games Express pressings, hardware combinations and boot results.
//! - U-1674: normalized output mix and analog response by board revision.
//!
//! ## References and provenance
//!
//! Mesen2 `20ba206cef5ba207c21203176d02cb9f43dda9fb` is the primary
//! digital model. Mednafen `pce` (Beetle PCE Accuracy fork)
//! `974fe085a9842be2069afc95beaf469a90e9ae44` supplies coverage for
//! paths absent from the primary. Sources were inspected for research.
//! This spec contains original descriptions, derived decoder values and
//! observed interface facts. Whoever read the sources may also implement it.
//! Firmware was verified by digest in memory.
//!
//! 1. [Mesen2 CD interface and Arcade Card][mesen]:
//!    `Core/PCE/CdRom/PceCdRom.cpp:17–56,76–141,143–295`,
//!    `Core/PCE/CdRom/PceArcadeCard.cpp:9–22,29–249`,
//!    `Core/PCE/PceTypes.h:280–348,356–395`.
//! 2. [Mesen2 ADPCM and device service][mesen]:
//!    `Core/PCE/CdRom/PceAdpcm.cpp:16–114,117–232,234–357`,
//!    `Core/PCE/CdRom/PceAdpcm.h:25–89`,
//!    `Core/PCE/CdRom/PceCdRom.h:51–60`,
//!    `Core/PCE/PceConstants.h:7`, `Core/PCE/PceMemoryManager.cpp:183–205`.
//! 3. [Mesen2 drive bus][mesen]:
//!    `Core/PCE/CdRom/PceScsiBus.cpp:25–150,152–181,197–473,475–640`,
//!    `Core/PCE/CdRom/PceScsiBus.h:13–57,133–138`.
//! 4. [Mesen2 CD-DA, fader and seek][mesen]:
//!    `Core/PCE/CdRom/PceCdAudioPlayer.cpp:19–114`,
//!    `Core/PCE/CdRom/PceCdAudioPlayer.h:35–78`,
//!    `Core/PCE/CdRom/PceAudioFader.cpp:11–35`,
//!    `Core/PCE/CdRom/PceCdSeekDelay.h:16–77`.
//! 5. [Mednafen PCE adapter, card, Arcade and mix][mednafen]:
//!    `mednafen/pce/pcecd.cpp:169–184,321–442,451–829,907–952,993–1095`,
//!    `mednafen/pce/pce.cpp:228–252`,
//!    `mednafen/pce/huc.cpp:30,128–144,230–244,329–357,414–428`,
//!    `mednafen/hw_misc/arcade_card/arcade_card.cpp:27–225`.
//! 6. [Mednafen drive][mednafen]:
//!    `mednafen/cdrom/scsicd.cpp:159–169,311–370,376–518,867–964,982–1015,1040–1165,1227–1241,1284–1348,1381–1557`.
//! 7. [Mednafen PC Engine commands and Games Express detection][mednafen]:
//!    `mednafen/cdrom/scsicd-pce-commands.inc:6–253`,
//!    `mednafen/cdrom/CDUtility.h:124–136`,
//!    `mednafen/pce/pce.cpp:374–412,441–459`.
//! 8. [Mesen2 disc reader, firmware, mapper and PSG][mesen]:
//!    `Core/Shared/CdReader.h:19–36,89–174`,
//!    `Core/Shared/CdReader.cpp:233–280,301–327`,
//!    `Core/Shared/FirmwareHelper.h:330–366`,
//!    `Core/PCE/PceConsole.cpp:55–71,106–117,151–164`,
//!    `Core/PCE/PceMemoryManager.cpp:41–56,142–158,236–259,289–305,333–340`,
//!    `Core/PCE/PcePsg.cpp:130–149`.
//! 9. [Mednafen MSM5205 decoder][mednafen]:
//!    `mednafen/sound/okiadpcm.h:34–113`, `mednafen/pce/pcecd.cpp:944–958`.
//! 10. [Dave Shadoff, PCE CD seek measurements and fit][seek],
//!     `7b9a70702d2f5422b924ee3cf7d42ff3ae5436ad`.
//! 11. [Dialogic ADPCM Algorithm][dialogic], pp. 5–7, and
//!     [US5388146A][patent], section J citing OKI Application Note 84-2,
//!     for the step law and delta weights. [OKI MSM5205 data book][oki],
//!     pp. 44–49, for decoder mode, clock and conversion characteristics.
//! 12. [ares PC Engine][ares], `99a40a48677075c4b6b120ef69c656fe48fbed98`:
//!     `ares/pce/pcd/pcd.cpp:45–76,202–216`,
//!     `ares/pce/pcd/io.cpp:1–40,155–160`,
//!     `ares/pce/cartridge/board/super-system-card.cpp:30–59`,
//!     `ares/pce/cartridge/board/arcade-card-pro.cpp:33–176`,
//!     `ares/pce/cartridge/board/arcade-card-duo.cpp:30–157`,
//!     `ares/pce/cartridge/board/games-express.cpp:1–30`,
//!     `mia/medium/pc-engine.cpp:111–128`, `mia/medium/pc-engine-cd.cpp:42–64`.
//! 13. [MAME PC Engine][mame], `83e7f7b5b91124bb5ce351468b944e8415277726`:
//!     `src/devices/bus/pce/pce_scdsys.cpp:53–97`,
//!     `src/mame/nec/pce_cd.cpp:105–111,245–253,1297–1316,1350–1364`.
//! 14. [Geargrafx][geargrafx], `9e871983493275a77c56829a33d432d940e18f39`:
//!     `src/cdrom.cpp:131–228`, `src/memory.h:162`,
//!     `src/scsi_controller.cpp:503–510,589–630,726–809`.
//! 15. `RGalland`, [IFU-30 fader and mixer reconstruction][ifu-audio] and
//!     [ADPCM conditioning][ifu-adpcm], including the IC115–117 calculations.
//! 16. Board-Folk/Cosam, [Duo PWA-3285-A schematic][duo], rev. 1.3.1,
//!     interface and interface memory sheets, and [`HuC` Super CD-ROM²][supercd].
//! 17. [`HuC` Arcade Card register notes][arcade].
//! 18. [`RetroAchievements`, Game Identification Methods by Console][disc-id],
//!     PC Engine CD section. The Games Express BIOS hashes are local
//!     SHA-1 of the 16 KiB and 32 KiB unheadered images, with content
//!     matched to the published ares SHA-256 rows in \[12].
//!
//! [mesen]: https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb
//! [mednafen]: https://github.com/libretro/beetle-pce-libretro/tree/974fe085a9842be2069afc95beaf469a90e9ae44
//! [seek]: https://github.com/pce-devel/PCECD_seek/tree/7b9a70702d2f5422b924ee3cf7d42ff3ae5436ad
//! [dialogic]: https://people.ece.cornell.edu/land/courses/ece4760/Speech/adpcm.pdf
//! [patent]: https://patents.google.com/patent/US5388146A/en
//! [oki]: https://bitsavers.trailing-edge.com/components/oki/_dataBooks/1994_OKI_Voice_Synthesis_ICs.pdf#page=44
//! [ares]: https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98
//! [mame]: https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726
//! [geargrafx]: https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39
//! [ifu-audio]: https://github.com/rgalland/PC-Engine_IFU-30_Schematics/wiki/Audio-Fading,-Mixing-and-Amplification
//! [ifu-adpcm]: https://github.com/rgalland/PC-Engine_IFU-30_Schematics/wiki/ADPCM-Amplification
//! [duo]: https://consolemods.org/wiki/images/0/09/Pc_engine_duo_schematics.pdf#page=6
//! [supercd]: https://github.com/pce-devel/huc/wiki/Super-CD%C2%B7ROM%C2%B2
//! [arcade]: https://github.com/pce-devel/huc/wiki/Arcade-Card
//! [disc-id]: https://docs.retroachievements.org/developer-docs/game-identification

pub mod adpcm;
pub mod audio;
pub mod board;

/// CD-side DMA channels in ADPCM service order.
pub enum Channel {
    Adpcm,
}

mod playback;
mod transport;

pub use adpcm::AdpcmView;
pub use board::{
    ARCADE_PRO_FIRMWARE_SHA1, BRAM, BRAM_CHUNK, BRAM_LEN, BRAM_PATH, BRAM_START, BramState,
    CdBoard, CdBoot, CdUnit, FirmwareRole, GamesExpressHardwareError, NEC_PAC_BIOS_LEN, PORT_START,
    STAGED, SUPER_CHUNK, SUPER_END, SUPER_PATH, SUPER_RAM, SUPER_SIG, SUPER_START, SuperProvider,
    SuperRam, SuperState, WORK, medium, new_bram, peek_ram, write_ram,
};
pub use playback::PlayState;
pub use transport::{
    BusPhase, CHUNK, CommandRecord, DebugHistory, Drive, DriveState, PATH, Trace, TrayEvent,
};

/// One data sector staged for the guest at a reference tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SectorRecord {
    pub at: u64,
    pub lba: u32,
    pub readable: bool,
}

/// A bus phase observed at a reference tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhaseRecord {
    pub at: u64,
    pub phase: BusPhase,
}

/// Live READ transfer cursor and deadline. FIFO bytes exclude the bus latch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferView {
    pub next_lba: u32,
    pub remaining: u16,
    pub deadline: Option<u64>,
    pub fifo_bytes: u16,
}

/// A read-only CD panel snapshot. The current target byte is represented by
/// the register view and is distinct from the remaining FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdView {
    pub phase: BusPhase,
    pub registers: [u8; 16],
    pub play_state: PlayState,
    pub lba: u32,
    pub frame: u16,
    pub subcode_symbol: u8,
    pub tray_open: bool,
    pub disc: Option<u8>,
    pub bram_locked: bool,
}

#[cfg(test)]
mod tests;
