// SPDX-License-Identifier: MPL-2.0
//! # Atari 810, 1050, US Doubler, XF551 and generic double-density disk drives
//!
//! # Used in
//!
//! Atari 400, 800, 600XL, 800XL, 65XE, 800XE, 130XE and XEGS, NTSC and PAL,
//! as `D1:` to `D4:` on SIO. Atari 810, Atari 1050, a generic double-density
//! drive, a 1050 with the US Doubler and the XF551.
//!
//! # Overview
//!
//! The wire protocol, the framing quirks 1-9 and the line timing are in
//! `top_sio`; image layouts are in `top_sio::media`. Quirk numbers are shared
//! with the `top_sio` header. A drive holds no CPU: it is a state machine over
//! a command, a head, a spinning angle and a one-frame buffer. All times are
//! in slots, using the same profile counts on NTSC and PAL (U-3320), and all
//! of it is savestate data.
//!
//! # Status frame
//!
//! ```text
//! Byte 0  drive status
//!   bit 2  last read, write or format failed, or had a bad sector number
//!   bit 3  disk is write protected
//!   bit 4  spindle motor running
//!   bit 5  sectors of 256 bytes or more
//!   bit 6  two sides
//!   bit 7  26 sectors per track (enhanced density)
//!   bits 0-1  always 0 (U-3322)
//! Byte 1  floppy controller status of the last sector access, active low
//!   bit 1  data request pending    bit 4  record not found
//!   bit 2  lost data (long)        bit 5  deleted / user data mark
//!   bit 3  CRC error               bit 6  write protected
//!   bit 0  busy                    bit 7  drive not ready
//! Byte 2  format timeout in 64-frame units: $E0 (XF551: $FE)
//! Byte 3  $00
//! ```
//!
//! Single-source (Altirra) \[2 `disk.cpp:1071-1126`], consistent with the
//! manual's layout \[1 p.278].
//!
//! # Drive profiles
//!
//! Timings in machine cycles; single-source (Altirra) \[3]. `T` is the drive's
//! transmit bit cell, `B` the byte period from one start bit to the next while
//! it streams.
//!
//! ```text
//!                         810    1050  generic DD  US Doubler   XF551
//! T                        93      91       93          95        93
//! B                       949     983      949         956       934
//! T / B high speed          -       -     45/451      34/394    45/451
//! high-speed index          -       -        -          10        16
//! A    COMMAND to ACK    1052     499     1052         499       499
//! Nf   NAK, from frame   1253     424     1253         424       424
//! Nc   NAK, from COMMAND  215     329      215         329       329
//! S    status delay       734     519      734         447      1987
//! P    percom delay         -       -      787         787      2076
//! Q    read to C/E       9192     483      215         483       483
//! G    C/E to data, high    -       -        0         132      2112
//! step per track         9486   36010     9486       36010     10739
//! head settle           17898   35795    17898       35795     35795
//! extra step inward        no     yes       no         yes       yes
//! motor idle off      5476704 12170453  5476704   12170453  12170453
//! revolution (R)       372869  372869   372869      372869    357955
//! retry style             810    1050      810        1050      1050
//! senses an empty drive    no     yes      yes         yes        no
//! waits out a long sector  no     yes       no         yes       yes
//! ```
//!
//! Commands accepted; anything else gets `NAK`:
//!
//! ```text
//! 810         $21 $50 $52 $53 $57
//! 1050        $21 $22 $50 $52 $53 $57
//! generic DD  $21 $22 $4E $4F $50 $52 $53 $57 $66, and $A1 $A2 $CE $CF $D0 $D2 $D3 $D7 $E6
//! US Doubler  $21 $22 $3F $4E $4F $50 $52 $53 $57 $66
//! XF551       $21 $22 $4E $4F $50 $52 $53 $57, and $A1 $A2 $CE $CF $D0 $D2 $D3 $D7
//! ```
//!
//! `$21` format, `$22` format enhanced, `$3F` get high-speed index, `$4E`
//! read and `$4F` write PERCOM block, `$50` put, `$52` read, `$53` status,
//! `$57` write with verify, `$66` format with a supplied skew.
//!
//! # Behaviour and quirks
//!
//! ## High speed
//!
//! 10. **High speed, US Doubler.** A command frame sent at the high rate
//!     (POKEY divisor 10) makes every byte of that command high speed. Divisor
//!     40 still works \[1 p.281]. The model listens at both rates and takes
//!     whichever frame is good. The `S`, `P` and `$3F` delays do not change
//!     with the rate (U-3337).
//! 11. **High speed by command bit 7 (XF551, generic).** The command frame and
//!     its `ACK`/`NAK` use 19,200 baud; a frame sent at the high rate gets no
//!     answer. Bit 7 of the command moves `Complete`/`Error`, both data frames
//!     and the `ACK`/`NAK` of a data frame to the high rate. `$A1`, `$A2`,
//!     `$CE`, `$CF`, `$D0`, `$D2`, `$D3`, `$D7` and `$E6` (generic only) are
//!     `$21`, `$22`, `$4E`, `$4F`, `$50`, `$52`, `$53`, `$57` and `$66` with
//!     that bit. One exception: on the XF551 `$A1` stays at 19,200
//!     \[2 `disk.cpp:508`, `816-865`, `2464-2470`]. A data frame follows the
//!     `Complete` slot after `G` cycles at high rate (quirk 9).
//!
//! ## Commands
//!
//! 12. **Status.** ACK; `C` slot at `t0 + A + B + (S - T)`; four bytes and the
//!     checksum follow back to back. No mechanical activity, and it does not
//!     start the motor. Byte 1 bit 7 is forced to 1 on profiles that cannot
//!     sense an empty drive (810, XF551). The others clear it while no disk is in
//!     the drive \[2 `disk.cpp:1084-1126`].
//! 13. **Controller status over time.** `$DF` at power-on (XF551 `$FF`), `$EF`
//!     after a disk change, then whatever the last sector access left (U-3323).
//! 14. **Sector numbers.** Read, put and write NAK sector 0 and numbers above
//!     the disk's sector count. With no disk, read NAKs above 720 and put and
//!     write NAK every number. Sectors 1..3 of a double-density disk transfer
//!     128 bytes in both directions \[1 p.280].
//! 15. **Read with no disk.** ACK, then `Error` and 128 bytes of whatever the
//!     buffer holds. Profiles that sense an empty drive send `E` at once; the 810
//!     and XF551 wait two revolutions first. Status byte 0 bit 2 sets and byte 1 becomes
//!     `(previous & $7F) | $32` \[2 `disk.cpp:1606-1635`].
//! 16. **PERCOM.** Read: `C` slot at `t0 + A + B + (P - T)`, then 12 bytes and
//!     checksum; the XF551 returns byte 1 (step rate) as 0 and byte 8 as 1.
//!     Write: command ACK, 12 bytes, data ACK, then the `C` slot 450 cycles
//!     after the data ACK slot ends; a rejected block gets `E` in the slot right
//!     after the data ACK. Rejected: zero tracks, zero sectors per track, sides
//!     byte above 1, more than 65,535 sectors, or a sector size other than 128,
//!     256, 512 or 8192. An accepted block is stored whole, sets controller
//!     status `$FF` and clears status bit 2. The XF551 accepts anything and
//!     rewrites it: sectors-per-track 26 means enhanced (26 sectors, MFM, 128
//!     bytes, one side); else size high byte 0 means single (18, FM, 128, one
//!     side); else double (18, MFM, 256, two sides if the sides byte is not 0).
//!     It forces 40 tracks, step rate 0, byte 8 to 1, byte 9 to `$41` and bytes
//!     10-11 to 0, and applies the density at once. US Doubler and generic
//!     drives apply it at the next format \[2 `disk.cpp:1961-2023`,
//!     `2708-2792`].
//! 17. **High-speed index.** `$3F`: ACK, `C` slot 450 cycles after the ACK slot
//!     ends, then one byte (the index) and checksum.
//!
//! PERCOM block order: tracks, step rate, sectors per track (big endian),
//! sides minus one, encoding (4 = MFM), sector size (big endian), `$FF` drive
//! present, three zero bytes. Defaults \[2 `disk.cpp:89-97`]:
//!
//! ```text
//! SD  28 01 00 12 00 00 00 80 FF 00 00 00
//! ED  28 01 00 1A 00 04 00 80 FF 00 00 00
//! DD  28 01 00 12 00 04 01 00 FF 00 00 00
//! ```
//!
//! ## Spindle and head
//!
//! 18. **Motor.** A command that needs the mechanism while the motor is off
//!     adds 894,886 cycles (0.5 s) of spin-up. The motor stops one idle period
//!     after the end of the last command that used it; a command that does not
//!     use it postpones a running deadline by its own length
//!     \[2 `disk.cpp:936-941`, `2794-2856`].
//! 19. **Angle.** The angle counts cycles modulo `R`, only while the motor runs
//!     (including spin-up). A stopped disk keeps its angle. The power-on angle
//!     is the session seed modulo `R` (U-3325).
//! 20. **Head position.** Power-on: the last track of the inserted disk on the
//!     810 (39 for 40 tracks, 0 when empty), track 0 elsewhere. Disk change:
//!     the last track. The 810 returns to the last track whenever
//!     its motor stops.
//! 21. **Sector positions.** An angle is a fraction of a revolution, and each
//!     drive multiplies it by its own `R`. A protected image gives each physical
//!     copy its angle. For an image without timing, sector index `i` of a track
//!     (0-based) sits at `slot[i] x spacing`, the same on every track:
//!
//! ```text
//! SD (18, 9:1)   spacing 0.0531456  slot 0 9 1 10 2 11 3 12 4 13 5 14 6 15 7 16 8 17
//! ED (26, 13:1)  spacing 0.036864   slot 0 13 1 14 2 15 3 16 4 17 5 18 6 19 7 20 8 21 9 22 10 23 11 24 12 25
//! DD (18, 15:1)  spacing 0.0525312  slot 0 15 12 9 6 3 1 16 13 10 7 4 2 17 14 11 8 5
//! ```
//!
//! At 288 rpm the spacings are 11.072, 7.680 and 10.944 ms; single-source (Altirra) \[4
//! `diskimage.cpp:105-131`, `3063-3082`, `3224-3232`], tables matching
//! \[1 p.292-293].
//!
//! ## Read
//!
//! 22. **Schedule.** ACK; the mechanical phase starts when the ACK slot ends, at
//!     `M = t0 + A + B`. The controller command is issued at
//!
//!     `F = M + 5756 + spin-up + seek`
//!
//!     with `track = (sector - 1) / sectors_per_track`, `n = |track - head|`,
//!     and `seek = 0` if `n = 0`, else `n x step + settle`, with one extra step
//!     when `track > head` on profiles that step inward twice
//!     \[2 `disk.cpp:1132-1222`].
//! 23. **Rotational wait.** At `F` the head angle is `h`. Among the physical
//!     sectors with the requested number, the one with the smallest
//!     `w = (angle - h) mod R` is found. Copies with a bad address field or (for
//!     reads) no data field or another density are skipped
//!     \[2 `disk.cpp:1255-1309`].
//! 24. **Result.** `C` or `E` slot at `F + w + r + Q`; data slots follow. Reading
//!     takes `r = (k x len + 64) / 128` cycles, `k` 14891 in FM and 7445 in
//!     MFM. `len` is the transfer length, or the physical length if longer on
//!     profiles that wait out a long sector, and the shorter of the two on the
//!     others \[2 `disk.cpp:1679-1688`, `2911-2924`].
//! 25. **Error decision.** After the retries, `E` if the status byte has bit 1,
//!     2, 3 or 5 clear, or no sector was found; the data is sent either way. A
//!     status with only bit 6 clear still completes with `C` but sets status
//!     byte 0 bit 2 \[2 `disk.cpp:1714-1732`].
//! 26. **Retries.** Any status other than `$FF` retries: four attempts on the
//!     810 retry style, two on the 1050 style. Each attempt picks its copy from
//!     the angle at that moment. Let `f` be a simulated revolution timeout:
//!     934,261 (810 style) or 842,983 (1050 style)
//!     \[2 `disk.cpp:1435-1545`].
//!     - Found with error, 810 style: attempts 1..3 take `w + R + r'`; attempt
//!       4 takes `w`, then `r + Q`.
//!     - Found with error, 1050 style: attempt 1 takes `w + r' + step + settle`;
//!       attempt 2 takes `w`, then `r + Q`.
//!     - In both styles `r'` is `r` with the disk's sector size as `len`.
//!     - Not found, 810 style: attempts 1..3 take `3f`, and attempt 3 also
//!       recalibrates (`43 x step + settle`, then back to the track with
//!       `track x step + settle` unless it is 0); attempt 4 takes `f`, then `Q`.
//!     - Not found, 1050 style: attempt 1 takes `2f` plus a recalibration to
//!       track 0 and back (`track x step + settle`, then
//!       `(track + 1) x step + settle`, both omitted on track 0); attempt 2
//!       takes `f`, then `r + Q` with `len = 128`.
//! 27. **Missing sector data.** A read that finds nothing sends the buffer
//!     unchanged: the last data frame the drive sent (zero at power-on).
//! 28. **Controller status per condition.** The image supplies the status in
//!     1050 form; the 810 and generic profiles derive theirs from it: bit 6
//!     takes the value of bit 5; a long sector (bit 2 clear) becomes bits 0-1
//!     clear and bits 2-3 set. On the 1050 class (1050, US Doubler, XF551) a
//!     long sector keeps the image value with bit 1 clear and bit 0 set \[2 `disk.cpp:1345-1395`].
//!
//! ```text
//! Condition                  image   810/generic   1050 class   result
//! normal                      $FF        $FF           $FF         C
//! data CRC error              $F7        $F7           $F7         E
//! weak sector with CRC error  $F7        $F7           $F7         E
//! record not found             -         $EF           $EF         E
//! missing data field (read)    -         $EF           $EF         E
//! address field CRC error     $E7        $E7           $E7         E
//! deleted data mark           $DF        $9F           $DF         E
//! deleted with CRC error      $D7        $97           $D7         E
//! long sector                 $F9        $FC           $F9         E
//! long sector with CRC error  $F1        $FC           $F1         E
//! deleted long sector         $D9        $9C           $D9         E
//! write to protected disk      -         $BF           $BF         E
//! ```
//!
//! `$E7` is reported only when no copy of the sector has a good address field.
//! The manual lists other values for some 1050 cases (U-3323).
//!
//! 29. **Duplicate (phantom) sectors.** Quirk 23 alone selects the copy, so the
//!     result depends on when the command arrives and on the retries. Bytes of
//!     the frame, ACK and seek all move it.
//! 30. **Weak bytes.** When the result is `E` and the sector has a weak offset,
//!     every byte from that offset is `XORed` with the low byte of a 32-bit
//!     register `x`, which then becomes
//!     `(x << 8) | (((x >> 20) XOR (x >> 23)) AND $FF)`. `x` starts as the
//!     session seed, or 1 if the seed is 0, and persists across reads
//!     \[2 `disk.cpp:1719-1729`]. Seeding from the session seed is a
//!     deliberate project decision: Altirra starts this register at 1.
//! 31. **Long sectors** send only the transfer length; the rest is never seen.
//!
//! ## Put, write and format
//!
//! 32. **Put and write.** ACK, data frame, data ACK; then `M` is the end of the
//!     data ACK slot and `F` as for a read. Sector search and rotational wait
//!     are those of a read, except that a copy without a data field is accepted.
//!     A found copy is written on the first pass whatever its status: there are
//!     no error retries. Only a sector that is not found retries, with the
//!     times of quirk 26 without its trailing `r + Q` or `Q`. When the search
//!     ends, in this order: disk removed since the command was accepted, `E`
//!     with `$EF`; write protected, `E` with `$BF`; not found, `E`. Those `E`
//!     slots are at the end of the search (`F + w` for a found copy). Otherwise
//!     the data is stored, the status becomes `$FF` and the `C` slot is at
//!     `F + w + 10000` for put (`$50`) and `F + w + R + 10000` for write with
//!     verify (`$57`) \[2 `disk.cpp:1342-1343`, `1453-1546`, `1778-1934`].
//! 33. **Which copy is written.** Always the first copy of the sector number in
//!     the image's copy order (for ATX, the last file entry), whichever copy the
//!     search found.
//! 34. **Format.** `$21`, `$22`, `$66` and their high-speed forms.
//!     - XF551 `$21`/`$A1` first force the PERCOM block to single density when
//!       it says 26 or more sectors per track.
//!     - Refused when the disk is write protected (or there is none, U-3327):
//!       ACK, `E`, a frame `$FF $FF 00 ...` of the current sector size (128 for
//!       `$22`), status `$BF`.
//!     - `$66`/`$E6`: after the ACK the computer sends a 128-byte frame and gets
//!       a data ACK. Its first 12 bytes are a PERCOM block, checked as in quirk
//!       16; an invalid one ends with `E`. The skew table that follows does not
//!       change the model's sector placement.
//!     - The layout: `$22` sets the enhanced PERCOM block; on the 810 and 1050
//!       `$21` sets the single-density one; the other drives format whatever
//!       their PERCOM block says.
//!     - An accepted format starts the motor without a spin-up wait.
//!     - `M` is the end of the command ACK slot (`$21`, `$22`) or of the data
//!       ACK slot (`$66`). The `C` slot is at `M + 1000 + sum(passes)`, followed
//!       by a sector-sized frame of `$FF` (an empty bad-sector list).
//!     - There are `2 x tracks` passes (format, then verify), pass `p` on track
//!       `p mod tracks`; with `d = n x step + settle`, or 1 if the head does not
//!       move, a pass lasts `((d - 1) / R + 2) x R`. A layout with fewer than 40
//!       or more than 80 tracks has no passes.
//!     - All sectors read back as zero with the default placement
//!       \[2 `disk.cpp:2438-2624`] (U-3327).
//!     - A layout that does not fit the disk's working block ends like a
//!       refused format, with the controller status kept. The block holds at
//!       least the largest density of the fitted drives: single on the 810,
//!       enhanced on the 1050, double on the US Doubler, double sided double
//!       on the XF551 and the generic drive (U-3335).
//! 35. **Writes preserve the original image.** The drive applies its
//!     mutation to the inserted disk's working block at the device effect
//!     (`top_sio::delta`). The session commits only confirmed generations of
//!     the delta computed from that block. The disk keeps its contents while
//!     it is out of a drive.
//!
//! # Test vectors
//!
//! Status responses (four bytes, checksum):
//!
//! ```text
//! power-on, single density, motor off      00 DF E0 00  C0
//! power-on, enhanced density               80 DF E0 00  41
//! power-on, no disk, 1050 or generic       00 5F E0 00  40
//! after a good read                        10 FF E0 00  F0
//! after a CRC error read                   14 F7 E0 00  EC
//! after a deleted-sector read, 810         14 9F E0 00  94
//! after writing a protected disk           1C BF E0 00  BC
//! ```
//!
//! Rates. A status frame for D1: at divisor 40 is accepted by every profile; at
//! divisor 10 only by the US Doubler; with checksum `$85`, or for device `$35`,
//! by none.
//!
//! Status on an 810 with `t0 = 0`: ACK slot 1052, `C` slot 2642, data slots
//! 3591, 4540, 5489, 6438, 7387; idle at 8336. On a 1050: 499, 1910, 2893,
//! 3876, 4859, 5842, 6825; idle at 7808.
//!
//! Read of an 810, single density, sector 1, motor running, head on track 0:
//! `F = 7757`. If the angle at `F` is 0, `w = 0` and the `C` slot is at 31840,
//! the 128 data slots start at 32789, and the checksum is the 129th slot. If
//! the angle at `F` is 1, `w = 372868`. From a stopped motor add 894,886 to `F`.
//! Sector 2 sits at slot 9, `178347` cycles.
//!
//! Same read on a 1050 (FM): `F = 7238`, `C` slot at `7238 + w + 14891 + 483`.
//!
//! Seek: 1050, head 0, sector 37 (track 2) adds `3 x 36010 + 35795 = 143825`;
//! back to sector 1 from track 2 adds `2 x 36010 + 35795 = 107815`. The 810
//! adds `2 x 9486 + 17898 = 36870` either way.
//!
//! Errors, sector 1 on track 0, `F` and `w` as above:
//!
//! ```text
//! 810,  CRC error      E slot at F + w + 6 x 372869 + 14891 + 9192
//! 1050, CRC error      E slot at F + w + 372869 + 14891 + 483
//! 810,  not found      E slot at F + 10 x 934261 + 425796 + 9192
//! 1050, not found      E slot at F + 3 x 842983 + 14891 + 483
//! ```
//!
//! Phantom: two copies of one sector at angles 0 and 186,434. Head angle at `F`
//! in `1..=186434` returns the second copy, any other angle the first.
//!
//! Put and write (810, sector found): with `u` the end of the computer's
//! checksum byte, data ACK slot at `u + 1530`, `F = u + 8235` (motor running,
//! no seek), `C` at `F + w + 10000` (put) or `F + w + 382869` (write).
//!
//! Format, 40 tracks, head on track 0: 810, `161 x R` of passes; 1050,
//! `163 x R`; both after `M + 1000`.
//!
//! NAK on an 810: with `D = E + 1400`, slot at `D + 215`; with `D = E`, slot at
//! `E + 1253`.
//!
//! Weak register from seed 0, low bytes used for the first twelve weak bytes:
//! `01 00 00 00 12 00 00 01 04 00 00 12`.
//!
//! # Known unknowns
//!
//! - U-3322: command and data frame error bits of drive status.
//! - U-3323: controller status values where the manual and Altirra differ.
//! - U-3325: spin-up, spindle speed and power-on angle.
//! - U-3326: timing of the NAK for a read with a bad sector number.
//! - U-3327: format duration and format without a disk.
//! - U-3328: identity of the generic double-density drive.
//! - U-3332: a disk the drive hardware cannot use, and the geometry bits of
//!   its status.
//! - U-3333: sector positions of an image without timing whose geometry has
//!   no interleave table.
//! - U-3334: slot times the quirks do not give: a refused format, a read with
//!   no disk, a disk changed during a command.
//! - U-3335: which layouts the generic drive, US Doubler and XF551 format,
//!   and their answer to one they cannot.
//! - U-3337: high-speed delays the quirks do not give, and what the XF551
//!   density change affects before a format.
//!
//! # References
//!
//! 1. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition,
//!    chapters 9 and 10, cited by printed page.
//!    <https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf>
//! 2. Altirra 4.40 source, `src/Altirra/source/`: `disk.cpp`, `siomanager.cpp`
//!    (behaviour read only). <https://virtualdub.org/altirra.html>
//! 3. Altirra 4.40, `src/Altirra/source/diskprofile.cpp:135-311`, the profile
//!    columns.
//! 4. Altirra 4.40, `src/ATIO/source/diskimage.cpp`, default interleave.

