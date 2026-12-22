// SPDX-License-Identifier: MPL-2.0
//! # Atari 8-bit SIO bus, 810/1050/XF551 drives, 410/1010 recorder and `P1:` printer
//!
//! # Used in
//!
//! Atari 400, 800, 600XL, 800XL, 65XE, 800XE, 130XE and XEGS, NTSC and PAL.
//! The tags name the implementation phase; every device is specified here.
//! Drives: Atari 810, Atari 1050 and a generic double-density drive (first
//! milestone); US Doubler and XF551 high speed (later). Recorder: Atari
//! 410/1010, reading (writing later). Printer: capture of what the computer
//! sends to `P1:` (later). This header owns the wire protocol, the behaviour of
//! these devices and their timing. Image file layouts (ATR, XFD, ATX, CAS,
//! XEX) belong to the media module. Printer mechanisms and fonts (820, 1025,
//! 1029), modems, the 850, drive CPUs, uploaded drive code and `SIOV` patches
//! are out of scope.
//! # Overview
//!
//! SIO is an asynchronous serial bus driven by the computer's POKEY. Frames
//! are 8N1, least significant bit first, nominally 19,200 baud \[1 p.217]
//! (official). A device never shares a clock with the computer: it times its
//! own bits and samples `DATA OUT` itself, so a rate mismatch fails as it does
//! on hardware.
//!
//! All times are in slot units, using the same profile counts on NTSC and
//! PAL (U-3320). "Cycle" in the tables means one slot. The connector
//! supplies the time grid. A slot on the computer is 90 board ticks (1,789,772.5 Hz NTSC, about 1,773,447 Hz PAL). The drives hold no CPU: each is a state machine over a
//! command, a head, a spinning angle and a one-frame buffer. All of it is
//! savestate data, and nothing reads host time or host randomness.
//!
//! # Line map
//!
//! ```text
//! SIO line    Board connection                 Level and use
//! DATA OUT    POKEY serial output              read by every device
//! DATA IN     POKEY serial input (SID)         wired AND of every device, idle 1
//! CLOCK IN    POKEY external clock input       no in-scope device; held 1
//! CLOCK OUT   POKEY serial clock output        ignored by in-scope devices
//! COMMAND     PIA CB2                          asserted while CB2 drives 0
//! MOTOR       PIA CA2                          recorder motor on while CA2 is 0
//! PROCEED     PIA CA1                          no in-scope device; held 1
//! INTERRUPT   PIA CB1                          no in-scope device; held 1
//! ```
//!
//! The wiring is official \[1 p.217]. CB2 or CA2 configured as an input leaves
//! its line at 1, so both are off after reset.
//!
//! # Command frame
//!
//! ```text
//! Byte 0   device    $31..$34 = D1:..D4:
//! Byte 1   command
//! Byte 2   AUX1      sector low
//! Byte 3   AUX2      sector high
//! Byte 4   checksum  8-bit sum of bytes 0..3 with the carry added back
//! ```
//!
//! The checksum adds each carry back into bit 0 (a ones' complement sum), so
//! only an all-zero block sums to 0 \[1 p.218]. Data frames use the same sum
//! over their payload, followed by it.
//!
//! Phases, in order: command frame, `ACK` `$41` or `NAK` `$4E`, data frame to
//! the drive with its own `ACK`/`NAK` (writes), operation, `Complete` `$43` or
//! `Error` `$45`, data frame from the drive (reads). A read-class command sends
//! its data frame after `Error` too \[1 p.224].
//!
//! Computer-side windows, from the OS and the protocol; the drive does not
//! enforce them except where a quirk says so \[1 p.219-221] (official):
//!
//! ```text
//! COMMAND asserted to first frame byte     750..1600 us
//! end of frame to COMMAND negated          650..950 us
//! COMMAND negated to ACK/NAK               0..16 ms (OS gives up after)
//! ACK to computer's data frame             1.0..1.8 ms
//! data frame to data ACK/NAK               0.85..16 ms
//! ACK to Complete/Error                    at least 250 us
//! operation timeout                        DTIMLO x 64 frames ($0F; format: status byte 2)
//! ```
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
//! ## Bus and framing
//!
//! 1. **Device receiver.** A falling edge on `DATA OUT` starts a byte. The
//!    drive samples data bit `n` at `(n + 1.5) x Trx` after the edge, stages
//!    the byte at `8.5 x Trx` and admits it at `9 x Trx`. It does not check
//!    the stop bit \[2 `siomanager.cpp:948-964`]. It rearms at
//!    `9.5 x Trx`; if the line is still low, it waits for high first. `Trx` is
//!    94 at standard speed, and the profile's high-speed cell (US Doubler 34,
//!    XF551 and generic 45) at high speed. This is a choice: the reference
//!    accepts command frames whose bit cell is 91..98 cycles (U-3321).
//! 2. **Drive transmitter.** Start bit low for `T`, eight data bits, then high
//!    until the next start bit `B` after the previous one. "Slot at `t`" below
//!    means a start bit beginning at `t`; a slot lasts `B`.
//! 3. **Frame collection.** Asserting `COMMAND` empties the frame buffer. Bytes
//!    decoded from then on are stored up to five; more are ignored. Bytes that
//!    arrive after negation still count if at least one arrived while asserted.
//!    The frame is evaluated at `t0`, the later of negation and the end
//!    of the fifth byte's last data cell. On a tie, admit that byte before
//!    processing negation. See the family ADR for the complete tie matrix
//!    (U-3331).
//!    With fewer than five bytes it is dropped at the next assertion
//!    \[2 `siomanager.cpp:1674-1760`].
//! 4. **Silence.** A wrong checksum, another device id, a unit that is not
//!    attached or a wrong bit rate produces no byte at all \[1 p.223]
//!    (official). The XF551 also ignores a frame whose `COMMAND` was negated
//!    before the end of the fifth byte's last data cell \[3]
//!    \[2 `siomanager.cpp:893`].
//! 5. **Busy drives are deaf.** From an accepted frame until its last byte, a
//!    drive ignores `COMMAND`. A drive waiting for a data frame waits forever
//!    and counts any bytes on `DATA OUT`, including later command frames, until
//!    the expected length arrives \[2 `siomanager.cpp:885-946`] (810 behaviour,
//!    \[1 p.225]).
//! 6. **ACK.** Slot at `t0 + A` (U-3329).
//! 7. **NAK for a command.** Slot at `max(E + Nf, D + Nc)`, `E` the end of the
//!    last data bit of byte 4 and `D` the negation. A NAK leaves the drive
//!    status alone for an unsupported command, and sets status bit 2 for a bad
//!    sector number. The reference sends the NAK of a bad *read* sector at `t0`
//!    with no delay; we use the common rule (U-3326).
//! 8. **Data frames to the drive.** The computer's payload plus checksum. The
//!    `ACK` or `NAK` slot starts 1530 cycles after the checksum byte's stop
//!    cell ends. A bad checksum gets `NAK` and ends the command with no `Complete`
//!    \[2 `siomanager.cpp:967-990`].
//! 9. **No gap after Complete/Error.** At standard speed the first data byte
//!    takes the slot right after `C`/`E`, so the computer must keep receiving
//!    \[1 p.221]. At high speed it starts `G` cycles after that slot ends.
//! 10. **High speed, US Doubler.** A command frame sent at the high rate
//!     (POKEY divisor 10) makes every byte of that command high speed. Divisor
//!     40 still works \[1 p.281].
//! 11. **High speed by command bit 7 (XF551, generic).** The command frame and
//!     its `ACK`/`NAK` use 19,200 baud; a frame sent at the high rate gets no
//!     answer. Bit 7 of the command moves `Complete`/`Error`, both data frames
//!     and the `ACK`/`NAK` of a data frame to the high rate. `$A1`, `$A2`,
//!     `$CE`, `$CF`, `$D0`, `$D2`, `$D3`, `$D7` and `$E6` (generic only) are
//!     `$21`, `$22`, `$4E`, `$4F`, `$50`, `$52`, `$53`, `$57` and `$66` with
//!     that bit. One exception: on the XF551 `$A1` stays at 19,200
//!     \[2 `disk.cpp:508`, `816-865`, `2464-2470`].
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
//! 35. **Writes preserve the original image.** The drive applies its
//!     mutation to the mounted disk's working delta at the device effect.
//!     The session commits only confirmed generations of that delta.
//!
//! ## Program recorder
//!
//! 36. **Passive device.** No commands; it only drives `DATA IN` and follows
//!     `MOTOR` \[1 p.267] (official).
//! 37. **Transport.** The tape position advances only while play (or record) is
//!     engaged, `MOTOR` is on, a tape is loaded and the end is not reached. It
//!     starts and stops at once. A loaded or power-cycled recorder is rewound
//!     with play engaged, so a boot from tape needs no transport event
//!     \[5 `cassette.cpp:221-238`, `1336-1399`]. Stop, play, rewind and forward
//!     are host events; transport and position are savestate data.
//! 38. **Sample clock.** One tape sample is 56 cycles (31,960 Hz NTSC). The
//!     first sample is taken 1 cycle after the motor starts running, then one
//!     every 56 cycles. No wow or flutter (U-3324).
//! 39. **Carrier.** The media module supplies one logical level per sample: 1
//!     for mark (5327 Hz tone, leader and gaps), 0 for space (3995 Hz). Stored
//!     bytes are start 0, eight data bits from bit 0, stop 1
//!     \[1 p.486] (official). The computer records the same tones with two-tone
//!     mode, `AUDF1 = 5`, `AUDF2 = 7`; 600 baud is `AUDF3/4 = $05CC`.
//! 40. **Demodulator.** At position `p` the recorder counts ones among samples
//!     `p-8 .. p+7`: more than 10 drives 1, fewer than 6 drives 0, otherwise the
//!     level holds; samples outside the tape are 1. After a seek the first level
//!     is 1 if the count is 8 or more \[5 `cassette.cpp:1746-1766`,
//!     `cassetteimage.cpp:71-125`] (U-3324). POKEY does the byte framing and the
//!     OS measures the baud rate from this same line.
//! 41. **Not running** (motor off, stopped or past the end), the recorder
//!     releases `DATA IN` to 1. A restart continues from the held position and
//!     level.
//!
//! ## Printer capture
//!
//! 42. **Device.** A printer answers device id `$40` (`P1:`) at standard speed
//!     with two commands: `$53` status and `$57` write. It stays silent for any
//!     other command, unlike a drive \[2 `printer.cpp:253-292`] (U-3330).
//! 43. **Timing.** `T` is 93 and `B` 932 cycles. The command `ACK` or `NAK` slot
//!     starts at `t0`. After a status `ACK`, the `C` slot starts 450 cycles
//!     after that slot ends and four bytes and a checksum follow. The status of
//!     the generic printer is `00 00 10 00` \[2 `siomanager.cpp:522-535`,
//!     `1214-1220`, `printer.cpp:351-357`] (single-source, U-3330).
//! 44. **Write.** `AUX1` is the orientation: `$4E` normal, 40 bytes, or `$53`
//!     sideways, 29 bytes; anything else gets `NAK` \[1 p.229]
//!     \[2 `printer.cpp:747-754`]. The data frame follows quirk 8, and the `C`
//!     slot starts 450 cycles after the data ACK slot ends. The printer is never
//!     busy and never reports `E`.
//! 45. **Capture.** The device hands the host the raw payload up to and
//!     including the first `$9B`, or all of it when there is none (a partial
//!     line), with the orientation byte. Turning those bytes into text or a
//!     picture is host presentation; the reference drops bit 7 and other control
//!     codes and turns `$9B` into a newline \[2 `printer.cpp:759-840`]. Real
//!     models differ: the 820 reports `80`, its last `AUX1`, `06`, `00` as
//!     status \[2 `printer.cpp:881-890`].
//!
//! # Test vectors
//!
//! Checksums (command frames, then data):
//!
//! ```text
//! 31 53 00 00 -> 84        31 21 00 00 -> 52        34 50 69 01 -> EE
//! 31 52 01 00 -> 84        31 57 D0 02 -> 5B        31 4E 00 00 -> 7F
//! 128 x $FF   -> FF        bytes 0..127 -> DF       all zero    -> 00
//! ```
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
//! Tape, motor on at cycle 0, samples mark except a space run:
//!
//! ```text
//! space at samples 100..152   DATA IN 0 from p=103, 1 from p=156
//! space run of 10 samples     DATA IN stays 1
//! space run of 11 samples     DATA IN drops
//! p is driven at cycle 1 + 56 x p
//! motor off before sample 120 DATA IN 1; next sample remains 120
//! CPU motor-off on sample 120 sample 120 advances the transport, then DATA IN is released
//! ```
//!
//! Printer, `t0 = 0`:
//!
//! ```text
//! command 40 53 00 00 -> 93      command 40 57 4E 00 -> E5      40 57 53 00 -> EA
//! status reply 00 00 10 00, checksum 10
//! status slots: ACK 0, C 1382, data 2314 3246 4178 5110 6042, idle 6974
//! write payload 41 9B 20 20 ... (40 bytes) is captured as 41 9B
//! ```
//!
//! # Known unknowns
//!
//! - U-3320: drive mechanics on the computer's clock in PAL.
//! - U-3321: accepted bit-rate window of a drive's receiver.
//! - U-3322: command and data frame error bits of drive status.
//! - U-3323: controller status values where the manual and Altirra differ.
//! - U-3324: recorder demodulator response and tape speed variation.
//! - U-3325: spin-up, spindle speed and power-on angle.
//! - U-3326: timing of the NAK for a read with a bad sector number.
//! - U-3327: format duration and format without a disk.
//! - U-3328: identity of the generic double-density drive.
//! - U-3329: which edge of the ACK byte the measured ACK delay refers to.
//! - U-3330: printer response delays and unsupported commands.
//! - U-3331: SIO sampling at coincident line and strobe boundaries.
//!
//! # References
//!
//! 1. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition,
//!    chapters 9 and 10 and appendix C, cited by printed page.
//!    <https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf>
//! 2. Altirra 4.40 source, `src/Altirra/source/`: `disk.cpp`, `siomanager.cpp`,
//!    `printer.cpp` (behaviour read only). <https://virtualdub.org/altirra.html>
//! 3. Altirra 4.40, `src/Altirra/source/diskprofile.cpp:135-311`, the profile
//!    columns.
//! 4. Altirra 4.40, `src/ATIO/source/diskimage.cpp`, default interleave.
//! 5. Altirra 4.40, `src/Altirra/source/cassette.cpp` and
//!    `src/ATIO/source/cassetteimage.cpp`.
//! 6. Atari800, `src/sio.c`, commit `c85992c782f0ba04133e437e7d676b9f409c9936`.
//!    It is byte-level with scanline delays and a timed rotation only for some
//!    protected images. It documents status bits 0 and 1 in a comment and never
//!    sets them. It is a comparison, not the contract.
//! 7. MAME, `src/devices/bus/a800/sio/atarifdc.cpp`, commit
//!    `83e7f7b5b91124bb5ce351468b944e8415277726`: a byte-level drive with
//!    fixed serial delays and no rotation, retries or profiles. MAME also
//!    runs 810 and 1050 firmware (`atari810.cpp`, `atari1050.cpp`); neither
//!    was run for this header. Comparison only.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod bus;
pub mod delta;
pub mod media;
