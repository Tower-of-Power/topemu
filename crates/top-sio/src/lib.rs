// SPDX-License-Identifier: MPL-2.0
//! # Atari 8-bit SIO bus, 410/1010 recorder and `P1:` printer
//!
//! # Used in
//!
//! Atari 400, 800, 600XL, 800XL, 65XE, 800XE, 130XE and XEGS, NTSC and PAL.
//! The tags name the implementation phase; every device is specified here or
//! with the unit that implements it. Recorder: Atari 410/1010 transport,
//! data recording and playback, and audio playback. Printer: capture of what the computer
//! sends to `P1:`. This header owns the wire protocol and the behaviour and timing of
//! the recorder and printer. The disk drives (their status, profiles, quirks
//! 10-35 and vectors) are specified in `top_a8::drive`, which implements
//! them. Image file layouts (ATR, XFD, ATX, CAS, XEX) belong to the media
//! module. Printer mechanisms and fonts (820, 1025, 1029), modems, the 850,
//! drive CPUs, uploaded drive code and `SIOV` patches are out of scope.
//!
//! # Overview
//!
//! SIO is an asynchronous serial bus driven by the computer's POKEY. Frames
//! are 8N1, least significant bit first, nominally 19,200 baud \[1 p.217]
//! (official). A serial device times its own bits and samples `DATA OUT`
//! itself. The cassette data track carries the separate FSK signal in
//! quirks 39 and 47.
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
//! AUDIO IN    analogue board mix               recorder program audio (quirk 51)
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
//!
//! Quirks 10-35 (high speed, commands, spindle and head, read, put, write and
//! format) are in `top_a8::drive`.
//!
//! ## Program recorder
//!
//! 36. **Passive device.** No commands. It follows `MOTOR`, receives
//!     `DATA OUT` in record, and supplies `DATA IN` and analogue audio
//!     in play \[1 §9.17] \[8 §9 and Appendix K] (official).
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
//!     status \[2 `printer.cpp:881-890`]. The model hands the line over when
//!     the data frame passes its checksum (U-3330).
//!
//! ## Program recorder recording and audio (continued)
//!
//! 46. **Record engagement and pins.** The host Record action represents
//!     latching RECORD and PLAY together. It selects record instead of
//!     playback at the current position. It takes writable media and asserted
//!     MOTOR to move and write. The ADR's logical MOTOR is active low
//!     at CA2. The board inverts this for the physical motor-enable signal at
//!     SIO pin 8. The recorder consumes POKEY SOD on pin 5 and ignores
//!     COMMAND and the SIO clocks. While recording it releases DATA IN
//!     (pin 3), including during mark and space. Other SIO devices can still
//!     pull SID low. The OS cannot sense the mechanical key positions and
//!     the recorder gives no command acknowledgement. Play, Stop and seeks
//!     leave record mode. So does ejecting or changing the tape, and a
//!     newly mounted tape never starts out recording. The same-tick order
//!     in ADR-0039 §4 applies (official for wires/keys \[8], single-source
//!     Altirra for SID and transport \[5]; writable-media gating, seek and
//!     eject behavior are project choices).
//! 47. **From SOD to tape level.** In SKCTL two-tone mode the shifter bit
//!     selects a tone, and Force BREAK selects space. At the stock timer
//!     settings in quirk 39, SOD toggles every 168 slots for mark or 224
//!     for space. The recorder's data head writes the waveform. The
//!     playback discriminator recovers the logical level by comparing
//!     the two tone bands. The transmitted byte uses 8N1 with nominal
//!     600 baud (2,982 slots per cell at the stock divisor,
//!     2 × (1484 + 7)), independent
//!     of the carrier frequency (official \[8], single-source manual
//!     \[1 pp.115–116, §9.17, Appendix C]). Altirra's record path uses a
//!     POKEY byte callback and the transmitted bit period to make nominal
//!     baud byte spans; its motor-on time outside bytes produces mark
//!     spans. This describes the reference's standard recording, with
//!     custom waveforms and interrupted bytes outside that comparison
//!     (single-source \[5]\[9]).
//!
//!     TopEmu's wire-level profile projects the waveform onto the same
//!     tape level stream that playback consumes. Sample the final SOD at
//!     +1 slot and then every 56 slots while recording. A scheduled sample
//!     coincident with CPU MOTOR off consumes one more tape position;
//!     for that sample use the SOD settled in the receiver phase. A
//!     same-tick host Stop cancels it. Compare squared tone magnitudes
//!     of the 24 samples at offsets −12 through +11 from the position:
//!     bin 4 is mark, bin 3 is space. Treat low and high as −1 and +1;
//!     use zero for absent samples outside the current contiguous record
//!     interval. The kernel is a constant integer table, with no float or
//!     trigonometry at run time: `C[n] = round(32768 × cos(2πn/24))`,
//!     whose first quarter, n = 0…6, is 32768, 31651, 28378, 23170,
//!     16384, 8481, 0; the rest follows by cosine symmetry. For each bin
//!     k and sample j = 0…23, oldest first, the cosine coefficient is
//!     `C[kj mod 24]` and the sine coefficient `C[(kj + 18) mod 24]`.
//!     Sum the samples times each separately and compare the sums of
//!     squared components using signed 64-bit arithmetic.
//!     The stronger band wins and a tie holds the previous decision,
//!     initially mark. Delay the decision by 11 samples and flush the
//!     outstanding positions with zero padding when the interval ends.
//!     Padding consumes no tape time. Clear the detector history before a
//!     new interval. This is a project projection based on \[1 Appendix C]
//!     (U-3338). Apply quirk 40 during subsequent playback.
//! 48. **Leader and gaps.** Guest software controls the leader, record
//!     framing and inter-record times. For the stock C: handler, expect a
//!     roughly 20-second mark leader, then data records and EOF. A record
//!     has two $55 sync bytes, a type, 128 payload bytes and a checksum.
//!     The pre-record mark is about 3 s in stop/start mode and 0.25 s
//!     in continuous mode. The post-record interval depends on motor and
//!     guest timing and can contain an unspecified waveform. Capture the
//!     actual motor-on signal, including any idle mark, and hold position
//!     across motor-off time. A stopped motor adds no gap. The virtual
//!     transport inserts no fresh leader on Record or MOTOR on (official
//!     OS framing \[8 §5 and Appendix K], single-source for instantaneous
//!     motor policy \[5], physical edge effects U-3338).
//! 49. **Overwrite and growth.** Replace only positions traversed during
//!     record. Preserve the prefix and any unwritten suffix at their old
//!     offsets. Recording past the current logical end extends the
//!     writable virtual tape until its fixed capacity. Any unwritten
//!     extension before a write is mark. Full capacity stops writes and
//!     holds the cursor, without wrap, a SIO error byte or a fabricated
//!     acknowledgement. The reference similarly overwrites in place,
//!     fills holes with mark and caps extension at $1FFFFFFF samples,
//!     reserving headroom near the end for its byte writer
//!     (single-source \[5]\[9]). Physical erase-head lead, run-on and
//!     end-of-reel effects are U-3338. The project clips at the sample
//!     boundary given in quirk 52.
//! 50. **CAS export.** CAS is a host representation of the data track.
//!     Altirra writes whole standard spans as `baud` and `data`, with
//!     the preceding mark gap in milliseconds in the data header, and
//!     exports irregular/trimmed spans as `fsk ` (single-source \[5]).
//!     The project baseline can export the entire edited track as
//!     `FUJI` followed by `fsk ` chunks. Here `fsk ` carries logical
//!     levels, never SOD half-waves. Each chunk has an optional mark gap
//!     in milliseconds (zero suffices) followed by alternating space
//!     and mark durations in 100 µs units, little-endian u16, starting
//!     with a zero space duration if the first run is mark. Quantize
//!     cumulative edge times within each chunk at the media rate
//!     3,579,545/112 samples/s (nearest unit, half up), then difference
//!     those edge times. Use
//!     zero-length opposite runs to continue long same-level runs and
//!     split chunks before the u16 byte count overflows. Restore starting
//!     polarity at each split. Use a cumulative time origin per chunk
//!     as the reader does. Cap the final quantized endpoint so it decodes
//!     to no more samples than that chunk covers; clamp earlier edges
//!     to it as needed. This bounds decoded length even when the file
//!     contains many chunks. CAS quantizes edges, so compare recovered
//!     bytes and levels away from transitions after re-import. The
//!     first `fsk ` chunk prevents the existing reader from applying its
//!     10 s first-`data` minimum. On re-import it still appends its
//!     two-second mark trailer. Reserve room for that trailer at export
//!     (project choices based on `media/cas.rs` and U-3345).
//! 51. **Audio track and mixer.** On each side the physical left track is
//!     voice/music and the right track is FSK data. In playback the
//!     amplified left channel returns over SIO pin 11 (computer AUDIO
//!     IN). It is a mono board input independent of POKEY SID and bypasses
//!     POKEY's channel registers. MOTOR off cuts audible playback
//!     (official \[8], single-source \[1 §9.17] and \[10]). CAS has no
//!     authentic audio track and is silent by default. Stereo waveform
//!     imports (WAV, or FLAC/Vorbis in the reference) supply left for
//!     audio and right for data. A mono data import has no separate
//!     program audio. Altirra optionally monitors the data waveform
//!     and uses a default cassette mix gain of 0.5. These rules apply
//!     when an audio-capable tape is provided (single-source \[5]\[9]).
//!
//!     Route the signed sample at the playback position to the board
//!     sum with POKEY and CONSOL before board coupling and mono-to-stereo
//!     presentation (ADR-0039 §6). In the project profile use half the
//!     normalized input level, with the same 56-slot tape clock, mono
//!     and no monitoring by default. Output zero while stopped,
//!     winding, recording, unmounted, or beyond the audio's length.
//!     Close the previous mixer interval at each level/gate change.
//!     Preserve audible synchronization across seeks, resume and
//!     restore. Use silence over areas overwritten by recording when
//!     a source has program audio. Altirra instead replaces those audio
//!     spans with blank/standard data representations; exact hardware
//!     erasure, gain, filtering and motor clicks are U-3339
//!     (single-source \[5]\[9]; project mixer policy).
//! 52. **Bounded mutable media and confirmation.** No writable tape is
//!     longer than $1FFFFFFF − 63,921 = 536,806,990 positions. The
//!     subtracted positions are the allowance for the reader's two-second
//!     trailer (63,920 samples, rounded up here for the capacity
//!     calculation). A longer source is playable read-only. A working
//!     block that large is not allocated: fix the capacity at launch to
//!     the larger of the source's logical length and 30 minutes, one side
//!     of a C-60, ceil(1800 × 3,579,545 / 112) = 57,528,402 positions
//!     (the 30 minutes are a project choice). Give each writable manifest
//!     tape its own fixed-size media-backed block per ADR-0039 §§4 and 6,
//!     keyed by manifest index + 1, at most 255, on a block path of its
//!     own chosen by the machine. At 30 minutes one packed data bit per
//!     position is 7,191,051 bytes. Only a source with program audio has
//!     as many bytes again, one bit per position to mark overwritten
//!     audio.
//!     WAV/other source PCM stays immutable. Empty writable media starts
//!     with zero logical length; initial writable contents come from the
//!     mounted base plus any validated saved revision. Mount identity and
//!     generation, logical end, write cursor, transport, sample/pending
//!     detector state, mixer phase and held sample, and dirty generation
//!     all participate in restoration. A pending sample or flush belongs
//!     to its current mount generation. Record the capacity, format and
//!     initial revision in identity. Store the working block and scalars
//!     in the state layout. The recorder publishes edits to this working
//!     revision; the session stages them at cuts and only the host
//!     persists a confirmed revision, atomically and bound to the base
//!     identity. Retain the dirty revision on eject, retry a failed write
//!     by generation and detach persistence for a divergent rewind.
//!     Serialize CAS for host export, without placing variable-length
//!     CAS bytes in state or rewriting the base image. A durable revision
//!     retains exact packed levels and any audio overwrite bits so that
//!     reopening it does not accumulate CAS quantization (project policy).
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
//! Recording and audio vectors:
//!
//! - At +1 and each +56 slots, feed square waves with half-periods 168
//!   and 224 slots. Away from the start/end windows, recover all mark
//!   and all space respectively for either starting polarity. If given
//!   24 constant samples with a preceding mark decision, retain mark.
//!   Check that a full recording leaves SID released.
//! - Emit 20 s of nominal NTSC mark and then bytes $55, $00 and $FF
//!   at 600 baud. Their cells (time order) are `0101010101`,
//!   `0000000001`, `0111111111`. Record, stop, export and re-import.
//!   Playback through quirk 40 and 8N1 must recover those three bytes
//!   in order. A shorter first mark interval, e.g. 1 s, must remain
//!   near 1 s on re-import, with no synthetic 10 s leader.
//! - Parse an `fsk ` chunk with aux 0 and LE16 widths 0, 100, 17,
//!   17. Expect mark through sample 319, space at 320–373 and mark
//!   from 374 (including the appended trailer).
//! - Starting with 200 marks, overwrite positions 50–99 with stable
//!   space and preserve both untouched ranges. Then write starting
//!   at 190 for 20 samples and check length 210. With a fixture
//!   capacity of 204, check length and cursor saturate at 204. Test
//!   the block separately from detector transients.
//! - With a record sample due at `t`, sweep motor-off MMIO at
//!   `t−1/t/t+1`. The latter two include the sample at `t`.
//!   A host Stop at `t` excludes it. Restore with pending decisions
//!   before Stop and compare final levels, cursor and exported CAS.
//!   Rollback across a dirty unconfirmed cut emits no durable write;
//!   confirming and then retrying the same generation commits it once.
//! - With left PCM +8192 and right carrying $55, the tape adds +4096
//!   in the same signed scale before coupling when playing, regardless
//!   of the SID level. Flip Play to Record or drop MOTOR at a sample
//!   boundary and check zero tape contribution from that tick. A CAS
//!   with the same $55 is silent. Seek and restore the stereo source
//!   and compare tape position and the subsequent mixer samples.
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
//! - U-3324: recorder demodulator response and tape speed variation.
//! - U-3329: which edge of the ACK byte the measured ACK delay refers to.
//! - U-3330: printer response delays and unsupported commands.
//! - U-3331: SIO sampling at coincident line and strobe boundaries.
//! - U-3338: recording discriminator and transport boundary effects.
//! - U-3339: physical audio gain, erasure and switching transients.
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
//! 8. Atari, *Home Computer Technical Reference Notes*, C016555 (1982),
//!    OS manual §5 (cassette file structure), §9 Fig. 9-4 and Appendix K.
//!    <https://manuals.plus/m/aa6fa84297d59cb6c6e12ad18f39e1b170da9e843867a4a8a55502f30bb0cdf2>
//! 9. Altirra 4.40, `src/Altirra/source/cassette.cpp:529-563,1171-1202,
//!    1209-1287,1336-1395,1617-1688`; `src/ATAudio/source/pokey.cpp:1195-1202`;
//!    `src/ATIO/source/cassetteimage.cpp:678-713,926-1245,1399-1443,
//!    1568-1578,1620-1640,1659-1686,1790-2120`;
//!    `src/ATIO/source/tapepiecetable.cpp:155-173,224-248,738-749`;
//!    `src/h/at/atio/cassetteimage.h:35-66`;
//!    `src/ATAudio/source/audiooutput.cpp:394`.
//! 10. Atari, *1010 Cassette Recorder Field Service Manual*, FD 100223,
//!     Rev. 02 (September 1983), Section One and 1010S/1010C schematics.
//!     <https://atari8.com/hardware/atari-410-1010-recorder-service-manuals>
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod bus;
pub mod delta;
pub mod media;
pub mod tape;