use alloc::vec::Vec;
use core::fmt;

use top_sio::bus::{DataDrive, HostLines, Receiver, RxByte, Transmitter, checksum};
use top_sio::delta::{Disk, payload};
use top_sio::media::{ANGLE_UNITS, DiskImage, Geometry, STATUS_GOOD, SectorCopy};
use top_state::{MemBlock, MemClass, MemId, StateError, pod_enum, pod_struct};

const ACK: u8 = 0x41;
const NAK: u8 = 0x4e;
const COMPLETE: u8 = 0x43;
const ERROR: u8 = 0x45;

/// Cycles per revolution of every profile but the XF551.
const REVOLUTION: u64 = 372_869;
const XF551_REVOLUTION: u64 = 357_955;
const SPIN_UP: u64 = 894_886;
/// Command frame and standard data receive cell (quirk 1).
const RX_CELL: u64 = 94;
/// ACK to mechanical command, without spin-up and seek (quirk 22).
const COMMAND_TO_CONTROLLER: u64 = 5756;
/// Inbound checksum stop cell to data ACK or NAK (quirk 8).
const DATA_ACK_DELAY: u64 = 1530;
/// The US Doubler's high-speed POKEY divisor, the answer to `$3F`.
const HIGH_SPEED_INDEX: u8 = 10;
/// ACK slot to the Complete of `$3F` (quirk 17).
const INDEX_DELAY: u64 = 450;
/// Data ACK to the Complete of a PERCOM write (quirk 16).
const PERCOM_WRITE_DELAY: u64 = 450;
const WRITE_DELAY: u64 = 10_000;
const FORMAT_DELAY: u64 = 1000;
/// Bytes of a sector per revolution timer unit (quirk 24).
const FM_BYTE_TIME: u64 = 14_891;
const MFM_BYTE_TIME: u64 = 7445;

