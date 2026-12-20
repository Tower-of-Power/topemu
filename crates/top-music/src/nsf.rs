// SPDX-License-Identifier: MPL-2.0
//! Nintendo Sound Format (NSF v1, NSF2, and NSFe)
//!
//! # Used in
//!
//! TopEmu's Music tab and NES-family music player board (M-NES C13, #860).
//! The input is a music container, handled outside the game cartridge and FDS
//! disk-image loaders. (Project contract.) \[1]
//!
//! # Overview
//!
//! NSF containers supply 6502 code and data plus entry points and playback
//! parameters. The player runs that code on the selected NES-family CPU/APU
//! profile and mixes the APU with the requested expansion audio. NSF v1 and
//! NSF2 use the same fixed header. NSF2 adds feature flags and an optional
//! chunk suffix. NSFe uses chunks for both the program and metadata.
//! (Published format.) \[2]\[3]\[4]
//!
//! The evidence labels below identify published format rules, behavior
//! observed in a single reference implementation, and TopEmu policy where
//! the player has discretion. Pinned Mesen2 is the legacy playback reference.
//! The published extensions supply the contract for features it lacks. \[2]\[3]\[4]\[5]\[6]\[7]
//!
//! # Register / port map
//!
//! NSF header (exactly 128 bytes). Addresses, periods, and program length
//! are little-endian. (Published format.) \[2]\[3]
//!
//! ~~~text
//! Offset       Bytes  Meaning
//! $000-$004      5   Magic "NESM\x1a"
//! $005           1   Version $01 (NSF v1) or $02 (NSF2)
//! $006           1   Song count, 1..255
//! $007           1   Initial song number, 1..count
//! $008-$009      2   Load address
//! $00A-$00B      2   INIT address
//! $00C-$00D      2   PLAY address
//! $00E-$02D     32   Title, NUL-terminated and NUL-padded
//! $02E-$04D     32   Artist, NUL-terminated and NUL-padded
//! $04E-$06D     32   Copyright, NUL-terminated and NUL-padded
//! $06E-$06F      2   NTSC PLAY period in microseconds
//! $070-$077      8   Initial 4 KiB bank numbers
//! $078-$079      2   PAL PLAY period in microseconds
//! $07A           1   Region: bit 0 selects PAL (clear selects NTSC);
//!                    bit 1 enables both; bits 2-7 reserved (zero)
//! $07B           1   Expansion flags: bits 0..5 are VRC6, VRC7, FDS,
//!                    MMC5, Namco 163, Sunsoft 5B, respectively;
//!                    bit 6 requests VT02+ audio; bit 7 reserved (zero)
//! $07C           1   NSF2 features (ignored in v1), bits 0-3 reserved (zero):
//!                    4 IRQ; 5 second INIT may run indefinitely;
//!                    6 suppress host PLAY calls; 7 mandatory suffix parsing
//! $07D-$07F      3   Program byte count from $080 (zero means through EOF)
//! $080 onward    n   Program bytes, then suffix if a boundary is supplied
//! ~~~
//!
//! The nominal entry and load addresses are $8000–$FFFF. An FDS file can
//! also load and place its entry points at $6000–$7FFF. Suppressed PLAY
//! has no callable entry to validate. Fixed fields hold at most 31 text bytes
//! plus NUL and use <?> for unknown values. NSF v1 has legacy ASCII, CP932 and
//! CP1252 material. NSF2 and NSFe use UTF-8 by convention, with ASCII in the
//! fixed fields for legacy readers. \[2]\[3]\[4]
//!
//! CPU bus view. The audio ports exist only for their selected device.
//! A bank register takes an eight-bit bank number. (Published format.) \[2]\[3]
//!
//! ~~~text
//! Address        Access  Function
//! $0000-$07FF    R/W     CPU RAM, includes stack at $0100-$01FF
//! $4000-$4013    W       APU channel controls
//! $4015          R/W     APU status/enable
//! $4017          W       APU frame counter
//! $401B/$401C    R/W     NSF2 IRQ timer reload, low/high byte
//! $401D          R/W     NSF2 IRQ timer status/acknowledge or enable
//! $4040-$4092    varies  FDS wavetable and sound controls
//! $4800/$F800    R/W,W   N163 data/address
//! $5000-$5015    W       MMC5 audio
//! $5205-$5206    R/W     MMC5 multiplier inputs / low and high result
//! $5C00-$5FF5    R/W     MMC5 expansion RAM
//! $5FF6-$5FF7    W       FDS banks at $6000-$6FFF and $7000-$7FFF
//! $5FF8-$5FFF    W       Banks at $8000, $9000, $A000, $B000, $C000,
//!                        $D000, $E000, $F000 (4 KiB each, in order)
//! $6000-$7FFF    R/W     Work RAM (can be banked with FDS)
//! $8000-$FFFF    R       Program by default; FDS adds writes through $DFFF
//! $9000-$9003    W       VRC6 pulse 1 and global control
//! $A000-$A002    W       VRC6 pulse 2
//! $B000-$B002    W       VRC6 saw
//! $9010/$9030    W       VRC7 select/data
//! $C000/$E000    W       Sunsoft 5B select/data
//! $FFFA-$FFFD    R       Player-owned NMI/reset vectors with NSF2 bit 4 or 5
//! $FFFE-$FFFF    R/W     Guest IRQ vector overlay with NSF2 bit 4
//! ~~~
//!
//! NSFe framing starts with the ASCII magic "NSFE". Each chunk has a u32
//! little-endian payload length, a case-sensitive ASCII FourCC, then exactly
//! that many payload bytes. There is no alignment padding. Offsets below
//! are relative to the payload. (Published format.) \[4]
//!
//! ~~~text
//! FourCC  Payload
//! INFO    +0/+2/+4 u16 load/INIT/PLAY; +6 u8 region as $07A;
//!         +7 u8 expansion flags as $07B; +8 u8 physical song count;
//!         +9 optional u8 initial physical song (zero-based, defaults to 0).
//!         At least 9 bytes; ignore bytes past the defined fields.
//! DATA    Raw program bytes, beginning at INFO's load address if linear.
//!         Can be empty; banking can address at most 256 x 4 KiB.
//! NEND    End marker. Usually empty; payload and any following bytes ignored.
//! BANK    Eight initial bank values in $5FF8-$5FFF order. Presence selects
//!         banking even if all are zero. Zero-fill missing bytes, ignore extras.
//! RATE    +0 u16 NTSC, +2 optional u16 PAL, +4 optional u16 Dendy, all in
//!         microseconds. Missing Dendy falls back to PAL, including its default.
//! NSF2    One byte with the same feature flags as $07C. NSFe has no version
//!         byte or nested suffix. The chunk stream already carries its metadata.
//! VRC7    One device byte (0 VRC7, 1 YM2413), then optionally 128 or 152
//!         patch bytes. Patch 0 occupies the first eight bytes and is expected
//!         to be zero. The extra 24 bytes cover YM2413 rhythm instruments.
//!         With no table, use the device's default patches.
//! plst    One zero-based physical song ID per playlist position. Can omit
//!         songs or repeat IDs. The payload size is the number of positions.
//! psfx    One zero-based physical song ID per sound-effect entry; repeats
//!         are allowed. Can mark those tracks or provide a second playlist.
//! time    Signed i32 milliseconds per physical song until fade starts.
//!         Zero starts fading immediately. Negative/missing means default.
//! fade    Signed i32 milliseconds per physical song for the fade.
//!         Zero ends immediately at the fade boundary. Negative/missing means
//!         default. Ignore values beyond the physical song count for both lists.
//! tlbl    NUL-terminated UTF-8 track labels in physical song order.
//!         Missing labels use player defaults. Ignore extras.
//! taut    NUL-terminated UTF-8 track authors in physical song order.
//!         Missing authors are empty. Ignore extras.
//! auth    Up to four NUL-terminated UTF-8 strings in positional order:
//!         title, artist, copyright, ripper. Missing fields use defaults.
//! text    One NUL-terminated UTF-8 text string. Accept LF and CRLF newlines.
//! mixe    Repeated records: u8 device ID, i16 gain in millibels (0.01 dB).
//! regn    +0 u8 supported-region mask: NTSC/PAL/Dendy at bits 0/1/2;
//!         bits 3-7 zero. +1 optional u8 preference: 0 NTSC, 1 PAL, 2 Dendy.
//! ~~~
//!
//! # Behaviour and quirks
//!
//! 1. **Program boundaries and compatibility** (published format and project
//!    validation policy). Check the complete NSF header before reading fields.
//!    For either version, a nonzero $07D–$07F gives the exact span of program
//!    data. Check that $080 plus this length fits in the input before loading
//!    it. The suffix begins at that offset with a chunk header and should end
//!    in NEND. The suffix cannot contain INFO, DATA, BANK, or NSF2 because the
//!    fixed header supplies those fields. NSF2 with bit 7 clear and NSF v1 can
//!    run without the suffix, using header fallbacks. For NSF2 bit 7 set,
//!    require a bounded, readable suffix ending at NEND and understanding all
//!    mandatory chunk types. Older readers may reject version 2 or read it as
//!    v1, including the suffix in the program image. Authors can use version 1
//!    and keep the music independent of any appended metadata when the new
//!    metadata is advisory. Pinned Mesen2 reads all bytes after $080 as program
//!    data and implements neither the NSF2 flags nor suffix splitting. \[2]\[3]\[4]\[5]
//!
//! 2. **Linear and banked loading** (published format; zero padding also
//!    single-source Mesen2). An all-zero NSF bank table selects contiguous
//!    loading at the load address. With banking, prepend load address AND
//!    $0FFF zero bytes in the internal image, then append program bytes and
//!    zero-fill the last bank. Bank 0 begins at image offset zero. Each
//!    selected bank contributes its own 4 KiB at the corresponding CPU window.
//!    Apply all eight startup selectors before calling INIT and restore them
//!    on track changes. The ares INL-NSF cartridge board corroborates the
//!    eight page-selection model only. Its $5xxx write decoding is broader
//!    than the music format and it supplies no container playback contract.
//!    \[2]\[4]\[5]\[6]\[8]
//!
//! 3. **FDS and simultaneous expansion audio** (published format and
//!    single-source Mesen2). With FDS banking, seed $5FF6/$5FF7 from table
//!    entries 6/7 as well as seeding $5FFE/$5FFF. FDS allows writes to
//!    $6000–$DFFF and leaves $E000–$FFFF as program reads, subject to player
//!    vectors. Pinned Mesen2 maps banks directly, so writable aliases can
//!    change shared backing bytes and the changes can persist across bank or
//!    track changes. Portable files must avoid relying on either side effect
//!    because copy-on-switch players behave differently. With a linear FDS
//!    load, restore the program bytes that occupy work RAM after clearing it.
//!    Enable each requested chip independently and decode canonical audio
//!    addresses. An audio-port write takes priority over an overlapping FDS
//!    program RAM write. Keep reads of program at ROM-window audio ports.
//!    VRC6 mirrors must leave $9010/$9030 to VRC7, 5B retains $E000 when
//!    present with VRC7 or N163, and $F800 goes to N163 ahead of the 5B data
//!    mirror. The current public bit 6 designation for VT02+ is outside the
//!    six-device player board scope. Report that request as unsupported.
//!    \[1]\[2]\[5]\[6]
//!
//! 4. **Track start and subroutine calls** (published format; Mesen2 reset
//!    behavior where noted). Before INIT, clear $0000–$07FF and the work
//!    RAM at $6000–$7FFF, write $00 to $4000–$4013, write $00 then $0F to
//!    $4015, and write $40 to $4017 for four-step mode with frame IRQ inhibited.
//!    Use the APU register path and leave unrelated CPU I/O alone. Mesen2
//!    additionally disables PPU output/NMI and masks guest APU IRQ delivery,
//!    and its APU clear loop stops at $4012. Set up any FDS program bytes in
//!    the cleared range and the startup banks before the guest call. Pass
//!    the physical track ID in A (header song number minus one for NSF),
//!    region in X (0 NTSC, 1 PAL, 2 Dendy with regn), and zero in Y for
//!    ordinary INIT. The player owns the 6502 stack and return address.
//!    INIT must return via RTS before scheduled playback in the ordinary mode.
//!    PLAY takes no arguments or promised register state. A host trampoline
//!    or an equivalent RTS completion address can detect returns. Mesen2
//!    uses a reset trampoline for INIT and invokes PLAY as an RTS subroutine
//!    inside its own IRQ handler, which returns via RTI. Preserve a running
//!    PLAY across deadlines and skip occupied slots, allowing non-returning
//!    PLAY code such as PCM loops to keep running. In legacy mode, distinguish
//!    masking APU IRQ delivery from the guest's ability to poll $4015.
//!    \[2]\[3]\[4]\[6]
//!
//! 5. **Region and cadence** (published format, Mesen2 compatibility, and
//!    project clock policy). Without regn, NSF/NSFe bit 0 chooses the only
//!    region or suggests a preference if dual. Older players may ignore the
//!    dual-region preference. In TopEmu, regn replaces the legacy mask and
//!    preference. Use a valid selected region, then a supported preferred
//!    region, then the first supported one in NTSC/PAL/Dendy order. RATE
//!    overrides the corresponding header rates when present. For missing or
//!    zero NSF rates use Mesen2's defaults of 16,639 microseconds (NTSC) and
//!    19,997 (PAL). Mesen2 also normalizes the legacy NSF values 16,666/16,667
//!    NTSC and 20,000 PAL to those defaults and uses the PAL period on Dendy.
//!    Keep this legacy NSF normalization separate from explicit NSF2/NSFe
//!    custom rates. NSFe without RATE uses nominal video cadence. Dendy uses
//!    its RATE word when provided and otherwise the resolved PAL cadence.
//!    For a microsecond period p, the call frequency is 1,000,000/p Hz. On
//!    NesTimebase the period is p times the active half-master tick frequency
//!    divided by 1,000,000. The NTSC tick frequency is 472,500,000/11 Hz;
//!    PAL and Dendy use 53,203,425 Hz. The CPU cycle spans 24, 32, or 30
//!    ticks respectively. Carry the rational phase in integer arithmetic
//!    across deadlines on DomainId::Nes and align delivery to the CPU's
//!    available boundary. For nominal video cadence use the profile's exact
//!    frame interval (NTSC full frame 714,736 ticks with rendering off,
//!    PAL/Dendy 1,063,920). Keep PLAY deadlines independent of audio sample
//!    rate and guest IRQ acknowledgment. \[1]\[2]\[3]\[4]\[5]\[6]
//!
//! 6. **NSF2 IRQ timer and vectors** (published format). Bit 4 enables the
//!    programmable IRQ and permits frame-counter/DMC delivery. Before the
//!    first INIT, set CPU I, leave the timer inactive, and seed $FFFE/$FFFF
//!    from the initial program mapping. The guest can replace these bytes
//!    before clearing I. The overlay holds through changes to bank $F000
//!    and takes precedence over overlapping audio writes to the vector.
//!    $401B/$401C expose the low/high reload bytes. A $401D write changes
//!    activity with bit 0. While inactive, the counter is refreshed from
//!    reload each CPU cycle. While active, decrement each CPU cycle. On
//!    underflow latch IRQ and reload, giving a period of reload plus one
//!    cycles (zero reload gives one cycle). A $401D read gives the prior IRQ
//!    latch in bit 7 and active state in bit 0, then acknowledges this timer
//!    alone. Disabling counting does not acknowledge the latch. Other status
//!    bits have no specified meaning. The timer, DMC and frame-counter lines
//!    may assert independently. The player leaves guest I control to the CPU
//!    and guest handlers after the initial setup. Mesen2 uses a private
//!    scheduler IRQ for its PLAY wrapper, acknowledged by a $4100 write.
//!    \[3]\[6]
//!
//! 7. **NSF2 non-returning INIT and suppressed PLAY** (published format).
//!    Bit 5 selects two calls with the same A/X and persistent guest state.
//!    First call INIT with Y=$80 and wait for RTS. Arm the player NMI
//!    mechanism, then call INIT with Y=$81. On RTS from the second call,
//!    enter the player idle loop. On a PLAY deadline an NMI wrapper saves
//!    A/X/Y, calls PLAY as a subroutine, restores the registers, and uses
//!    RTI to resume the interrupted context, including its saved I state.
//!    PLAY returns with RTS. Inhibit nested player NMIs while PLAY is active.
//!    With both bits 4 and 5, IRQ may run during the second INIT if enabled
//!    by the guest and is masked on entry to NMI. Bit 5 reserves the player
//!    vector region even without bit 4. Bit 6 cancels host PLAY delivery with
//!    either INIT mode, so no PLAY NMI is needed, and guest IRQs remain
//!    available if requested. Without bit 5, bit 6 still uses a single
//!    returning INIT. A legacy player can be recognized by INIT Y values
//!    other than $80/$81 when the guest provides a fallback. \[3]
//!
//! 8. **Chunk validation** (published format and TopEmu validation policy).
//!    Require one INFO, then DATA at some point after INFO, then NEND for
//!    standalone NSFe. BANK is a singleton that can be resolved before mapping
//!    DATA. The published placement for time, fade, tlbl, taut and regn is
//!    after INFO. Apply that order to standalone NSFe, and use the fixed NSF
//!    header as INFO for a suffix. Check that each eight-byte chunk header
//!    and full payload fit before inspecting fields. An unknown chunk with
//!    an uppercase ASCII initial is mandatory in standalone NSFe and required
//!    NSF2 suffixes. Other initials allow skipping by length. BANK, RATE,
//!    NSF2 and VRC7 thus have optional presence but mandatory interpretation
//!    when encountered there. Stop at NEND even if bytes remain. TopEmu
//!    rejects duplicate known chunks before NEND and refuses invalid
//!    mandatory field layouts. For RATE, accept one to three complete LE
//!    words as described by its field table, including its Dendy extension.
//!    For an optional malformed metadata stream, the NSF header remains
//!    usable without its suffix. An optional NSFe field with malformed
//!    contents can be ignored without discarding the rest of the container
//!    if its chunk boundaries are valid. Validate song references against
//!    the physical track count and preserve repetitions within valid lists.
//!    Reject a zero track count. Normalize an invalid starting song to the
//!    first track, as in Mesen2. Pinned Mesen2 understands the original
//!    chunk subset, skips plst/text, and refuses unknown uppercase chunks.
//!    It does not enforce the singleton and ordering policy above.
//!    \[3]\[4]\[5]\[7]
//!
//! 9. **Mix records** (published format). Device IDs 0–7 are APU pulses,
//!    APU triangle/noise/DMC, VRC6, VRC7, FDS, MMC5, N163, and Sunsoft 5B.
//!    All levels are relative to the default APU pulse output even when
//!    device 0 receives an override. The reference mB values are 0, -20, 0,
//!    1100, 700, 0, 1100 or 1900 (N163 board-dependent), and -130 in that
//!    order. The comparison uses matched frequencies and RMS, with triangle
//!    for device 1, a pulse-like FM patch for VRC7, single-channel N163,
//!    and 5B volume 12. Omitted devices retain the selected mixer defaults.
//!    Ignore unknown device IDs and apply the last entry for an ID repeated
//!    within a valid mixe chunk (TopEmu metadata policy). \[4]
//!
//! 10. **Music tab handoff** (project contract and mapping policy). The
//!     top-music parser consumes bytes and yields the program and a normalized
//!     description for #860. Retain the physical zero-based list plus the
//!     optional ordered plst view. Honor the declared initial physical track
//!     for direct playback. Playlist playback follows plst from its first
//!     entry and stops at its end. Apply labels,
//!     authors, time and fade to the physical track regardless of playlist
//!     position. Display a one-based track number and a fallback label if
//!     tlbl is missing or empty. auth supplies collection credits or
//!     overrides corresponding fixed-header text in a suffix. Track authors
//!     may supplement collection credits. Keep absent times/fades as defaults
//!     and preserve explicit zero. Start fading at the resolved time and
//!     finish at time plus fade on the emulated timeline. \[1]\[2]\[3]\[4]\[6]
//!
//!     Resolve the region, load and call addresses, bank configuration,
//!     feature bits and expansion set (including VRC7 variant and patches)
//!     before constructing the player board. The Music route supplies these
//!     and the program bytes to the deterministic CPU/APU and expansion
//!     units. It can supply mix settings separately to the audio path.
//!     Unsupported mandatory features produce a playback error instead of
//!     degrading to a different device. File and archive I/O and UI actions
//!     stay on the host side of top-core. Use integer/rational arithmetic
//!     for board cadence and metadata-to-time conversion. The top-music
//!     crate denies clippy::float_arithmetic. \[1]\[3]\[4]
//!
//! # Known unknowns
//!
//! None identified within this format scope. The public format contract,
//! reference player behavior, and explicitly stated TopEmu policies cover
//! the decisions required by #860. \[1]\[2]\[3]\[4]\[5]\[6]\[7]\[8]
//!
//! # References
//!
//! - \[1] TopEmu [Music player board and Music tab (#860)](https://github.com/Tower-of-Power/topemu/issues/860)
//!   and [approved M-NES plan](https://plans.paulo.dev/p/m-nes-nes-famicom-plan-fb73e55c)
//!   (C13). Project source: docs/adr/0029-nes-family.md:29-45, :115-137,
//!   :139-147, :304-311; crates/top-cart/src/nes/mod.rs:317-329;
//!   crates/top-music/src/lib.rs:1-4.
//! - \[2] NESdev Wiki contributors, [NSF, revision 23612](https://www.nesdev.org/w/index.php?title=NSF&oldid=23612)
//!   (Header Overview, Loading a tune into RAM, Initializing a tune, Playing
//!   a tune, Sound Chip Support, Caveats, and Pseudo-IRQ Technique).
//! - \[3] NESdev Wiki contributors, [NSF2, revision 20370](https://www.nesdev.org/w/index.php?title=NSF2&oldid=20370)
//!   (File Format, IRQ Support/IRQ Timer, Non-Returning INIT, Suppressed PLAY,
//!   Metadata, and Notes).
//! - \[4] NESdev Wiki contributors, [NSFe](https://www.nesdev.org/wiki/NSFe)
//!   (Structure and Chunks, including the named chunk subsections).
//! - \[5] Sour, [Mesen2 NSF loader](https://github.com/SourMesen/Mesen2/blob/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES/Loaders/NsfLoader.cpp)
//!   (b9fa69ddc6d0a331fb103fdb5eef6904305703c2).
//!   Core/NES/Loaders/NsfLoader.cpp:25-50, :75-93, :119-168.
//! - \[6] Sour, [Mesen2 NSF board](https://github.com/SourMesen/Mesen2/blob/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES/Mappers/NSF/NsfMapper.cpp)
//!   (same pin as \[5]). Core/NES/Mappers/NSF/NsfMapper.cpp:26-86, :88-179,
//!   :181-221, :223-306, :318-333; Core/NES/Mappers/NSF/NsfMapper.h:43-60.
//! - \[7] Sour, [Mesen2 NSFe loader](https://github.com/SourMesen/Mesen2/blob/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES/Loaders/NsfeLoader.h)
//!   (same pin as \[5]). Core/NES/Loaders/NsfeLoader.h:48-64, :76-169, :174-197.
//! - \[8] ares contributors, [INL-NSF cartridge board](https://github.com/ares-emulator/ares/blob/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558/ares/fc/cartridge/board/inl-nsf.cpp)
//!   (f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//!   ares/fc/cartridge/board/inl-nsf.cpp:22-30, :50-62.
//!
//! # Provenance
//!
//! Stage 1 researcher gpt-6.2-sol, issue #858, M-NES epic #353. Research
//! covered the three containers, bank mapping, playback/IRQ contracts, and
//! the Music tab handoff. Zero vendor-source exposure. Hand off to an
//! independent Stage 2 implementer for #860, using this spec and authored
//! fixtures without consulting emulator reference source.