/// The largest sector and its checksum.
pub const FRAME_BYTES: usize = 8193;

const PERCOM_SD: [u8; 12] = [0x28, 1, 0, 0x12, 0, 0, 0, 0x80, 0xff, 0, 0, 0];
const PERCOM_ED: [u8; 12] = [0x28, 1, 0, 0x1a, 0, 4, 0, 0x80, 0xff, 0, 0, 0];
const PERCOM_DD: [u8; 12] = [0x28, 1, 0, 0x12, 0, 4, 1, 0, 0xff, 0, 0, 0];
const PERCOM_DSDD: [u8; 12] = [0x28, 1, 0, 0x12, 1, 4, 1, 0, 0xff, 0, 0, 0];

/// The drive profile, a fixed property of the attached unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriveModel {
    Atari810,
    Atari1050,
    /// The generic double-density drive with a PERCOM block.
    DoubleDensity,
    /// A 1050 with the US Doubler upgrade.
    UsDoubler,
    Xf551,
}

/// One column of the "Drive profiles" table, in slots.
#[allow(clippy::struct_excessive_bools)]
struct Profile {
    t: u64,
    b: u64,
    ack: u64,
    nak_frame: u64,
    nak_command: u64,
    status: u64,
    percom: u64,
    read_done: u64,
    step: u64,
    settle: u64,
    motor_idle: u64,
    extra_step_inward: bool,
    retry_1050: bool,
    senses_empty: bool,
    waits_long: bool,
    commands: &'static [u8],
    /// Transmit cell and byte period at high speed, 0 for none.
    high_t: u64,
    high_b: u64,
    /// Complete/Error to data at high speed.
    gap: u64,
    revolution: u64,
}

const ATARI_810: Profile = Profile {
    t: 93,
    b: 949,
    ack: 1052,
    nak_frame: 1253,
    nak_command: 215,
    status: 734,
    percom: 0,
    read_done: 9192,
    step: 9486,
    settle: 17_898,
    motor_idle: 5_476_704,
    extra_step_inward: false,
    retry_1050: false,
    senses_empty: false,
    waits_long: false,
    commands: &[0x21, 0x50, 0x52, 0x53, 0x57],
    high_t: 0,
    high_b: 0,
    gap: 0,
    revolution: REVOLUTION,
};

const ATARI_1050: Profile = Profile {
    t: 91,
    b: 983,
    ack: 499,
    nak_frame: 424,
    nak_command: 329,
    status: 519,
    percom: 0,
    read_done: 483,
    step: 36_010,
    settle: 35_795,
    motor_idle: 12_170_453,
    extra_step_inward: true,
    retry_1050: true,
    senses_empty: true,
    waits_long: true,
    commands: &[0x21, 0x22, 0x50, 0x52, 0x53, 0x57],
    high_t: 0,
    high_b: 0,
    gap: 0,
    revolution: REVOLUTION,
};

const DOUBLE_DENSITY: Profile = Profile {
    t: 93,
    b: 949,
    ack: 1052,
    nak_frame: 1253,
    nak_command: 215,
    status: 734,
    percom: 787,
    read_done: 215,
    step: 9486,
    settle: 17_898,
    motor_idle: 5_476_704,
    extra_step_inward: false,
    retry_1050: false,
    senses_empty: true,
    waits_long: false,
    commands: &[0x21, 0x22, 0x4e, 0x4f, 0x50, 0x52, 0x53, 0x57, 0x66],
    high_t: 45,
    high_b: 451,
    gap: 0,
    revolution: REVOLUTION,
};

const US_DOUBLER: Profile = Profile {
    t: 95,
    b: 956,
    percom: 787,
    status: 447,
    commands: &[0x21, 0x22, 0x3f, 0x4e, 0x4f, 0x50, 0x52, 0x53, 0x57, 0x66],
    high_t: 34,
    high_b: 394,
    gap: 132,
    ..ATARI_1050
};

const XF551: Profile = Profile {
    t: 93,
    b: 934,
    status: 1987,
    percom: 2076,
    step: 10_739,
    senses_empty: false,
    commands: &[0x21, 0x22, 0x4e, 0x4f, 0x50, 0x52, 0x53, 0x57],
    high_t: 45,
    high_b: 451,
    gap: 2112,
    revolution: XF551_REVOLUTION,
    ..ATARI_1050
};

impl DriveModel {
    const fn profile(self) -> &'static Profile {
        match self {
            Self::Atari810 => &ATARI_810,
            Self::Atari1050 => &ATARI_1050,
            Self::DoubleDensity => &DOUBLE_DENSITY,
            Self::UsDoubler => &US_DOUBLER,
            Self::Xf551 => &XF551,
        }
    }

    /// Bytes of the largest disk this mechanism formats: single density on
    /// the 810, enhanced density on the 1050, double density on the US
    /// Doubler, and double sided double density on the XF551 and the generic
    /// drive (quirk 34, U-3335).
    #[must_use]
    pub fn formattable(self) -> usize {
        let block = match self {
            Self::Atari810 => &PERCOM_SD,
            Self::Atari1050 => &PERCOM_ED,
            Self::UsDoubler => &PERCOM_DD,
            Self::Xf551 | Self::DoubleDensity => &PERCOM_DSDD,
        };
        geometry_of(block).map_or(0, payload)
    }

    /// The base command and whether bit 7 asked for high speed (quirk 11).
    fn decode(self, command: u8) -> Option<(u8, bool)> {
        let commands = self.profile().commands;
        if commands.contains(&command) {
            return Some((command, false));
        }
        let base = command & 0x7f;
        // The XF551 formats `$A1` at 19,200 baud.
        let high = !(self == Self::Xf551 && command == 0xa1);
        (matches!(self, Self::DoubleDensity | Self::Xf551)
            && command & 0x80 != 0
            && commands.contains(&base))
        .then_some((base, high))
    }
}

/// A disk of the session manifest, as it is given to a [`DiskShelf`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiskMedia {
    pub image: DiskImage,
    pub write_protected: bool,
}

/// A manifest with more disks than block keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TooManyDisks(pub usize);

impl fmt::Display for TooManyDisks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} disks, at most {}", self.0, DiskShelf::MAX)
    }
}

impl core::error::Error for TooManyDisks {}

/// The disks of the session manifest, in manifest order. Each is a unit of
/// its own which keeps its contents in or out of a drive; a drive names the
/// one it holds by its index.
///
/// Savestates visit [`DiskShelf::iter`]: each disk's
/// [`Disk::state`] and, unless it is read-only, its block, whose key is the
/// index plus one.
#[derive(Default)]
pub struct DiskShelf {
    disks: Vec<Disk>,
}

impl DiskShelf {
    /// Block keys are non-zero bytes.
    pub const MAX: usize = 255;

    /// Mounts every disk of the manifest. `path` is the machine's path for
    /// disk blocks, and `models` the drives that are fitted.
    ///
    /// # Errors
    /// Rejects more than [`DiskShelf::MAX`] disks.
    pub fn new(
        path: [u8; 4],
        media: Vec<DiskMedia>,
        models: &[DriveModel],
    ) -> Result<Self, TooManyDisks> {
        if media.len() > Self::MAX {
            return Err(TooManyDisks(media.len()));
        }
        let formattable = models.iter().map(|m| m.formattable()).max().unwrap_or(0);
        let disks = (1..=u8::MAX)
            .zip(media)
            .map(|(key, media)| {
                let id = MemId { path, key };
                Disk::new(media.image, id, formattable, media.write_protected)
            })
            .collect();
        Ok(Self { disks })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.disks.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.disks.is_empty()
    }

    #[must_use]
    pub fn disk(&self, index: u8) -> Option<&Disk> {
        self.disks.get(usize::from(index))
    }

    pub fn disk_mut(&mut self, index: u8) -> Option<&mut Disk> {
        self.disks.get_mut(usize::from(index))
    }

    /// The disks in manifest order.
    pub fn iter(&self) -> impl Iterator<Item = &Disk> {
        self.disks.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Disk> {
        self.disks.iter_mut()
    }

    /// The disk a drive's `inserted` scalar names.
    fn held(&mut self, inserted: u8) -> Option<&mut Disk> {
        self.disk_mut(inserted.checked_sub(1)?)
    }
}

/// What the drive does at its next step.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Phase {
    /// Listening for a command frame.
    #[default]
    Idle,
    /// The command ACK slot is scheduled.
    Ack,
    /// The command ACK slot is on the line.
    AckSlot,
    /// Waiting for a data frame from the computer, with no deadline.
    AwaitData,
    /// The data ACK or NAK slot is scheduled.
    DataAck,
    /// The data ACK slot is on the line.
    DataAckSlot,
    /// A read or write search attempt is scheduled.
    Search,
    /// The search of a put or write ends and takes effect.
    Store,
    /// The format ends and takes effect.
    Format,
    /// A NAK, Complete or Error slot is scheduled.
    Reply,
    /// The next byte of a data frame to the computer is scheduled.
    Data,
    /// The last slot of the command is on the line.
    Tail,
}

pod_enum!(Phase: u8 {
    Idle = 0,
    Ack = 1,
    AckSlot = 2,
    AwaitData = 3,
    DataAck = 4,
    DataAckSlot = 5,
    Search = 6,
    Store = 7,
    Format = 8,
    Reply = 9,
    Data = 10,
    Tail = 11,
});

/// Every scalar of a drive. The two frame buffers are its blocks, and the
/// inserted disk is state of its own in the [`DiskShelf`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct DriveState {
    phase: Phase,
    /// Tick of the phase's step.
    at: u64,
    rx: Receiver,
    tx: Transmitter,
    /// COMMAND was asserted at the last observation.
    asserted: bool,
    collecting: bool,
    negated: bool,
    frame: [u8; 5],
    count: u8,
    /// End of the fifth byte's last data cell.
    frame_end: u64,
    negated_at: u64,
    /// The accepted command without its high-speed bit.
    command: u8,
    high: bool,
    sector: u16,
    accepted_at: u64,
    accepted_mount: u32,
    reply: u8,
    /// Data bytes that follow the reply.
    length: u16,
    index: u16,
    /// Bytes of the inbound data frame, its checksum included.
    expected: u16,
    attempt: u8,
    found: bool,
    used_motor: bool,
    motor: bool,
    motor_since: u64,
    motor_off: u64,
    /// Angle in cycles when the motor last started or stopped.
    angle: u32,
    head: u16,
    /// Floppy controller status, active low.
    controller: u8,
    failed: bool,
    percom: [u8; 12],
    weak: u32,
    mount: u32,
    /// Manifest index of the inserted disk plus one, or 0 for none.
    inserted: u8,
    /// US Doubler: the receiver and frame at the high rate (quirk 10).
    fast_rx: Receiver,
    fast_frame: [u8; 5],
    fast_count: u8,
    fast_end: u64,
    /// The command ACK goes out at the high rate.
    high_ack: bool,
}

pod_struct!(DriveState {
    1 => phase: Phase,
    2 => at: u64,
    3 => rx: Receiver,
    4 => tx: Transmitter,
    5 => asserted: bool,
    6 => collecting: bool,
    7 => negated: bool,
    8 => frame: [u8; 5],
    9 => count: u8 => 0..6,
    10 => frame_end: u64,
    11 => negated_at: u64,
    12 => command: u8,
    13 => high: bool,
    14 => sector: u16,
    15 => accepted_at: u64,
    16 => accepted_mount: u32,
    17 => reply: u8,
    18 => length: u16 => 0..8193,
    19 => index: u16 => 0..8194,
    20 => expected: u16 => 0..8194,
    21 => attempt: u8,
    22 => found: bool,
    23 => used_motor: bool,
    24 => motor: bool,
    25 => motor_since: u64,
    26 => motor_off: u64,
    27 => angle: u32 => 0..372_869,
    28 => head: u16,
    29 => controller: u8,
    30 => failed: bool,
    31 => percom: [u8; 12],
    32 => weak: u32,
    33 => mount: u32,
    34 => inserted: u8,
    35 => fast_rx: Receiver,
    36 => fast_frame: [u8; 5],
    37 => fast_count: u8 => 0..6,
    38 => fast_end: u64,
    39 => high_ack: bool,
});

/// One drive unit on the bus.
///
/// The caller runs it in tick order: [`Drive::transmit`] for the edges
/// scheduled at a tick, then [`Drive::receive`] with the lines the computer
/// holds after its own work at that tick. Both are needed at every
/// [`Drive::deadline`] and at every line change. Every call takes the same
/// [`DiskShelf`].
///
/// A savestate holds [`Drive::state`] and the two blocks of [`Drive::blocks`].
pub struct Drive {
    model: DriveModel,
    unit: u8,
    /// Ticks per slot.
    slot: u64,
    st: DriveState,
    /// The one data frame last sent (quirk 27).
    buffer: MemBlock,
    inbox: MemBlock,
}

/// The sector copy a search settled on.
struct Found {
    /// Cycles until it passes under the head.
    wait: u64,
    status: u8,
    mfm: bool,
    size: u16,
    weak: Option<u16>,
    data: Vec<u8>,
}

enum Lookup {
    Found(Found),
    Missing { status: u8 },
}

impl Drive {
    /// An empty drive at power-on, with `D<unit>:` for `unit` 1 to 4, a slot
    /// of `slot` ticks, the session `seed` and the machine's path for its
    /// frame buffers.
    #[must_use]
    pub fn new(model: DriveModel, unit: u8, slot: u64, seed: u64, path: [u8; 4]) -> Self {
        let weak = u32::try_from(seed & u64::from(u32::MAX)).unwrap_or(1);
        let frame = |key| MemBlock::new(MemId { path, key }, MemClass::Volatile, FRAME_BYTES);
        Self {
            model,
            unit,
            slot,
            st: DriveState {
                controller: if model == DriveModel::Xf551 {
                    0xff
                } else {
                    0xdf
                },
                percom: PERCOM_SD,
                angle: u32::try_from(seed % model.profile().revolution).unwrap_or(0),
                weak: weak.max(1),
                ..DriveState::default()
            },
            buffer: frame(1),
            inbox: frame(2),
        }
    }

    /// Puts a disk in the drive before power-on. Returns `false` for an index
    /// the shelf does not have.
    pub fn load(&mut self, index: u8, disks: &DiskShelf) -> bool {
        let Some(disk) = disks.disk(index) else {
            return false;
        };
        self.st.inserted = index.saturating_add(1);
        self.st.percom = percom_of(disk.geometry());
        if self.model == DriveModel::Atari810 {
            self.st.head = last_track(Some(disk));
        }
        true
    }

    /// The shelf index of the inserted disk.
    #[must_use]
    pub const fn inserted(&self) -> Option<u8> {
        self.st.inserted.checked_sub(1)
    }

    #[must_use]
    pub const fn model(&self) -> DriveModel {
        self.model
    }

    /// The unit number, 1 to 4.
    #[must_use]
    pub const fn unit(&self) -> u8 {
        self.unit
    }

    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.st.phase
    }

    #[must_use]
    pub const fn head(&self) -> u16 {
        self.st.head
    }

    /// What the drive does to DATA IN.
    #[must_use]
    pub const fn output(&self) -> DataDrive {
        self.st.tx.drive()
    }

    /// The next tick at which the drive has something to do.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        [
            self.st.tx.deadline(),
            self.step_deadline(),
            self.st.rx.deadline(),
            self.st.fast_rx.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Runs everything before `now` and the steps and transmit edges at `now`.
    pub fn transmit(&mut self, now: u64, disks: &mut DiskShelf) {
        let disk = disks.held(self.st.inserted);
        self.run(now, true, disk);
    }

    /// Observes the computer's lines at `now`, after its bus access, and takes
    /// the samples due at this tick.
    pub fn receive(&mut self, now: u64, lines: HostLines, disks: &mut DiskShelf) {
        let mut disk = disks.held(self.st.inserted);
        self.run(now, true, disk.as_deref_mut());
        let asserted = !lines.command;
        if asserted && !self.st.asserted {
            self.assert_command();
        }
        let profile = self.model.profile();
        let cell = if self.st.high && matches!(self.st.phase, Phase::AckSlot | Phase::AwaitData) {
            profile.high_t
        } else {
            RX_CELL
        };
        self.st.rx.line(now, lines.sod, cell * self.slot);
        while self.st.rx.deadline().is_some_and(|due| due <= now) {
            if let Some(byte) = self.st.rx.fire() {
                self.admit(byte, disk.as_deref());
            }
        }
        if self.model == DriveModel::UsDoubler {
            let cell = profile.high_t * self.slot;
            self.st.fast_rx.line(now, lines.sod, cell);
            while self.st.fast_rx.deadline().is_some_and(|due| due <= now) {
                if let Some(byte) = self.st.fast_rx.fire() {
                    self.admit_fast(byte, disk.as_deref());
                }
            }
        }
        if !asserted && self.st.asserted {
            self.negate_command(now, disk.as_deref());
        }
        self.st.asserted = asserted;
    }

    /// Puts disk `index` of the shelf in the drive at `now` and returns the
    /// index of the one taken out. A host event takes effect before the steps
    /// of its own tick. An index the shelf does not have empties the drive.
    pub fn insert(&mut self, now: u64, index: u8, disks: &mut DiskShelf) -> Option<u8> {
        self.change_disk(now, Some(index), disks)
    }

    /// Takes the disk out at `now`.
    pub fn eject(&mut self, now: u64, disks: &mut DiskShelf) -> Option<u8> {
        self.change_disk(now, None, disks)
    }

    /// The scalar state, saved with [`Drive::blocks`].
    #[must_use]
    pub const fn state(&self) -> DriveState {
        self.st
    }

    /// The last frame sent and the frame being received, in key order.
    pub fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.buffer);
        f(&self.inbox);
    }

    pub fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.buffer);
        f(&mut self.inbox);
    }

    /// Restores the scalars of a drive of the same model, unit and clock,
    /// beside a shelf of `disks` disks.
    ///
    /// # Errors
    /// Rejects values the drive cannot execute, and leaves it unchanged.
    pub fn restore_state(&mut self, state: &DriveState, disks: usize) -> Result<(), StateError> {
        const LATEST: u64 = 1 << 62;
        let times = [
            state.at,
            state.frame_end,
            state.negated_at,
            state.accepted_at,
            state.motor_since,
        ];
        if usize::from(state.inserted) > disks
            || !state.rx.valid()
            || !state.fast_rx.valid()
            || state.fast_end > LATEST
            || u64::from(state.angle) >= self.model.profile().revolution
            || !state.tx.valid()
            || times.into_iter().any(|time| time > LATEST)
            || (state.motor_off > LATEST && state.motor_off != u64::MAX)
            || (state.phase == Phase::AwaitData && state.index >= state.expected)
            // `index == length` still owes the checksum byte.
            || (state.phase == Phase::Data && state.index > state.length)
        {
            return Err(StateError::InvalidScalar);
        }
        self.st = *state;
        Ok(())
    }

    fn step_deadline(&self) -> Option<u64> {
        (!matches!(self.st.phase, Phase::Idle | Phase::AwaitData)).then_some(self.st.at)
    }

    /// Transmit edges, then steps, then receiver samples, in tick order.
    /// Receiver samples at `now` wait for the lines unless `outputs` is false.
    fn run(&mut self, now: u64, outputs: bool, mut disk: Option<&mut Disk>) {
        let due = |at: &u64| *at < now || (outputs && *at == now);
        loop {
            let edge = self.st.tx.deadline().filter(due);
            let step = self.step_deadline().filter(due);
            let sample = self.st.rx.deadline().filter(|&at| at < now);
            let fast = self.st.fast_rx.deadline().filter(|&at| at < now);
            let Some(at) = [edge, step, sample, fast].into_iter().flatten().min() else {
                return;
            };
            if edge == Some(at) {
                self.st.tx.fire();
            } else if step == Some(at) {
                self.step(at, disk.as_deref_mut());
            } else if sample == Some(at) {
                if let Some(byte) = self.st.rx.fire() {
                    self.admit(byte, disk.as_deref());
                }
            } else if let Some(byte) = self.st.fast_rx.fire() {
                self.admit_fast(byte, disk.as_deref());
            }
        }
    }

    fn assert_command(&mut self) {
        if self.st.phase == Phase::Idle {
            self.st.collecting = true;
            self.st.negated = false;
            self.st.count = 0;
            self.st.fast_count = 0;
        }
    }

    fn negate_command(&mut self, now: u64, disk: Option<&Disk>) {
        if !self.st.collecting {
            return;
        }
        if self.st.count == 0 && self.st.fast_count == 0 {
            self.st.collecting = false;
            return;
        }
        self.st.negated = true;
        self.st.negated_at = now;
        if self.st.count == 5 {
            self.evaluate(false, disk);
        }
        if self.st.collecting && self.st.fast_count == 5 {
            self.evaluate(true, disk);
        }
    }

    /// Takes one decoded byte: part of a data frame, part of a command frame,
    /// or nothing while the drive is busy.
    fn admit(&mut self, byte: RxByte, disk: Option<&Disk>) {
        match self.st.phase {
            Phase::AwaitData => {
                let stored = self.inbox.set(usize::from(self.st.index), byte.byte);
                debug_assert!(stored);
                self.st.index += 1;
                if self.st.index == self.st.expected {
                    self.data_received(byte.stop_end);
                }
            }
            // Collection ends at negation when no byte arrived before it.
            Phase::Idle if self.st.collecting && self.st.count < 5 => {
                self.st.frame[usize::from(self.st.count)] = byte.byte;
                self.st.count += 1;
                if self.st.count == 5 {
                    self.st.frame_end = byte.data_end;
                    if self.st.negated {
                        self.evaluate(false, disk);
                    }
                }
            }
            _ => {}
        }
    }

    /// Takes one byte of a command frame at the high rate.
    fn admit_fast(&mut self, byte: RxByte, disk: Option<&Disk>) {
        if self.st.phase != Phase::Idle || !self.st.collecting || self.st.fast_count >= 5 {
            return;
        }
        self.st.fast_frame[usize::from(self.st.fast_count)] = byte.byte;
        self.st.fast_count += 1;
        if self.st.fast_count == 5 {
            self.st.fast_end = byte.data_end;
            if self.st.negated {
                self.evaluate(true, disk);
            }
        }
    }

    /// Acts on a complete frame at `t0`, the later of its last data cell and
    /// the negation of COMMAND. A bad frame is silence, and leaves the other
    /// rate's frame to finish.
    fn evaluate(&mut self, fast: bool, disk: Option<&Disk>) {
        let (frame, end) = if fast {
            (self.st.fast_frame, self.st.fast_end)
        } else {
            (self.st.frame, self.st.frame_end)
        };
        let [device, command, aux1, aux2, sum] = frame;
        // The XF551 wants COMMAND held to the end of the frame (quirk 4).
        let early = self.model == DriveModel::Xf551 && self.st.negated_at < end;
        if checksum(&frame[..4]) != sum || device != 0x30 + self.unit || early {
            return;
        }
        self.st.collecting = false;
        self.st.frame_end = end;
        let t0 = self.st.frame_end.max(self.st.negated_at);
        self.settle_motor(t0, disk);
        self.st.accepted_at = t0;
        self.st.accepted_mount = self.st.mount;
        self.st.sector = u16::from_le_bytes([aux1, aux2]);
        self.st.used_motor = false;
        self.st.high = fast;
        self.st.high_ack = fast;
        self.st.length = 0;
        let profile = self.model.profile();
        let Some((base, bit7)) = self.model.decode(command) else {
            self.nak();
            return;
        };
        if matches!(base, 0x50 | 0x52 | 0x57) && !self.sector_valid(base, disk) {
            self.st.failed = true;
            self.nak();
            return;
        }
        self.st.command = base;
        self.st.high = fast || bit7;
        if base == 0x53 {
            self.load_status(disk);
        }
        self.st.phase = Phase::Ack;
        self.st.at = t0 + profile.ack * self.slot;
    }

    fn nak(&mut self) {
        let profile = self.model.profile();
        self.st.reply = NAK;
        self.st.length = 0;
        self.st.phase = Phase::Reply;
        self.st.at = (self.st.frame_end + profile.nak_frame * self.slot)
            .max(self.st.negated_at + profile.nak_command * self.slot);
    }

    fn sector_valid(&self, command: u8, disk: Option<&Disk>) -> bool {
        match disk {
            Some(disk) => (1..=disk.geometry().sectors).contains(&self.st.sector),
            None => command == 0x52 && (1..=720).contains(&self.st.sector),
        }
    }

    fn change_disk(&mut self, now: u64, index: Option<u8>, disks: &mut DiskShelf) -> Option<u8> {
        let mut disk = disks.held(self.st.inserted);
        self.run(now, false, disk.as_deref_mut());
        self.settle_motor(now, disk.as_deref());
        let previous = self.inserted();
        let next = index.filter(|&index| disks.disk(index).is_some());
        self.st.inserted = next.map_or(0, |index| index.saturating_add(1));
        self.st.mount = self.st.mount.wrapping_add(1);
        self.st.controller = 0xef;
        let disk = next.and_then(|index| disks.disk(index));
        self.st.head = last_track(disk);
        if let Some(disk) = disk {
            self.st.percom = percom_of(disk.geometry());
        }
        previous
    }

    /// The disk angle in cycles at `now`.
    fn angle(&self, now: u64) -> u64 {
        let angle = u64::from(self.st.angle);
        if self.st.motor {
            let revolution = self.model.profile().revolution;
            (angle + now.saturating_sub(self.st.motor_since) / self.slot) % revolution
        } else {
            angle
        }
    }

    /// Stops a motor whose idle period ended by `now` (quirks 18-20).
    fn settle_motor(&mut self, now: u64, disk: Option<&Disk>) {
        if self.st.motor && self.st.motor_off <= now {
            self.st.angle = u32::try_from(self.angle(self.st.motor_off)).unwrap_or(0);
            self.st.motor = false;
            if self.model == DriveModel::Atari810 {
                self.st.head = last_track(disk);
            }
        }
    }

    /// Runs the motor for this command and returns the spin-up time in cycles.
    fn start_motor(&mut self, now: u64, disk: Option<&Disk>) -> u64 {
        self.settle_motor(now, disk);
        self.st.used_motor = true;
        self.st.motor_off = u64::MAX;
        if self.st.motor {
            0
        } else {
            self.st.motor = true;
            self.st.motor_since = now;
            SPIN_UP
        }
    }

    fn step(&mut self, now: u64, disk: Option<&mut Disk>) {
        match self.st.phase {
            Phase::Idle | Phase::AwaitData => {}
            Phase::Ack => {
                self.send(now, ACK, self.st.high_ack);
                self.st.phase = Phase::AckSlot;
                self.st.at = now + self.period(self.st.high_ack);
            }
            Phase::AckSlot => self.acknowledged(now, disk.as_deref()),
            Phase::DataAck => {
                let reply = self.st.reply;
                self.send(now, reply, self.st.high);
                self.st.phase = if reply == ACK {
                    Phase::DataAckSlot
                } else {
                    Phase::Tail
                };
                self.st.at = now + self.period(self.st.high);
            }
            Phase::DataAckSlot => self.data_acknowledged(now, disk.as_deref()),
            Phase::Search => self.search(now, disk.as_deref()),
            Phase::Store => self.store(now, disk),
            Phase::Format => self.finish_format(now, disk),
            Phase::Reply => {
                self.send(now, self.st.reply, self.st.high);
                self.st.at = now + self.period(self.st.high);
                if self.st.length == 0 {
                    self.st.phase = Phase::Tail;
                } else {
                    self.st.phase = Phase::Data;
                    self.st.index = 0;
                    if self.st.high {
                        self.st.at += self.model.profile().gap * self.slot;
                    }
                }
            }
            Phase::Data => {
                let length = usize::from(self.st.length);
                let index = usize::from(self.st.index);
                let byte = if index < length {
                    self.buffer.bytes()[index]
                } else {
                    checksum(&self.buffer.bytes()[..length])
                };
                self.send(now, byte, self.st.high);
                self.st.index += 1;
                self.st.at = now + self.period(self.st.high);
                if index == length {
                    self.st.phase = Phase::Tail;
                }
            }
            Phase::Tail => self.finish(now),
        }
    }

    fn send(&mut self, now: u64, byte: u8, high: bool) {
        let profile = self.model.profile();
        let cell = if high { profile.high_t } else { profile.t };
        self.st.tx.send(now, byte, cell * self.slot);
    }

    /// The byte period in ticks.
    fn period(&self, high: bool) -> u64 {
        let profile = self.model.profile();
        let slots = if high { profile.high_b } else { profile.b };
        slots * self.slot
    }

    /// The end of the last slot: the drive listens again.
    fn finish(&mut self, now: u64) {
        if self.st.used_motor {
            self.st.motor_off = now + self.model.profile().motor_idle * self.slot;
        } else if self.st.motor {
            self.st.motor_off = self
                .st
                .motor_off
                .saturating_add(now.saturating_sub(self.st.accepted_at));
        }
        self.st.phase = Phase::Idle;
        self.st.high = false;
        self.st.high_ack = false;
    }

    fn reply_at(&mut self, at: u64, reply: u8) {
        self.st.phase = Phase::Reply;
        self.st.reply = reply;
        self.st.at = at;
    }

    /// The command ACK slot has ended.
    fn acknowledged(&mut self, now: u64, disk: Option<&Disk>) {
        let profile = self.model.profile();
        match self.st.command {
            0x53 => {
                self.reply_at(now + (profile.status - profile.t) * self.slot, COMPLETE);
            }
            0x3f => {
                self.fill_frame(0, &[HIGH_SPEED_INDEX]);
                self.st.length = 1;
                self.reply_at(now + INDEX_DELAY * self.slot, COMPLETE);
            }
            0x4e => {
                let mut percom = self.st.percom;
                if self.model == DriveModel::Xf551 {
                    percom[1] = 0;
                    percom[8] = 1;
                }
                self.fill_frame(0, &percom);
                self.st.length = 12;
                self.reply_at(now + (profile.percom - profile.t) * self.slot, COMPLETE);
            }
            0x52 => self.begin_read(now, disk),
            0x50 | 0x57 => {
                let len = disk.map_or(128, |disk| disk.geometry().sector_len(self.st.sector));
                self.await_data(len);
            }
            0x4f => self.await_data(12),
            0x66 => self.await_data(128),
            _ => self.begin_format(now, disk),
        }
    }

    fn fill_frame(&mut self, at: usize, bytes: &[u8]) {
        let stored = self.buffer.write(at, bytes);
        debug_assert!(stored);
    }

    fn await_data(&mut self, len: u16) {
        self.st.phase = Phase::AwaitData;
        self.st.index = 0;
        self.st.expected = len.min(8192) + 1;
    }

    /// The whole data frame arrived; `stop_end` closes its checksum byte.
    fn data_received(&mut self, stop_end: u64) {
        let len = usize::from(self.st.expected) - 1;
        let inbox = self.inbox.bytes();
        let good = checksum(&inbox[..len]) == inbox[len];
        self.st.reply = if good { ACK } else { NAK };
        self.st.phase = Phase::DataAck;
        self.st.at = stop_end + DATA_ACK_DELAY * self.slot;
    }

    fn data_acknowledged(&mut self, now: u64, disk: Option<&Disk>) {
        match self.st.command {
            0x4f => {
                let mut block: [u8; 12] = core::array::from_fn(|i| self.inbox.bytes()[i]);
                if self.model == DriveModel::Xf551 {
                    block = xf551_percom(&block);
                }
                if geometry_of(&block).is_some() {
                    self.st.percom = block;
                    self.st.controller = STATUS_GOOD;
                    self.st.failed = false;
                    self.reply_at(now + PERCOM_WRITE_DELAY * self.slot, COMPLETE);
                } else {
                    self.reply_at(now, ERROR);
                }
            }
            0x66 => {
                let block: [u8; 12] = core::array::from_fn(|i| self.inbox.bytes()[i]);
                if geometry_of(&block).is_some() {
                    self.st.percom = block;
                    self.begin_format(now, disk);
                } else {
                    self.st.failed = true;
                    self.reply_at(now, ERROR);
                }
            }
            _ => self.begin_search(now, disk),
        }
    }

    fn begin_read(&mut self, now: u64, disk: Option<&Disk>) {
        if disk.is_some() {
            self.begin_search(now, disk);
            return;
        }
        self.st.failed = true;
        self.st.controller = (self.st.controller & 0x7f) | 0x32;
        self.st.length = 128;
        let wait = if self.model.profile().senses_empty {
            0
        } else {
            self.start_motor(now, disk) + 2 * self.model.profile().revolution
        };
        self.reply_at(now + wait * self.slot, ERROR);
    }

    /// Starts the motor, seeks and schedules the controller command (quirk 22).
    fn begin_search(&mut self, now: u64, disk: Option<&Disk>) {
        let profile = self.model.profile();
        let spin_up = self.start_motor(now, disk);
        let track = self.track(disk);
        let distance = u64::from(track.abs_diff(self.st.head));
        let mut seek = 0;
        if distance != 0 {
            seek = distance * profile.step + profile.settle;
            if profile.extra_step_inward && track > self.st.head {
                seek += profile.step;
            }
        }
        self.st.head = track;
        self.st.attempt = 1;
        self.st.phase = Phase::Search;
        self.st.at = now + (COMMAND_TO_CONTROLLER + spin_up + seek) * self.slot;
    }

    /// The track of the current sector, from the disk in the drive.
    fn track(&self, disk: Option<&Disk>) -> u16 {
        let spt = disk.map_or(18, |disk| disk.geometry().sectors_per_track.max(1));
        self.st.sector.saturating_sub(1) / spt
    }

    /// Whether this drive's hardware can decode `copy` (U-3332).
    fn readable(&self, geometry: Geometry, copy: &SectorCopy<'_>) -> bool {
        let track = self.st.sector.saturating_sub(1) / geometry.sectors_per_track.max(1);
        let one_side = geometry.sides < 2 || track < geometry.tracks;
        match self.model {
            DriveModel::Atari810 => one_side && geometry.sector_size == 128 && !copy.mfm,
            DriveModel::Atari1050 => one_side && geometry.sector_size == 128,
            DriveModel::UsDoubler => one_side && geometry.sector_size <= 256,
            DriveModel::Xf551 | DriveModel::DoubleDensity => true,
        }
    }

    /// The copy that passes under the head next (quirk 23).
    fn look_up(&self, now: u64, reading: bool, disk: Option<&Disk>) -> Lookup {
        let Some(disk) = disk else {
            return Lookup::Missing { status: 0xef };
        };
        let geometry = disk.geometry();
        let head = self.angle(now);
        let revolution = self.model.profile().revolution;
        let mut best: Option<Found> = None;
        let mut copies = 0;
        let mut bad_addresses = 0;
        for copy in disk.copies(self.st.sector) {
            copies += 1;
            // Both bits 3 and 4 clear: the address field is bad.
            if copy.status & 0x18 == 0 {
                bad_addresses += 1;
                continue;
            }
            if (reading && copy.status & 0x10 == 0) || !self.readable(geometry, &copy) {
                continue;
            }
            let angle = copy.angle.map_or_else(
                || untimed_angle(geometry, self.st.sector, revolution),
                |units| u64::from(units) * revolution / u64::from(ANGLE_UNITS),
            );
            let wait = (angle + revolution - head) % revolution;
            if best.as_ref().is_none_or(|found| wait < found.wait) {
                best = Some(Found {
                    wait,
                    status: self.derived_status(copy.status),
                    mfm: copy.mfm,
                    size: copy.size,
                    weak: copy.weak,
                    data: copy.data.to_vec(),
                });
            }
        }
        best.map_or_else(
            || Lookup::Missing {
                status: if copies > 0 && copies == bad_addresses {
                    0xe7
                } else {
                    0xef
                },
            },
            Lookup::Found,
        )
    }

    /// The status byte this drive derives from a 1050 value (quirk 28).
    fn derived_status(&self, status: u8) -> u8 {
        if matches!(
            self.model,
            DriveModel::Atari1050 | DriveModel::UsDoubler | DriveModel::Xf551
        ) {
            return status;
        }
        let mut derived = (status & !0x40) | ((status & 0x20) << 1);
        if status & 0x04 == 0 {
            derived = (derived & !0x03) | 0x0c;
        }
        derived
    }

    fn search(&mut self, now: u64, disk: Option<&Disk>) {
        let reading = self.st.command == 0x52;
        match self.look_up(now, reading, disk) {
            Lookup::Found(found) if reading => self.read_found(now, &found, disk),
            Lookup::Found(found) => {
                self.st.found = true;
                self.st.phase = Phase::Store;
                self.st.at = now + found.wait * self.slot;
            }
            Lookup::Missing { status } => self.not_found(now, status, reading, disk),
        }
    }

    /// Retries an error or finishes the read (quirks 24-26, 30 and 31).
    fn read_found(&mut self, now: u64, found: &Found, disk: Option<&Disk>) {
        let profile = self.model.profile();
        let Some(geometry) = disk.map(Disk::geometry) else {
            return;
        };
        let last = if profile.retry_1050 { 2 } else { 4 };
        if found.status != STATUS_GOOD && self.st.attempt < last {
            self.st.attempt += 1;
            let whole = read_time(found.mfm, geometry.sector_size);
            let retry = if profile.retry_1050 {
                found.wait + whole + profile.step + profile.settle
            } else {
                found.wait + profile.revolution + whole
            };
            self.st.at = now + retry * self.slot;
            return;
        }
        let len = geometry.sector_len(self.st.sector);
        let timed = if profile.waits_long {
            len.max(found.size)
        } else {
            len.min(found.size)
        };
        // Bits 1, 2, 3 and 5 clear are errors; bit 6 only marks the status.
        let error = found.status & 0x2e != 0x2e;
        self.st.failed = error || found.status & 0x40 == 0;
        self.st.controller = found.status;
        let len = usize::from(len);
        let stored = found.data.len().min(len);
        let filled = self.buffer.fill(0, len, 0);
        debug_assert!(filled);
        self.fill_frame(0, &found.data[..stored]);
        if error && let Some(offset) = found.weak {
            for index in usize::from(offset)..len {
                let x = self.st.weak;
                let byte = self.buffer.bytes()[index] ^ x.to_le_bytes()[0];
                self.fill_frame(index, &[byte]);
                self.st.weak = (x << 8) | (((x >> 20) ^ (x >> 23)) & 0xff);
            }
        }
        self.st.length = u16::try_from(len).unwrap_or(0);
        let done = found.wait + read_time(found.mfm, timed) + profile.read_done;
        self.reply_at(now + done * self.slot, if error { ERROR } else { COMPLETE });
    }

    /// The retry schedule of a sector that is not found (quirks 26 and 32).
    fn not_found(&mut self, now: u64, status: u8, reading: bool, disk: Option<&Disk>) {
        let profile = self.model.profile();
        let timeout = if profile.retry_1050 { 842_983 } else { 934_261 };
        let track = u64::from(self.st.head);
        let back = |tracks: u64| tracks * profile.step + profile.settle;
        let attempt = self.st.attempt;
        let last = if profile.retry_1050 { 2 } else { 4 };
        if attempt < last {
            let wait = if profile.retry_1050 {
                let recalibrate = if track == 0 {
                    0
                } else {
                    back(track) + back(track + 1)
                };
                2 * timeout + recalibrate
            } else if attempt == 3 {
                let recalibrate = back(43) + if track == 0 { 0 } else { back(track) };
                3 * timeout + recalibrate
            } else {
                3 * timeout
            };
            self.st.attempt += 1;
            self.st.at = now + wait * self.slot;
            return;
        }
        if !reading {
            self.st.found = false;
            self.st.controller = status;
            self.st.phase = Phase::Store;
            self.st.at = now + timeout * self.slot;
            return;
        }
        let geometry = disk.map(Disk::geometry);
        let mfm = geometry.is_some_and(|g| g.mfm);
        let tail = if profile.retry_1050 {
            read_time(mfm, 128)
        } else {
            0
        };
        self.st.failed = true;
        self.st.controller = status;
        self.st.length = geometry.map_or(128, |g| g.sector_len(self.st.sector));
        self.reply_at(
            now + (timeout + tail + profile.read_done) * self.slot,
            ERROR,
        );
    }

    /// The search of a put or write ended (quirks 32 and 33).
    fn store(&mut self, now: u64, disk: Option<&mut Disk>) {
        let removed = disk.is_none() || self.st.mount != self.st.accepted_mount;
        let protected = disk.as_deref().is_some_and(Disk::write_protected);
        let len = usize::from(self.st.expected.saturating_sub(1));
        let status = if removed {
            Some(0xef)
        } else if protected {
            Some(0xbf)
        } else if !self.st.found {
            Some(self.st.controller)
        } else {
            None
        };
        // A frame the disk refuses, of a length it no longer has, fails too.
        let stored = status.is_none()
            && disk.is_some_and(|disk| disk.write(self.st.sector, &self.inbox.bytes()[..len]));
        if !stored {
            if let Some(status) = status {
                self.st.controller = status;
            }
            self.st.failed = true;
            self.reply_at(now, ERROR);
            return;
        }
        self.st.controller = STATUS_GOOD;
        self.st.failed = false;
        let verify = if self.st.command == 0x57 {
            self.model.profile().revolution
        } else {
            0
        };
        self.reply_at(now + (WRITE_DELAY + verify) * self.slot, COMPLETE);
    }

    /// Ends a format the drive will not do: `E` and a frame of `$FF $FF`.
    fn refuse_format(&mut self, now: u64, len: u16) {
        self.st.failed = true;
        let used = usize::from(len);
        let filled = self.buffer.fill(0, used, 0) && self.buffer.fill(0, 2, 0xff);
        debug_assert!(filled);
        self.st.length = len;
        self.reply_at(now, ERROR);
    }

    /// Lays out the format and times its passes (quirk 34).
    fn begin_format(&mut self, now: u64, disk: Option<&Disk>) {
        let current = if self.st.command == 0x22 {
            128
        } else {
            disk.map_or(128, |disk| disk.geometry().sector_size)
        };
        let Some(disk) = disk.filter(|disk| !disk.write_protected()) else {
            self.st.controller = 0xbf;
            self.refuse_format(now, current);
            return;
        };
        let forces_single = match self.model {
            DriveModel::Atari810 | DriveModel::Atari1050 => true,
            DriveModel::Xf551 => u16::from_be_bytes([self.st.percom[2], self.st.percom[3]]) >= 26,
            DriveModel::UsDoubler | DriveModel::DoubleDensity => false,
        };
        if self.st.command == 0x22 {
            self.st.percom = PERCOM_ED;
        } else if self.st.command == 0x21 && forces_single {
            self.st.percom = PERCOM_SD;
        }
        let Some(geometry) = geometry_of(&self.st.percom) else {
            self.st.failed = true;
            self.reply_at(now, ERROR);
            return;
        };
        // A layout the disk cannot hold (U-3335).
        if !disk.fits(geometry) {
            self.refuse_format(now, current);
            return;
        }
        // No spin-up wait for a format.
        self.start_motor(now, Some(disk));
        let profile = self.model.profile();
        let tracks = geometry.tracks;
        let mut passes = 0;
        if (40..=80).contains(&tracks) {
            for pass in 0..2 * tracks {
                let track = pass % tracks;
                let distance = u64::from(track.abs_diff(self.st.head));
                let delay = if distance == 0 {
                    1
                } else {
                    distance * profile.step + profile.settle
                };
                passes += ((delay - 1) / profile.revolution + 2) * profile.revolution;
                self.st.head = track;
            }
        }
        self.st.phase = Phase::Format;
        self.st.at = now + (FORMAT_DELAY + passes) * self.slot;
    }

    /// The format takes effect and reports an empty bad-sector list.
    fn finish_format(&mut self, now: u64, disk: Option<&mut Disk>) {
        let same = self.st.mount == self.st.accepted_mount;
        let geometry = geometry_of(&self.st.percom)
            .filter(|&geometry| same && disk.is_some_and(|disk| disk.format(geometry)));
        let Some(geometry) = geometry else {
            self.st.failed = true;
            self.st.controller = 0xef;
            self.reply_at(now, ERROR);
            return;
        };
        self.st.controller = STATUS_GOOD;
        self.st.failed = false;
        let filled = self.buffer.fill(0, usize::from(geometry.sector_size), 0xff);
        debug_assert!(filled);
        self.st.length = geometry.sector_size;
        self.reply_at(now, COMPLETE);
    }

    /// The four status bytes, taken when the command is accepted.
    fn load_status(&mut self, disk: Option<&Disk>) {
        let profile = self.model.profile();
        let geometry = disk.map(Disk::geometry);
        let mut drive = 0;
        if self.st.failed {
            drive |= 0x04;
        }
        if disk.is_some_and(Disk::write_protected) {
            drive |= 0x08;
        }
        if self.st.motor {
            drive |= 0x10;
        }
        if let Some(geometry) = geometry {
            let two_sided = matches!(self.model, DriveModel::Xf551 | DriveModel::DoubleDensity);
            if (two_sided || self.model == DriveModel::UsDoubler) && geometry.sector_size >= 256 {
                drive |= 0x20;
            }
            if two_sided && geometry.sides > 1 {
                drive |= 0x40;
            }
            if self.model != DriveModel::Atari810 && geometry.sectors_per_track == 26 {
                drive |= 0x80;
            }
        }
        let controller = if !profile.senses_empty {
            self.st.controller | 0x80
        } else if geometry.is_none() {
            self.st.controller & 0x7f
        } else {
            self.st.controller
        };
        let timeout = if self.model == DriveModel::Xf551 {
            0xfe
        } else {
            0xe0
        };
        self.fill_frame(0, &[drive, controller, timeout, 0]);
        self.st.length = 4;
    }
}

fn last_track(disk: Option<&Disk>) -> u16 {
    disk.map_or(0, |disk| disk.geometry().tracks.saturating_sub(1))
}

/// Cycles to read `len` bytes (quirk 24).
fn read_time(mfm: bool, len: u16) -> u64 {
    let unit = if mfm { MFM_BYTE_TIME } else { FM_BYTE_TIME };
    (unit * u64::from(len) + 64) / 128
}

/// Where a sector of an image without timing starts, in cycles (quirk 21).
fn untimed_angle(geometry: Geometry, sector: u16, revolution: u64) -> u64 {
    const SD: [u8; 18] = [0, 9, 1, 10, 2, 11, 3, 12, 4, 13, 5, 14, 6, 15, 7, 16, 8, 17];
    const ED: [u8; 26] = [
        0, 13, 1, 14, 2, 15, 3, 16, 4, 17, 5, 18, 6, 19, 7, 20, 8, 21, 9, 22, 10, 23, 11, 24, 12,
        25,
    ];
    const DD: [u8; 18] = [0, 15, 12, 9, 6, 3, 1, 16, 13, 10, 7, 4, 2, 17, 14, 11, 8, 5];
    let spt = geometry.sectors_per_track.max(1);
    let index = usize::from(sector.saturating_sub(1) % spt);
    // Spacing in ten millionths of a revolution.
    let (table, spacing): (&[u8], u64) = match (spt, geometry.sector_size, geometry.mfm) {
        (18, 128, _) => (&SD, 531_456),
        (26, 128, true) => (&ED, 368_640),
        (18, 256, _) => (&DD, 525_312),
        // No table: evenly spaced in order (U-3333).
        _ => {
            return u64::try_from(index).unwrap_or(0) * revolution / u64::from(spt);
        }
    };
    u64::from(table[index]) * spacing * revolution / 10_000_000
}

/// The PERCOM block that describes `geometry`.
fn percom_of(geometry: Geometry) -> [u8; 12] {
    let [spt_high, spt_low] = geometry.sectors_per_track.to_be_bytes();
    let [size_high, size_low] = geometry.sector_size.to_be_bytes();
    [
        u8::try_from(geometry.tracks).unwrap_or(u8::MAX),
        1,
        spt_high,
        spt_low,
        geometry.sides.saturating_sub(1),
        if geometry.mfm { 4 } else { 0 },
        size_high,
        size_low,
        0xff,
        0,
        0,
        0,
    ]
}

/// The block the XF551 keeps for any block written to it (quirk 16).
fn xf551_percom(block: &[u8; 12]) -> [u8; 12] {
    let mut out = if u16::from_be_bytes([block[2], block[3]]) == 26 {
        PERCOM_ED
    } else if block[6] == 0 {
        PERCOM_SD
    } else {
        let mut double = PERCOM_DD;
        double[4] = u8::from(block[4] != 0);
        double
    };
    out[1] = 0;
    out[8] = 1;
    out[9] = 0x41;
    out
}

/// The disk a PERCOM block describes, or `None` for a rejected one (quirk 16).
fn geometry_of(percom: &[u8; 12]) -> Option<Geometry> {
    let tracks = u16::from(percom[0]);
    let sectors_per_track = u16::from_be_bytes([percom[2], percom[3]]);
    let sides = percom[4];
    let sector_size = u16::from_be_bytes([percom[6], percom[7]]);
    if tracks == 0
        || sectors_per_track == 0
        || sides > 1
        || !matches!(sector_size, 128 | 256 | 512 | 8192)
    {
        return None;
    }
    let sides = sides + 1;
    let sectors = u32::from(tracks) * u32::from(sectors_per_track) * u32::from(sides);
    let sectors = u16::try_from(sectors).ok()?;
    let boot_sectors = if sector_size <= 256 {
        u8::try_from(sectors.min(3)).unwrap_or(3)
    } else {
        0
    };
    Some(Geometry {
        sector_size,
        sectors,
        sectors_per_track,
        sides,
        tracks,
        mfm: percom[5] & 4 != 0,
        boot_sectors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_rejects_what_the_drive_cannot_execute() {
        let mut drive = Drive::new(DriveModel::Atari810, 1, 90, 0, *b"D1  ");
        let mut state = drive.state();
        state.phase = Phase::Data;
        state.length = 4;
        state.index = 5;
        assert!(drive.restore_state(&state, 0).is_err());
        state.index = 4;
        assert!(drive.restore_state(&state, 0).is_ok());
        state.inserted = 2;
        assert!(drive.restore_state(&state, 1).is_err());
        assert!(drive.restore_state(&state, 2).is_ok());
    }

    #[test]
    fn a_mechanism_formats_only_its_densities() {
        assert_eq!(DriveModel::Atari810.formattable(), 92_160);
        assert_eq!(DriveModel::Atari1050.formattable(), 133_120);
        assert_eq!(DriveModel::DoubleDensity.formattable(), 368_640);
        assert_eq!(DriveModel::UsDoubler.formattable(), 184_320);
        assert_eq!(DriveModel::Xf551.formattable(), 368_640);
    }

    #[test]
    fn the_xf551_rewrites_any_percom_block() {
        let written = [1, 9, 0, 9, 7, 0, 1, 0, 0, 0, 3, 3];
        let kept = [0x28, 0, 0, 0x12, 1, 4, 1, 0, 1, 0x41, 0, 0];
        assert_eq!(xf551_percom(&written), kept);
        assert_eq!(DriveModel::Xf551.decode(0xa1), Some((0x21, false)));
        assert_eq!(DriveModel::Xf551.decode(0xd2), Some((0x52, true)));
        assert_eq!(DriveModel::Xf551.decode(0xe6), None);
        assert_eq!(DriveModel::UsDoubler.decode(0xd2), None);
    }
}
