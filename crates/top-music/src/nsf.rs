// SPDX-License-Identifier: MPL-2.0
//! Nintendo Sound Format (NSF v1, NSF2, and `NSFe`)
//!
//! # Used in
//!
//! `TopEmu`'s Music tab and NES-family music player board (M-NES C13, #860).
//! The input is a music container, handled outside the game cartridge and FDS
//! disk-image loaders. (Project contract.) \[1]
//!
//! # Overview
//!
//! NSF containers supply 6502 code and data plus entry points and playback
//! parameters. The player runs that code on the selected NES-family CPU/APU
//! profile and mixes the APU with the requested expansion audio. NSF v1 and
//! NSF2 use the same fixed header. NSF2 adds feature flags and an optional
//! chunk suffix. `NSFe` uses chunks for both the program and metadata.
//! (Published format.) \[2]\[3]\[4]
//!
//! The evidence labels below identify published format rules, behavior
//! observed in a single reference implementation, and `TopEmu` policy where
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
//! CP1252 material. NSF2 and `NSFe` use UTF-8 by convention, with ASCII in the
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
//! `NSFe` framing starts with the ASCII magic "NSFE". Each chunk has a u32
//! little-endian payload length, a case-sensitive ASCII `FourCC`, then exactly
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
//!    dual-region preference. In `TopEmu`, regn replaces the legacy mask and
//!    preference. Use a valid selected region, then a supported preferred
//!    region, then the first supported one in NTSC/PAL/Dendy order. RATE
//!    overrides the corresponding header rates when present. For missing or
//!    zero NSF rates use Mesen2's defaults of 16,639 microseconds (NTSC) and
//!    19,997 (PAL). Mesen2 also normalizes the legacy NSF values 16,666/16,667
//!    NTSC and 20,000 PAL to those defaults and uses the PAL period on Dendy.
//!    Keep this legacy NSF normalization separate from explicit NSF2/NSFe
//!    custom rates. `NSFe` without RATE uses nominal video cadence. Dendy uses
//!    its RATE word when provided and otherwise the resolved PAL cadence.
//!    For a microsecond period p, the call frequency is 1,000,000/p Hz. On
//!    `NesTimebase` the period is p times the active half-master tick frequency
//!    divided by 1,000,000. The NTSC tick frequency is 472,500,000/11 Hz;
//!    PAL and Dendy use 53,203,425 Hz. The CPU cycle spans 24, 32, or 30
//!    ticks respectively. Carry the rational phase in integer arithmetic
//!    across deadlines on `DomainId::Nes` and align delivery to the CPU's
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
//! 8. **Chunk validation** (published format and `TopEmu` validation policy).
//!    Require one INFO, then DATA at some point after INFO, then NEND for
//!    standalone `NSFe`. BANK is a singleton that can be resolved before mapping
//!    DATA. The published placement for time, fade, tlbl, taut and regn is
//!    after INFO. Apply that order to standalone `NSFe`, and use the fixed NSF
//!    header as INFO for a suffix. Check that each eight-byte chunk header
//!    and full payload fit before inspecting fields. An unknown chunk with
//!    an uppercase ASCII initial is mandatory in standalone `NSFe` and required
//!    NSF2 suffixes. Other initials allow skipping by length. BANK, RATE,
//!    NSF2 and VRC7 thus have optional presence but mandatory interpretation
//!    when encountered there. Stop at NEND even if bytes remain. `TopEmu`
//!    rejects duplicate known chunks before NEND and refuses invalid
//!    mandatory field layouts. For RATE, accept one to three complete LE
//!    words as described by its field table, including its Dendy extension.
//!    For an optional malformed metadata stream, the NSF header remains
//!    usable without its suffix. An optional `NSFe` field with malformed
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
//!    within a valid mixe chunk (`TopEmu` metadata policy). \[4]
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
//!     crate denies `clippy::float_arithmetic`. \[1]\[3]\[4]
//!
//! # Known unknowns
//!
//! None identified within this format scope. The public format contract,
//! reference player behavior, and explicitly stated `TopEmu` policies cover
//! the decisions required by #860. \[1]\[2]\[3]\[4]\[5]\[6]\[7]\[8]
//!
//! # References
//!
//! - \[1] `TopEmu` [Music player board and Music tab (#860)](https://github.com/Tower-of-Power/topemu/issues/860)
//!   and [approved M-NES plan](https://plans.paulo.dev/p/m-nes-nes-famicom-plan-fb73e55c)
//!   (C13). Project source: docs/adr/0029-nes-family.md:29-45, :115-137,
//!   :139-147, :304-311; crates/top-cart/src/nes/mod.rs:317-329;
//!   crates/top-music/src/lib.rs:1-4.
//! - \[2] `NESdev` Wiki contributors, [NSF, revision 23612](https://www.nesdev.org/w/index.php?title=NSF&oldid=23612)
//!   (Header Overview, Loading a tune into RAM, Initializing a tune, Playing
//!   a tune, Sound Chip Support, Caveats, and Pseudo-IRQ Technique).
//! - \[3] `NESdev` Wiki contributors, [NSF2, revision 20370](https://www.nesdev.org/w/index.php?title=NSF2&oldid=20370)
//!   (File Format, IRQ Support/IRQ Timer, Non-Returning INIT, Suppressed PLAY,
//!   Metadata, and Notes).
//! - \[4] `NESdev` Wiki contributors, [NSFe](https://www.nesdev.org/wiki/NSFe)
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

use std::fmt;

/// Required 5-byte magic header for NSF v1 and NSF2 files.
pub const NSF_MAGIC: &[u8; 5] = b"NESM\x1a";

/// Required 4-byte magic header for standalone `NSFe` files.
pub const NSFE_MAGIC: &[u8; 4] = b"NSFE";

/// Fixed byte length of the NSF v1 / NSF2 header (`$000..$080`).
pub const NSF_HEADER_LEN: usize = 128;

/// Default NTSC `PLAY` period in microseconds when an NSF header specifies zero
/// or a legacy normalized value (`16_666` / `16_667` in NSF v1).
pub const DEFAULT_NTSC_SPEED_US: u16 = 16_639;

/// Default PAL `PLAY` period in microseconds when an NSF header specifies zero
/// or a legacy normalized value (`20_000` in NSF v1).
pub const DEFAULT_PAL_SPEED_US: u16 = 19_997;

/// Default track play duration before fade-out when `time` is absent or negative (3 minutes).
pub const DEFAULT_TRACK_TIME_MS: u32 = 180_000;

/// Default track fade-out duration when `fade` is absent or negative (10 seconds).
pub const DEFAULT_TRACK_FADE_MS: u32 = 10_000;

/// Default YM2413 rhythm patch records used to pad a 128-byte `VRC7` patch table
/// to the 18-slot ROM table shape.
const DEFAULT_RHYTHM_PATCHES: [[u8; 8]; 3] = [
    [0x01, 0x01, 0x18, 0x0f, 0xdf, 0xf8, 0x6a, 0x6d],
    [0x01, 0x01, 0x00, 0x00, 0xc8, 0xd8, 0xa7, 0x48],
    [0x05, 0x01, 0x00, 0x00, 0xf8, 0xaa, 0x59, 0x55],
];

/// Container envelope format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NsfFormat {
    /// Fixed-header NSF version 1 (`$005 == $01`).
    Nsf1,
    /// Fixed-header NSF2 (`$005 == $02`) with feature flags and optional/required suffix.
    Nsf2,
    /// Chunked standalone `NSFe` (`"NSFE"`).
    Nsfe,
}

impl NsfFormat {
    /// Short display badge for library and soundtrack views.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Nsf1 => "NSF",
            Self::Nsf2 => "NSF2",
            Self::Nsfe => "NSFe",
        }
    }
}

/// Active NES / Famicom timing region for NSF playback.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum NsfRegion {
    /// NTSC (`RP2A03`), passed as `X = 0` to `INIT`.
    Ntsc = 0,
    /// PAL (`RP2A07`), passed as `X = 1` to `INIT`.
    Pal = 1,
    /// Dendy (`UA6527P`), passed as `X = 2` to `INIT`.
    Dendy = 2,
}

impl NsfRegion {
    /// Region code passed in CPU register `X` on `INIT`.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Bit position inside an `NSFe` `regn` supported-region mask.
    #[must_use]
    pub const fn mask_bit(self) -> u8 {
        1u8 << (self as u8)
    }

    /// Decode a `regn` preference byte (`0 = NTSC`, `1 = PAL`, `2 = Dendy`).
    #[must_use]
    pub const fn from_code(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Ntsc),
            1 => Some(Self::Pal),
            2 => Some(Self::Dendy),
            _ => None,
        }
    }

    /// Short silicon label for soundtrack headers.
    #[must_use]
    pub const fn cpu_label(self) -> &'static str {
        match self {
            Self::Ntsc => "RP2A03",
            Self::Pal => "RP2A07",
            Self::Dendy => "UA6527P",
        }
    }

    /// Human-readable region name for library metadata.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ntsc => "NTSC",
            Self::Pal => "PAL",
            Self::Dendy => "Dendy",
        }
    }
}

/// Expansion audio chip flags from NSF header `$07B` / `NSFe` `INFO +7`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct NsfExpansion(u8);

impl NsfExpansion {
    /// Bit 0: Konami VRC6 (`$9000–$9003`, `$A000–$A002`, `$B000–$B002`).
    pub const VRC6: u8 = 1 << 0;
    /// Bit 1: Konami VRC7 / YM2413 (`$9010`, `$9030`).
    pub const VRC7: u8 = 1 << 1;
    /// Bit 2: Famicom Disk System (`$4040–$4092`, `$5FF6–$5FF7`, `$6000–$DFFF` RAM).
    pub const FDS: u8 = 1 << 2;
    /// Bit 3: Nintendo MMC5 (`$5000–$5015`, `$5205–$5206`, `$5C00–$5FF5` `ExRAM`).
    pub const MMC5: u8 = 1 << 3;
    /// Bit 4: Namco 163 (`$4800`, `$F800`).
    pub const N163: u8 = 1 << 4;
    /// Bit 5: Sunsoft 5B (`$C000`, `$E000`).
    pub const SUNSOFT_5B: u8 = 1 << 5;
    /// Bit 6: VT02+ audio (explicitly unsupported by the 6-chip player board).
    pub const VT02_PLUS: u8 = 1 << 6;
    /// Bit 7: Reserved (must be zero).
    pub const RESERVED: u8 = 1 << 7;
    /// Mask of the six supported expansion audio chips.
    pub const SUPPORTED_MASK: u8 =
        Self::VRC6 | Self::VRC7 | Self::FDS | Self::MMC5 | Self::N163 | Self::SUNSOFT_5B;

    /// Construct from a raw `$07B` / `INFO +7` bitmask.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Raw `$07B` bitmask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether no expansion chips are requested.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether VRC6 expansion audio is enabled.
    #[must_use]
    pub const fn vrc6(self) -> bool {
        (self.0 & Self::VRC6) != 0
    }

    /// Whether VRC7 / YM2413 expansion audio is enabled.
    #[must_use]
    pub const fn vrc7(self) -> bool {
        (self.0 & Self::VRC7) != 0
    }

    /// Whether FDS wavetable audio and writable `$6000–$DFFF` RAM are enabled.
    #[must_use]
    pub const fn fds(self) -> bool {
        (self.0 & Self::FDS) != 0
    }

    /// Whether MMC5 audio, hardware multiplier, and `ExRAM` are enabled.
    #[must_use]
    pub const fn mmc5(self) -> bool {
        (self.0 & Self::MMC5) != 0
    }

    /// Whether Namco 163 wavetable audio is enabled.
    #[must_use]
    pub const fn n163(self) -> bool {
        (self.0 & Self::N163) != 0
    }

    /// Whether Sunsoft 5B PSG audio is enabled.
    #[must_use]
    pub const fn sunsoft_5b(self) -> bool {
        (self.0 & Self::SUNSOFT_5B) != 0
    }

    /// Whether unsupported expansion bits (VT02+ bit 6 or reserved bit 7) are set.
    #[must_use]
    pub const fn has_unsupported(self) -> bool {
        (self.0 & !Self::SUPPORTED_MASK) != 0
    }

    /// Short labels of all enabled supported expansion chips in bit order.
    #[must_use]
    pub fn chip_labels(self) -> Vec<&'static str> {
        let mut labels = Vec::new();
        if self.vrc6() {
            labels.push("VRC6");
        }
        if self.vrc7() {
            labels.push("VRC7");
        }
        if self.fds() {
            labels.push("FDS");
        }
        if self.mmc5() {
            labels.push("MMC5");
        }
        if self.n163() {
            labels.push("N163");
        }
        if self.sunsoft_5b() {
            labels.push("5B");
        }
        labels
    }
}

/// NSF2 feature flags from header `$07C` or `NSFe` `NSF2` chunk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Nsf2Features(u8);

impl Nsf2Features {
    /// Bits 0..=3 are reserved and must be zero.
    pub const RESERVED_MASK: u8 = 0x0f;
    /// Bit 4: Enable programmable IRQ timer (`$401B–$401D`), guest IRQ vector overlay (`$FFFE–$FFFF`), and APU IRQ delivery.
    pub const IRQ: u8 = 1 << 4;
    /// Bit 5: Two-phase `INIT` (`Y = $80` then `Y = $81`), second `INIT` may run indefinitely, `PLAY` delivered via NMI.
    pub const NON_RETURNING_INIT: u8 = 1 << 5;
    /// Bit 6: Suppress host `PLAY` calls.
    pub const SUPPRESS_PLAY: u8 = 1 << 6;
    /// Bit 7: Require parsing the appended metadata suffix (NSF2 header only).
    pub const METADATA_REQUIRED: u8 = 1 << 7;

    /// Construct from a raw `$07C` / `NSF2` feature byte.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Raw feature bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether any reserved bit (`0..=3`) is set.
    #[must_use]
    pub const fn has_reserved(self) -> bool {
        (self.0 & Self::RESERVED_MASK) != 0
    }

    /// Whether NSF2 IRQ support (bit 4) is enabled.
    #[must_use]
    pub const fn irq(self) -> bool {
        (self.0 & Self::IRQ) != 0
    }

    /// Whether non-returning two-phase `INIT` (bit 5) is enabled.
    #[must_use]
    pub const fn non_returning_init(self) -> bool {
        (self.0 & Self::NON_RETURNING_INIT) != 0
    }

    /// Whether host `PLAY` calls are suppressed (bit 6).
    #[must_use]
    pub const fn suppress_play(self) -> bool {
        (self.0 & Self::SUPPRESS_PLAY) != 0
    }

    /// Whether metadata suffix parsing is mandatory (bit 7).
    #[must_use]
    pub const fn metadata_required(self) -> bool {
        (self.0 & Self::METADATA_REQUIRED) != 0
    }
}

/// OPLL variant selected by an `NSFe` `VRC7` chunk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum NsfVrc7Device {
    /// Konami VRC7 (`DS1001`, 6 melody channels).
    #[default]
    Vrc7,
    /// Yamaha YM2413 (9 melody channels or 6 melody + 5 rhythm).
    Ym2413,
}

/// Resolved VRC7 / YM2413 device and optional custom 18-patch ROM table.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NsfVrc7Spec {
    /// Chip variant (`0 = VRC7`, `1 = YM2413`).
    pub device: NsfVrc7Device,
    /// Optional 18-patch ROM override (indices `0..15` = patches 1..=15, `15..18` = 3 rhythm patches).
    pub custom_patches: Option<[[u8; 8]; 18]>,
}

/// Resolved `PLAY` invocation cadence for a given region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NsfPlayCadence {
    /// Exact regional video frame cadence (`714,736` NTSC or `1,063,920` PAL/Dendy half-master ticks).
    NominalFrame,
    /// Explicit microsecond period (`1,000,000 / p` Hz).
    Microseconds(u16),
}

/// Declared region support mask and preferred region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NsfRegionSupport {
    /// Bitmask of supported regions: bit 0 NTSC, bit 1 PAL, bit 2 Dendy.
    pub mask: u8,
    /// Preferred region when multiple regions are supported.
    pub preferred: Option<NsfRegion>,
    /// Whether this support record originated from an `NSFe` `regn` chunk.
    pub from_regn_chunk: bool,
}

impl NsfRegionSupport {
    /// Decode legacy `$07A` / `INFO +6` region bits.
    #[must_use]
    pub const fn from_legacy(raw: u8) -> Self {
        let pal_pref = (raw & 0x01) != 0;
        let dual = (raw & 0x02) != 0;
        if dual {
            Self {
                mask: NsfRegion::Ntsc.mask_bit() | NsfRegion::Pal.mask_bit(),
                preferred: Some(if pal_pref {
                    NsfRegion::Pal
                } else {
                    NsfRegion::Ntsc
                }),
                from_regn_chunk: false,
            }
        } else if pal_pref {
            Self {
                mask: NsfRegion::Pal.mask_bit(),
                preferred: Some(NsfRegion::Pal),
                from_regn_chunk: false,
            }
        } else {
            Self {
                mask: NsfRegion::Ntsc.mask_bit(),
                preferred: Some(NsfRegion::Ntsc),
                from_regn_chunk: false,
            }
        }
    }

    /// Whether `region` is supported by this container.
    #[must_use]
    pub const fn supports(self, region: NsfRegion) -> bool {
        (self.mask & region.mask_bit()) != 0
    }

    /// Resolve the active region according to `S-NES-NSF` §5:
    /// a valid requested region, else a supported preferred region, else the
    /// first supported region in NTSC / PAL / Dendy order.
    #[must_use]
    pub const fn resolve(self, requested: Option<NsfRegion>) -> NsfRegion {
        if let Some(req) = requested
            && self.supports(req)
        {
            return req;
        }
        if let Some(pref) = self.preferred
            && self.supports(pref)
        {
            return pref;
        }
        if self.supports(NsfRegion::Ntsc) {
            NsfRegion::Ntsc
        } else if self.supports(NsfRegion::Pal) {
            NsfRegion::Pal
        } else {
            NsfRegion::Dendy
        }
    }
}

/// Raw `PLAY` period declarations from header fields and/or an `NSFe` `RATE` chunk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NsfRates {
    /// NTSC period in microseconds (`0` or `None` means unset/default).
    pub ntsc: Option<u16>,
    /// PAL period in microseconds (`0` or `None` means unset/default).
    pub pal: Option<u16>,
    /// Dendy period in microseconds (`0` or `None` falls back to resolved PAL).
    pub dendy: Option<u16>,
    /// Whether an explicit `RATE` chunk supplied or overrode these values.
    pub from_rate_chunk: bool,
}

/// Per-track metadata aligned to physical zero-based track index.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NsfTrackMetadata {
    /// Track title from `tlbl`, if present and non-empty.
    pub label: Option<String>,
    /// Per-track author from `taut`, if present and non-empty.
    pub author: Option<String>,
    /// Explicit play duration until fade begins, in milliseconds (`Some(0)` starts fading immediately).
    pub time_ms: Option<u32>,
    /// Explicit fade-out duration in milliseconds (`Some(0)` ends immediately at the fade boundary).
    pub fade_ms: Option<u32>,
}

impl NsfTrackMetadata {
    /// Effective play duration before fade-out in milliseconds.
    #[must_use]
    pub fn effective_time_ms(&self) -> u32 {
        self.time_ms.unwrap_or(DEFAULT_TRACK_TIME_MS)
    }

    /// Effective fade-out duration in milliseconds.
    #[must_use]
    pub fn effective_fade_ms(&self) -> u32 {
        self.fade_ms.unwrap_or(DEFAULT_TRACK_FADE_MS)
    }

    /// Total duration (`effective_time_ms + effective_fade_ms`) in milliseconds.
    #[must_use]
    pub fn total_duration_ms(&self) -> u32 {
        self.effective_time_ms()
            .saturating_add(self.effective_fade_ms())
    }
}

/// Per-device millibel (`0.01 dB`) mix overrides from an `NSFe` `mixe` chunk (`S-NES-NSF` §9).
///
/// Device IDs `0..=7`: APU pulses, APU TND, VRC6, VRC7, FDS, MMC5, N163, Sunsoft 5B.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NsfMixOverrides {
    /// Optional millibel override per device (`None` keeps mixer default).
    pub levels_mb: [Option<i16>; 8],
}

/// Normalized collection and track metadata for an NSF / NSF2 / `NSFe` container.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NsfMetadata {
    /// Album / game title.
    pub title: Option<String>,
    /// Primary artist / composer.
    pub artist: Option<String>,
    /// Copyright string.
    pub copyright: Option<String>,
    /// Ripper credit (`auth` fourth field).
    pub ripper: Option<String>,
    /// Free-form notes (`text` chunk).
    pub text: Option<String>,
    /// Per-physical-song metadata (`len == song_count`).
    pub tracks: Vec<NsfTrackMetadata>,
    /// Optional ordered playlist of zero-based physical song IDs (`plst`).
    pub playlist: Option<Vec<u8>>,
    /// Optional sound-effect index list of zero-based physical song IDs (`psfx`).
    pub sfx: Option<Vec<u8>>,
    /// Optional per-device mix overrides (`mixe`).
    pub mix: NsfMixOverrides,
}

/// Validated, normalized NSF v1, NSF2, or `NSFe` container ready for the player board and Music tab.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NsfContainer {
    /// Original container format.
    pub format: NsfFormat,
    /// Number of physical tracks (`1..=255`).
    pub song_count: u8,
    /// Initial zero-based physical track index (`0..song_count`).
    pub start_song: u8,
    /// Program load address (`$8000–$FFFF`, or `$6000–$FFFF` when FDS is enabled).
    pub load_addr: u16,
    /// `INIT` subroutine entry address.
    pub init_addr: u16,
    /// `PLAY` subroutine entry address (unused when `features.suppress_play()` is set).
    pub play_addr: u16,
    /// Whether 4 KiB bankswitching is enabled (`$5FF8–$5FFF`, plus FDS `$5FF6–$5FF7`).
    pub banked: bool,
    /// Initial 4 KiB bank selectors (`$5FF8–$5FFF`).
    pub init_banks: [u8; 8],
    /// Supported regions and regional preference.
    pub region_support: NsfRegionSupport,
    /// Declared `PLAY` microsecond periods.
    pub rates: NsfRates,
    /// Expansion audio chip flags (`$07B` / `INFO +7`).
    pub expansion: NsfExpansion,
    /// NSF2 feature flags (`$07C` / `NSF2`).
    pub features: Nsf2Features,
    /// VRC7 / YM2413 device variant and optional custom patch table.
    pub vrc7: NsfVrc7Spec,
    /// Collection and per-track metadata.
    pub metadata: NsfMetadata,
    /// Raw program bytes (`DATA` / payload after `$080`).
    pub program: Vec<u8>,
}

impl NsfContainer {
    /// Parse and validate an NSF v1, NSF2, or `NSFe` byte slice.
    ///
    /// # Errors
    /// Returns [`NsfError`] if the container is truncated, malformed, requests
    /// unsupported expansion hardware (such as VT02+ bit 6), or contains an
    /// unknown mandatory uppercase chunk.
    pub fn parse(bytes: &[u8]) -> Result<Self, NsfError> {
        if bytes.starts_with(NSF_MAGIC) {
            parse_nsf(bytes)
        } else if bytes.starts_with(NSFE_MAGIC) {
            parse_nsfe(bytes)
        } else if bytes.len() < NSFE_MAGIC.len() {
            Err(NsfError::Truncated {
                expected: NSFE_MAGIC.len(),
                actual: bytes.len(),
            })
        } else {
            Err(NsfError::InvalidMagic)
        }
    }

    /// Resolve the active timing region for playback (`S-NES-NSF` §5).
    #[must_use]
    pub const fn resolve_region(&self, requested: Option<NsfRegion>) -> NsfRegion {
        self.region_support.resolve(requested)
    }

    /// Resolve the `PLAY` cadence for `region` (`S-NES-NSF` §5).
    #[must_use]
    pub const fn resolve_cadence(&self, region: NsfRegion) -> NsfPlayCadence {
        if matches!(self.format, NsfFormat::Nsfe) && !self.rates.from_rate_chunk {
            return NsfPlayCadence::NominalFrame;
        }
        match region {
            NsfRegion::Ntsc => self.resolve_ntsc_cadence(),
            NsfRegion::Pal => self.resolve_pal_cadence(),
            NsfRegion::Dendy => {
                if let Some(dendy) = self.rates.dendy
                    && dendy != 0
                {
                    NsfPlayCadence::Microseconds(dendy)
                } else {
                    self.resolve_pal_cadence()
                }
            }
        }
    }

    const fn resolve_ntsc_cadence(&self) -> NsfPlayCadence {
        let raw = match self.rates.ntsc {
            Some(v) => v,
            None => 0,
        };
        if self.rates.from_rate_chunk {
            if raw == 0 {
                if matches!(self.format, NsfFormat::Nsfe) {
                    NsfPlayCadence::NominalFrame
                } else {
                    NsfPlayCadence::Microseconds(DEFAULT_NTSC_SPEED_US)
                }
            } else {
                NsfPlayCadence::Microseconds(raw)
            }
        } else if matches!(self.format, NsfFormat::Nsf1) {
            let normalized = match raw {
                0 | 16_666 | 16_667 => DEFAULT_NTSC_SPEED_US,
                custom => custom,
            };
            NsfPlayCadence::Microseconds(normalized)
        } else {
            let effective = if raw == 0 { DEFAULT_NTSC_SPEED_US } else { raw };
            NsfPlayCadence::Microseconds(effective)
        }
    }

    const fn resolve_pal_cadence(&self) -> NsfPlayCadence {
        let raw = match self.rates.pal {
            Some(v) => v,
            None => 0,
        };
        if self.rates.from_rate_chunk {
            if raw == 0 {
                if matches!(self.format, NsfFormat::Nsfe) {
                    NsfPlayCadence::NominalFrame
                } else {
                    NsfPlayCadence::Microseconds(DEFAULT_PAL_SPEED_US)
                }
            } else {
                NsfPlayCadence::Microseconds(raw)
            }
        } else if matches!(self.format, NsfFormat::Nsf1) {
            let normalized = match raw {
                0 | 20_000 => DEFAULT_PAL_SPEED_US,
                custom => custom,
            };
            NsfPlayCadence::Microseconds(normalized)
        } else {
            let effective = if raw == 0 { DEFAULT_PAL_SPEED_US } else { raw };
            NsfPlayCadence::Microseconds(effective)
        }
    }

    /// Physical zero-based track IDs in effective playback order (`plst` when present,
    /// otherwise `0..song_count`).
    #[must_use]
    pub fn effective_playlist(&self) -> Vec<u8> {
        if let Some(plst) = &self.metadata.playlist
            && !plst.is_empty()
        {
            return plst.clone();
        }
        (0..self.song_count).collect()
    }

    /// Initial selection index into [`Self::effective_playlist`] (`0` when `plst`
    /// is active, otherwise the container's declared `start_song`; `S-NES-NSF` §10).
    #[must_use]
    pub fn initial_playlist_index(&self) -> usize {
        if self
            .metadata
            .playlist
            .as_ref()
            .is_some_and(|plst| !plst.is_empty())
        {
            0
        } else {
            usize::from(self.start_song)
        }
    }

    /// Human-readable source label for Music tab display (e.g. `"NSFe · RP2A03 + VRC6"`).
    #[must_use]
    pub fn source_label(&self, region: NsfRegion) -> String {
        let chips = self.expansion.chip_labels();
        if chips.is_empty() {
            format!("{} · {}", self.format.badge(), region.cpu_label())
        } else {
            format!(
                "{} · {} + {}",
                self.format.badge(),
                region.cpu_label(),
                chips.join(" + ")
            )
        }
    }
}

/// Errors returned while validating or parsing an NSF / NSF2 / `NSFe` container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NsfError {
    /// Input ended before the required header, program slice, or chunk payload.
    Truncated { expected: usize, actual: usize },
    /// Input started with neither `"NESM\x1a"` nor `"NSFE"`.
    InvalidMagic,
    /// NSF version byte `$005` was neither `$01` nor `$02`.
    UnsupportedVersion(u8),
    /// Container declared zero songs.
    ZeroSongs,
    /// Load, `INIT`, or callable `PLAY` address fell below the permitted window.
    InvalidAddress {
        field: &'static str,
        address: u16,
        min: u16,
    },
    /// Expansion byte requested unsupported hardware (such as VT02+ bit 6 or reserved bit 7).
    UnsupportedExpansion(u8),
    /// NSF2 feature byte set reserved bits `0..=3`.
    UnsupportedNsf2ReservedFlags(u8),
    /// NSF2 bit 7 required a metadata suffix, but no suffix boundary or data was present.
    MissingRequiredSuffix,
    /// Standalone `NSFe` or required suffix omitted a required chunk (`INFO`, `DATA`, or `NEND`).
    MissingChunk(&'static str),
    /// Known chunk appeared more than once before `NEND`.
    DuplicateChunk([u8; 4]),
    /// Chunk appeared before `INFO` when ordering requires it after `INFO`.
    OutOfOrderChunk([u8; 4]),
    /// NSF2 suffix contained a chunk forbidden in suffix position (`INFO`, `DATA`, `BANK`, `NSF2`).
    ForbiddenSuffixChunk([u8; 4]),
    /// Encountered an unknown uppercase (mandatory) chunk.
    UnsupportedMandatoryChunk([u8; 4]),
    /// Known mandatory chunk carried an invalid payload layout.
    InvalidMandatoryChunk { id: [u8; 4], detail: &'static str },
}

impl fmt::Display for NsfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { expected, actual } => {
                write!(
                    f,
                    "NSF file is truncated ({actual} bytes; expected at least {expected} bytes)."
                )
            }
            Self::InvalidMagic => {
                f.write_str("Not a valid NSF, NSF2, or NSFe file (invalid magic header).")
            }
            Self::UnsupportedVersion(v) => write!(f, "Unsupported NSF version {v}."),
            Self::ZeroSongs => f.write_str("NSF container declares zero tracks."),
            Self::InvalidAddress {
                field,
                address,
                min,
            } => write!(
                f,
                "Invalid NSF {field} address ${address:04X} (must be at least ${min:04X})."
            ),
            Self::UnsupportedExpansion(bits) => {
                write!(
                    f,
                    "Unsupported NSF expansion audio flags ${bits:02X} (VT02+ / reserved bits are unsupported)."
                )
            }
            Self::UnsupportedNsf2ReservedFlags(bits) => {
                write!(f, "Unsupported NSF2 reserved feature flags ${bits:02X}.")
            }
            Self::MissingRequiredSuffix => f.write_str(
                "NSF2 file requires a metadata suffix (bit 7 set), but none is present.",
            ),
            Self::MissingChunk(name) => write!(f, "NSFe stream is missing required {name} chunk."),
            Self::DuplicateChunk(id) => {
                write!(f, "Duplicate NSFe chunk '{}'.", format_fourcc(*id))
            }
            Self::OutOfOrderChunk(id) => {
                write!(
                    f,
                    "NSFe chunk '{}' appeared before INFO.",
                    format_fourcc(*id)
                )
            }
            Self::ForbiddenSuffixChunk(id) => write!(
                f,
                "NSF2 metadata suffix may not contain '{}'.",
                format_fourcc(*id)
            ),
            Self::UnsupportedMandatoryChunk(id) => write!(
                f,
                "Unsupported mandatory NSFe chunk '{}'.",
                format_fourcc(*id)
            ),
            Self::InvalidMandatoryChunk { id, detail } => {
                write!(f, "Invalid NSFe '{}' chunk: {detail}.", format_fourcc(*id))
            }
        }
    }
}

impl std::error::Error for NsfError {}

fn format_fourcc(id: [u8; 4]) -> String {
    id.iter()
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '?'
            }
        })
        .collect()
}

fn validate_addresses(
    load_addr: u16,
    init_addr: u16,
    play_addr: u16,
    expansion: NsfExpansion,
    features: Nsf2Features,
) -> Result<(), NsfError> {
    let min = if expansion.fds() { 0x6000 } else { 0x8000 };
    if load_addr < min {
        return Err(NsfError::InvalidAddress {
            field: "load",
            address: load_addr,
            min,
        });
    }
    if init_addr < min {
        return Err(NsfError::InvalidAddress {
            field: "INIT",
            address: init_addr,
            min,
        });
    }
    if !features.suppress_play() && play_addr < min {
        return Err(NsfError::InvalidAddress {
            field: "PLAY",
            address: play_addr,
            min,
        });
    }
    Ok(())
}

fn decode_fixed_text(raw: &[u8]) -> Option<String> {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    decode_text_slice(&raw[..end], true)
}

fn decode_text_slice(slice: &[u8], strip_placeholder: bool) -> Option<String> {
    let text = match std::str::from_utf8(slice) {
        Ok(valid) => valid.to_owned(),
        Err(_) => slice.iter().map(|&b| char::from(b)).collect(),
    };
    let trimmed = text.trim();
    if trimmed.is_empty() || (strip_placeholder && trimmed == "<?>") {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn split_nul_strings(payload: &[u8]) -> Vec<&[u8]> {
    if payload.is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut start = 0usize;
    for (idx, &byte) in payload.iter().enumerate() {
        if byte == 0 {
            parts.push(&payload[start..idx]);
            start = idx + 1;
        }
    }
    if start < payload.len() {
        parts.push(&payload[start..]);
    }
    parts
}

fn split_nsf_program_and_suffix(
    bytes: &[u8],
    features: Nsf2Features,
) -> Result<(Vec<u8>, Option<&[u8]>), NsfError> {
    let declared_len = usize::try_from(u32::from_le_bytes([
        bytes[0x7d],
        bytes[0x7e],
        bytes[0x7f],
        0,
    ]))
    .unwrap_or(usize::MAX);
    if declared_len == 0 {
        if features.metadata_required() {
            return Err(NsfError::MissingRequiredSuffix);
        }
        return Ok((bytes[NSF_HEADER_LEN..].to_vec(), None));
    }
    let end = NSF_HEADER_LEN.saturating_add(declared_len);
    if bytes.len() < end {
        return Err(NsfError::Truncated {
            expected: end,
            actual: bytes.len(),
        });
    }
    let tail = &bytes[end..];
    if features.metadata_required() && tail.is_empty() {
        return Err(NsfError::MissingRequiredSuffix);
    }
    Ok((
        bytes[NSF_HEADER_LEN..end].to_vec(),
        (!tail.is_empty()).then_some(tail),
    ))
}

fn parse_nsf(bytes: &[u8]) -> Result<NsfContainer, NsfError> {
    if bytes.len() < NSF_HEADER_LEN {
        return Err(NsfError::Truncated {
            expected: NSF_HEADER_LEN,
            actual: bytes.len(),
        });
    }
    let format = match bytes[0x05] {
        0x01 => NsfFormat::Nsf1,
        0x02 => NsfFormat::Nsf2,
        other => return Err(NsfError::UnsupportedVersion(other)),
    };
    let song_count = bytes[0x06];
    if song_count == 0 {
        return Err(NsfError::ZeroSongs);
    }
    let start_raw = bytes[0x07];
    let start_song = if start_raw >= 1 && start_raw <= song_count {
        start_raw - 1
    } else {
        0
    };
    let load_addr = u16::from_le_bytes([bytes[0x08], bytes[0x09]]);
    let init_addr = u16::from_le_bytes([bytes[0x0a], bytes[0x0b]]);
    let play_addr = u16::from_le_bytes([bytes[0x0c], bytes[0x0d]]);
    let ntsc_speed = u16::from_le_bytes([bytes[0x6e], bytes[0x6f]]);
    let mut init_banks = [0u8; 8];
    init_banks.copy_from_slice(&bytes[0x70..0x78]);
    let pal_speed = u16::from_le_bytes([bytes[0x78], bytes[0x79]]);
    let expansion = NsfExpansion::from_bits(bytes[0x7b]);
    if expansion.has_unsupported() {
        return Err(NsfError::UnsupportedExpansion(expansion.bits()));
    }
    let features = if format == NsfFormat::Nsf2 {
        let f = Nsf2Features::from_bits(bytes[0x7c]);
        if f.has_reserved() {
            return Err(NsfError::UnsupportedNsf2ReservedFlags(f.bits()));
        }
        f
    } else {
        Nsf2Features::default()
    };
    validate_addresses(load_addr, init_addr, play_addr, expansion, features)?;
    let (program, suffix) = split_nsf_program_and_suffix(bytes, features)?;

    let mut container = NsfContainer {
        format,
        song_count,
        start_song,
        load_addr,
        init_addr,
        play_addr,
        banked: init_banks.iter().any(|&b| b != 0),
        init_banks,
        region_support: NsfRegionSupport::from_legacy(bytes[0x7a]),
        rates: NsfRates {
            ntsc: (ntsc_speed != 0).then_some(ntsc_speed),
            pal: (pal_speed != 0).then_some(pal_speed),
            dendy: None,
            from_rate_chunk: false,
        },
        expansion,
        features,
        vrc7: NsfVrc7Spec::default(),
        metadata: NsfMetadata {
            title: decode_fixed_text(&bytes[0x0e..0x2e]),
            artist: decode_fixed_text(&bytes[0x2e..0x4e]),
            copyright: decode_fixed_text(&bytes[0x4e..0x6e]),
            ripper: None,
            text: None,
            tracks: vec![NsfTrackMetadata::default(); usize::from(song_count)],
            playlist: None,
            sfx: None,
            mix: NsfMixOverrides::default(),
        },
        program,
    };

    if let Some(tail) = suffix {
        let mut candidate = container.clone();
        match apply_chunks(&mut candidate, tail, true) {
            Ok(()) => container = candidate,
            Err(err) if features.metadata_required() => return Err(err),
            Err(_) => {}
        }
    }

    Ok(container)
}

#[derive(Default)]
struct SeenChunks(u32);

impl SeenChunks {
    const INFO: u32 = 1 << 0;
    const DATA: u32 = 1 << 1;
    const BANK: u32 = 1 << 2;
    const RATE: u32 = 1 << 3;
    const NSF2: u32 = 1 << 4;
    const VRC7: u32 = 1 << 5;
    const PLST: u32 = 1 << 6;
    const PSFX: u32 = 1 << 7;
    const TIME: u32 = 1 << 8;
    const FADE: u32 = 1 << 9;
    const TLBL: u32 = 1 << 10;
    const TAUT: u32 = 1 << 11;
    const AUTH: u32 = 1 << 12;
    const TEXT: u32 = 1 << 13;
    const MIXE: u32 = 1 << 14;
    const REGN: u32 = 1 << 15;

    const fn has(&self, bit: u32) -> bool {
        (self.0 & bit) != 0
    }

    fn mark_once(&mut self, bit: u32, id: [u8; 4]) -> Result<(), NsfError> {
        if self.has(bit) {
            return Err(NsfError::DuplicateChunk(id));
        }
        self.0 |= bit;
        Ok(())
    }
}

fn parse_nsfe(bytes: &[u8]) -> Result<NsfContainer, NsfError> {
    let mut container = NsfContainer {
        format: NsfFormat::Nsfe,
        song_count: 0,
        start_song: 0,
        load_addr: 0,
        init_addr: 0,
        play_addr: 0,
        banked: false,
        init_banks: [0; 8],
        region_support: NsfRegionSupport::from_legacy(0),
        rates: NsfRates::default(),
        expansion: NsfExpansion::default(),
        features: Nsf2Features::default(),
        vrc7: NsfVrc7Spec::default(),
        metadata: NsfMetadata::default(),
        program: Vec::new(),
    };
    apply_chunks(&mut container, &bytes[NSFE_MAGIC.len()..], false)?;
    validate_addresses(
        container.load_addr,
        container.init_addr,
        container.play_addr,
        container.expansion,
        container.features,
    )?;
    Ok(container)
}

fn apply_chunks(
    container: &mut NsfContainer,
    stream: &[u8],
    is_suffix: bool,
) -> Result<(), NsfError> {
    let mut seen = SeenChunks(if is_suffix { SeenChunks::INFO } else { 0 });
    let mut offset = 0usize;
    let mut saw_nend = false;

    while offset < stream.len() {
        let header_end = offset.saturating_add(8);
        let Some(hdr) = stream.get(offset..header_end) else {
            return Err(NsfError::Truncated {
                expected: header_end,
                actual: stream.len(),
            });
        };
        let len = usize::try_from(u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]))
            .unwrap_or(usize::MAX);
        let id = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let payload_end = header_end.saturating_add(len);
        let Some(payload) = stream.get(header_end..payload_end) else {
            return Err(NsfError::Truncated {
                expected: payload_end,
                actual: stream.len(),
            });
        };
        offset = payload_end;

        if &id == b"NEND" {
            saw_nend = true;
            break;
        }
        if is_suffix && matches!(&id, b"INFO" | b"DATA" | b"BANK" | b"NSF2") {
            return Err(NsfError::ForbiddenSuffixChunk(id));
        }
        apply_one_chunk(container, &mut seen, id, payload)?;
    }

    if !saw_nend {
        return Err(NsfError::MissingChunk("NEND"));
    }
    if !is_suffix {
        if !seen.has(SeenChunks::INFO) {
            return Err(NsfError::MissingChunk("INFO"));
        }
        if !seen.has(SeenChunks::DATA) {
            return Err(NsfError::MissingChunk("DATA"));
        }
    }
    Ok(())
}

fn apply_one_chunk(
    container: &mut NsfContainer,
    seen: &mut SeenChunks,
    id: [u8; 4],
    payload: &[u8],
) -> Result<(), NsfError> {
    match &id {
        b"INFO" => {
            seen.mark_once(SeenChunks::INFO, id)?;
            parse_info_chunk(container, payload)?;
        }
        b"DATA" => {
            require_info(seen, id)?;
            seen.mark_once(SeenChunks::DATA, id)?;
            container.program = payload.to_vec();
        }
        b"BANK" => {
            seen.mark_once(SeenChunks::BANK, id)?;
            container.banked = true;
            container.init_banks = [0; 8];
            let copy_len = payload.len().min(8);
            container.init_banks[..copy_len].copy_from_slice(&payload[..copy_len]);
        }
        b"RATE" => {
            seen.mark_once(SeenChunks::RATE, id)?;
            parse_rate_chunk(container, payload)?;
        }
        b"NSF2" => {
            seen.mark_once(SeenChunks::NSF2, id)?;
            parse_nsf2_chunk(container, id, payload)?;
        }
        b"VRC7" => {
            seen.mark_once(SeenChunks::VRC7, id)?;
            container.vrc7 = parse_vrc7_chunk(payload)?;
        }
        _ => apply_optional_chunk(container, seen, id, payload)?,
    }
    Ok(())
}

fn apply_optional_chunk(
    container: &mut NsfContainer,
    seen: &mut SeenChunks,
    id: [u8; 4],
    payload: &[u8],
) -> Result<(), NsfError> {
    match &id {
        b"plst" => {
            seen.mark_once(SeenChunks::PLST, id)?;
            if seen.has(SeenChunks::INFO) {
                container.metadata.playlist = parse_song_list(payload, container.song_count);
            }
        }
        b"psfx" => {
            seen.mark_once(SeenChunks::PSFX, id)?;
            if seen.has(SeenChunks::INFO) {
                container.metadata.sfx = parse_song_list(payload, container.song_count);
            }
        }
        b"time" => {
            require_info(seen, id)?;
            seen.mark_once(SeenChunks::TIME, id)?;
            parse_durations(payload, &mut container.metadata.tracks, false);
        }
        b"fade" => {
            require_info(seen, id)?;
            seen.mark_once(SeenChunks::FADE, id)?;
            parse_durations(payload, &mut container.metadata.tracks, true);
        }
        b"tlbl" => {
            require_info(seen, id)?;
            seen.mark_once(SeenChunks::TLBL, id)?;
            parse_track_strings(payload, &mut container.metadata.tracks, false);
        }
        b"taut" => {
            require_info(seen, id)?;
            seen.mark_once(SeenChunks::TAUT, id)?;
            parse_track_strings(payload, &mut container.metadata.tracks, true);
        }
        b"auth" => {
            seen.mark_once(SeenChunks::AUTH, id)?;
            parse_auth_chunk(payload, &mut container.metadata);
        }
        b"text" => {
            seen.mark_once(SeenChunks::TEXT, id)?;
            let end = payload
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(payload.len());
            container.metadata.text = decode_text_slice(&payload[..end], false);
        }
        b"mixe" => {
            seen.mark_once(SeenChunks::MIXE, id)?;
            parse_mixe_chunk(payload, &mut container.metadata.mix);
        }
        b"regn" => {
            require_info(seen, id)?;
            seen.mark_once(SeenChunks::REGN, id)?;
            if let Some(regn) = parse_regn_chunk(payload) {
                container.region_support = regn;
            }
        }
        _ => {
            if id[0].is_ascii_uppercase() {
                return Err(NsfError::UnsupportedMandatoryChunk(id));
            }
        }
    }
    Ok(())
}

fn require_info(seen: &SeenChunks, id: [u8; 4]) -> Result<(), NsfError> {
    if seen.has(SeenChunks::INFO) {
        Ok(())
    } else {
        Err(NsfError::OutOfOrderChunk(id))
    }
}

fn parse_nsf2_chunk(
    container: &mut NsfContainer,
    id: [u8; 4],
    payload: &[u8],
) -> Result<(), NsfError> {
    if payload.len() != 1 {
        return Err(NsfError::InvalidMandatoryChunk {
            id,
            detail: "expected 1 feature byte",
        });
    }
    // Bit 7 (metadata suffix required) is not meaningful in standalone NSFe.
    let features = Nsf2Features::from_bits(payload[0] & !Nsf2Features::METADATA_REQUIRED);
    if features.has_reserved() {
        return Err(NsfError::UnsupportedNsf2ReservedFlags(payload[0]));
    }
    container.features = features;
    Ok(())
}

fn parse_info_chunk(container: &mut NsfContainer, payload: &[u8]) -> Result<(), NsfError> {
    if payload.len() < 9 {
        return Err(NsfError::InvalidMandatoryChunk {
            id: *b"INFO",
            detail: "expected at least 9 bytes",
        });
    }
    let song_count = payload[8];
    if song_count == 0 {
        return Err(NsfError::ZeroSongs);
    }
    let expansion = NsfExpansion::from_bits(payload[7]);
    if expansion.has_unsupported() {
        return Err(NsfError::UnsupportedExpansion(expansion.bits()));
    }
    let start_raw = payload.get(9).copied().unwrap_or(0);
    container.load_addr = u16::from_le_bytes([payload[0], payload[1]]);
    container.init_addr = u16::from_le_bytes([payload[2], payload[3]]);
    container.play_addr = u16::from_le_bytes([payload[4], payload[5]]);
    container.region_support = NsfRegionSupport::from_legacy(payload[6]);
    container.expansion = expansion;
    container.song_count = song_count;
    container.start_song = if start_raw < song_count { start_raw } else { 0 };
    container.metadata.tracks = vec![NsfTrackMetadata::default(); usize::from(song_count)];
    Ok(())
}

fn parse_rate_chunk(container: &mut NsfContainer, payload: &[u8]) -> Result<(), NsfError> {
    if !matches!(payload.len(), 2 | 4 | 6) {
        return Err(NsfError::InvalidMandatoryChunk {
            id: *b"RATE",
            detail: "expected 2, 4, or 6 bytes",
        });
    }
    let ntsc = u16::from_le_bytes([payload[0], payload[1]]);
    let pal = payload.get(2..4).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let dendy = payload.get(4..6).map(|b| u16::from_le_bytes([b[0], b[1]]));
    container.rates = NsfRates {
        ntsc: Some(ntsc),
        pal,
        dendy,
        from_rate_chunk: true,
    };
    Ok(())
}

fn parse_vrc7_chunk(payload: &[u8]) -> Result<NsfVrc7Spec, NsfError> {
    if !matches!(payload.len(), 1 | 129 | 153) {
        return Err(NsfError::InvalidMandatoryChunk {
            id: *b"VRC7",
            detail: "expected 1, 129, or 153 bytes",
        });
    }
    let device = match payload[0] {
        0 => NsfVrc7Device::Vrc7,
        1 => NsfVrc7Device::Ym2413,
        _ => {
            return Err(NsfError::InvalidMandatoryChunk {
                id: *b"VRC7",
                detail: "unknown OPLL device byte",
            });
        }
    };
    let custom_patches = if payload.len() == 1 {
        None
    } else {
        // Patch 0 occupies bytes 1..9 (expected zero); patches 1..=15 follow at 9..129.
        let mut table = [[0u8; 8]; 18];
        for (slot, chunk) in payload[9..129].chunks_exact(8).enumerate() {
            table[slot].copy_from_slice(chunk);
        }
        if payload.len() == 153 {
            for (slot, chunk) in payload[129..153].chunks_exact(8).enumerate() {
                table[15 + slot].copy_from_slice(chunk);
            }
        } else {
            table[15..18].copy_from_slice(&DEFAULT_RHYTHM_PATCHES);
        }
        Some(table)
    };
    Ok(NsfVrc7Spec {
        device,
        custom_patches,
    })
}

fn parse_song_list(payload: &[u8], song_count: u8) -> Option<Vec<u8>> {
    if payload.is_empty() || payload.iter().any(|&id| id >= song_count) {
        return None;
    }
    Some(payload.to_vec())
}

fn parse_durations(payload: &[u8], tracks: &mut [NsfTrackMetadata], is_fade: bool) {
    if payload.len() % 4 != 0 {
        return;
    }
    for (track, chunk) in tracks.iter_mut().zip(payload.chunks_exact(4)) {
        let raw = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let ms = u32::try_from(raw).ok();
        if is_fade {
            track.fade_ms = ms;
        } else {
            track.time_ms = ms;
        }
    }
}

fn parse_track_strings(payload: &[u8], tracks: &mut [NsfTrackMetadata], is_author: bool) {
    for (track, raw) in tracks.iter_mut().zip(split_nul_strings(payload)) {
        let value = decode_text_slice(raw, false);
        if is_author {
            track.author = value;
        } else {
            track.label = value;
        }
    }
}

fn parse_auth_chunk(payload: &[u8], metadata: &mut NsfMetadata) {
    let parts = split_nul_strings(payload);
    if let Some(title) = parts.first().and_then(|s| decode_text_slice(s, true)) {
        metadata.title = Some(title);
    }
    if let Some(artist) = parts.get(1).and_then(|s| decode_text_slice(s, true)) {
        metadata.artist = Some(artist);
    }
    if let Some(copyright) = parts.get(2).and_then(|s| decode_text_slice(s, true)) {
        metadata.copyright = Some(copyright);
    }
    if let Some(ripper) = parts.get(3).and_then(|s| decode_text_slice(s, true)) {
        metadata.ripper = Some(ripper);
    }
}

fn parse_mixe_chunk(payload: &[u8], mix: &mut NsfMixOverrides) {
    if payload.len() % 3 != 0 {
        return;
    }
    for record in payload.chunks_exact(3) {
        let device = usize::from(record[0]);
        let mb = i16::from_le_bytes([record[1], record[2]]);
        if let Some(slot) = mix.levels_mb.get_mut(device) {
            *slot = Some(mb);
        }
    }
}

fn parse_regn_chunk(payload: &[u8]) -> Option<NsfRegionSupport> {
    if !matches!(payload.len(), 1 | 2) {
        return None;
    }
    let mask = payload[0];
    if mask == 0 || (mask & !0x07) != 0 {
        return None;
    }
    let preferred = match payload.get(1).copied() {
        Some(raw) => Some(NsfRegion::from_code(raw)?),
        None => None,
    };
    Some(NsfRegionSupport {
        mask,
        preferred,
        from_regn_chunk: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_nsf1(
        load_addr: u16,
        init_addr: u16,
        play_addr: u16,
        expansion: u8,
        program: &[u8],
    ) -> Vec<u8> {
        let mut raw = vec![0u8; NSF_HEADER_LEN];
        raw[0..5].copy_from_slice(NSF_MAGIC);
        raw[5] = 1; // NSF v1
        raw[6] = 2; // 2 songs
        raw[7] = 1; // start song 1
        raw[8..10].copy_from_slice(&load_addr.to_le_bytes());
        raw[10..12].copy_from_slice(&init_addr.to_le_bytes());
        raw[12..14].copy_from_slice(&play_addr.to_le_bytes());
        raw[0x0e..0x18].copy_from_slice(b"Test Album");
        raw[0x2e..0x39].copy_from_slice(b"Test Artist");
        raw[0x4e..0x57].copy_from_slice(b"2026 Test");
        raw[0x6e..0x70].copy_from_slice(&16_666u16.to_le_bytes());
        raw[0x78..0x7a].copy_from_slice(&20_000u16.to_le_bytes());
        raw[0x7a] = 0x02; // dual, NTSC preferred
        raw[0x7b] = expansion;
        raw.extend_from_slice(program);
        raw
    }

    fn push_chunk(dst: &mut Vec<u8>, id: [u8; 4], payload: &[u8]) {
        dst.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        dst.extend_from_slice(&id);
        dst.extend_from_slice(payload);
    }

    #[test]
    fn parses_nsf1_normalizes_legacy_speeds_and_rejects_vt02() {
        let raw = minimal_nsf1(0x8000, 0x8000, 0x8003, NsfExpansion::VRC6, &[0x60; 8]);
        let parsed = NsfContainer::parse(&raw).unwrap();
        assert_eq!(parsed.format, NsfFormat::Nsf1);
        assert_eq!(parsed.song_count, 2);
        assert_eq!(parsed.start_song, 0);
        assert!(!parsed.banked);
        assert!(parsed.expansion.vrc6());
        assert_eq!(parsed.metadata.title.as_deref(), Some("Test Album"));
        assert_eq!(parsed.metadata.artist.as_deref(), Some("Test Artist"));
        assert_eq!(parsed.resolve_region(None), NsfRegion::Ntsc);
        assert_eq!(parsed.resolve_region(Some(NsfRegion::Pal)), NsfRegion::Pal);
        // Legacy NSF v1 normalizes 16_666 -> 16_639 and 20_000 -> 19_997.
        assert_eq!(
            parsed.resolve_cadence(NsfRegion::Ntsc),
            NsfPlayCadence::Microseconds(DEFAULT_NTSC_SPEED_US)
        );
        assert_eq!(
            parsed.resolve_cadence(NsfRegion::Pal),
            NsfPlayCadence::Microseconds(DEFAULT_PAL_SPEED_US)
        );
        assert_eq!(
            parsed.resolve_cadence(NsfRegion::Dendy),
            NsfPlayCadence::Microseconds(DEFAULT_PAL_SPEED_US)
        );

        // VT02+ bit 6 must be rejected.
        let vt02 = minimal_nsf1(0x8000, 0x8000, 0x8003, NsfExpansion::VT02_PLUS, &[0x60; 4]);
        assert_eq!(
            NsfContainer::parse(&vt02),
            Err(NsfError::UnsupportedExpansion(NsfExpansion::VT02_PLUS))
        );
    }

    #[test]
    fn parses_nsf2_with_mandatory_suffix_custom_rates_and_suppressed_play() {
        let program = [0x60u8; 16];
        let mut raw = minimal_nsf1(0x8000, 0x8000, 0x0000, NsfExpansion::MMC5, &program);
        raw[5] = 2; // NSF2
        raw[0x6e..0x70].copy_from_slice(&16_666u16.to_le_bytes()); // kept verbatim in NSF2
        raw[0x7c] = Nsf2Features::IRQ
            | Nsf2Features::NON_RETURNING_INIT
            | Nsf2Features::SUPPRESS_PLAY
            | Nsf2Features::METADATA_REQUIRED;
        let len_bytes = u32::try_from(program.len()).unwrap().to_le_bytes();
        raw[0x7d..0x80].copy_from_slice(&len_bytes[..3]);

        // Without suffix -> error when bit 7 is set.
        assert_eq!(
            NsfContainer::parse(&raw),
            Err(NsfError::MissingRequiredSuffix)
        );

        // Append valid metadata suffix with tlbl, time, fade, regn, NEND.
        push_chunk(&mut raw, *b"tlbl", b"Intro\0Stage 1\0");
        let mut times = Vec::new();
        times.extend_from_slice(&0i32.to_le_bytes()); // explicit 0 ms!
        times.extend_from_slice(&45_000i32.to_le_bytes());
        push_chunk(&mut raw, *b"time", &times);
        let mut fades = Vec::new();
        fades.extend_from_slice(&0i32.to_le_bytes());
        fades.extend_from_slice(&2_500i32.to_le_bytes());
        push_chunk(&mut raw, *b"fade", &fades);
        push_chunk(&mut raw, *b"regn", &[0x07, 0x02]); // NTSC|PAL|Dendy, prefer Dendy
        push_chunk(&mut raw, *b"NEND", &[]);

        let parsed = NsfContainer::parse(&raw).unwrap();
        assert_eq!(parsed.format, NsfFormat::Nsf2);
        assert!(parsed.features.irq());
        assert!(parsed.features.non_returning_init());
        assert!(parsed.features.suppress_play());
        assert_eq!(parsed.play_addr, 0); // allowed because PLAY is suppressed
        assert_eq!(parsed.resolve_region(None), NsfRegion::Dendy);
        // NSF2 does not normalize 16_666.
        assert_eq!(
            parsed.resolve_cadence(NsfRegion::Ntsc),
            NsfPlayCadence::Microseconds(16_666)
        );
        assert_eq!(parsed.metadata.tracks[0].label.as_deref(), Some("Intro"));
        assert_eq!(parsed.metadata.tracks[0].time_ms, Some(0));
        assert_eq!(parsed.metadata.tracks[0].fade_ms, Some(0));
        assert_eq!(parsed.metadata.tracks[1].label.as_deref(), Some("Stage 1"));
        assert_eq!(parsed.metadata.tracks[1].time_ms, Some(45_000));
        assert_eq!(parsed.metadata.tracks[1].fade_ms, Some(2_500));
    }

    #[test]
    fn parses_nsfe_chunks_playlist_rate_vrc7_mixe_and_enforces_mandatory_rules() {
        let mut raw = NSFE_MAGIC.to_vec();
        let mut info = Vec::new();
        info.extend_from_slice(&0x6000u16.to_le_bytes()); // FDS $6000 load
        info.extend_from_slice(&0x6000u16.to_le_bytes());
        info.extend_from_slice(&0x6004u16.to_le_bytes());
        info.push(0x00); // NTSC
        info.push(NsfExpansion::FDS | NsfExpansion::VRC7);
        info.push(3); // 3 songs
        info.push(2); // start song 2
        push_chunk(&mut raw, *b"INFO", &info);
        // All-zero BANK still enables banking in NSFe!
        push_chunk(&mut raw, *b"BANK", &[0, 0, 0, 0, 0, 0, 0, 0]);
        push_chunk(&mut raw, *b"DATA", &[0x60; 16]);
        let mut rate = Vec::new();
        rate.extend_from_slice(&16_000u16.to_le_bytes());
        rate.extend_from_slice(&19_500u16.to_le_bytes());
        rate.extend_from_slice(&19_800u16.to_le_bytes());
        push_chunk(&mut raw, *b"RATE", &rate);
        let mut vrc7 = vec![1u8]; // YM2413
        vrc7.extend_from_slice(&[0u8; 152]);
        vrc7[9] = 0x42; // custom patch 1 byte 0
        push_chunk(&mut raw, *b"VRC7", &vrc7);
        push_chunk(&mut raw, *b"plst", &[2, 0, 2]); // repeats allowed
        push_chunk(&mut raw, *b"tlbl", b"One\0Two\0Three\0");
        push_chunk(&mut raw, *b"taut", b"Alice\0\0Charlie\0");
        push_chunk(&mut raw, *b"auth", b"Suite\0Composer\x001989\0Ripper\0");
        let mut mixe = Vec::new();
        mixe.push(3);
        mixe.extend_from_slice(&1_200i16.to_le_bytes());
        mixe.push(3);
        mixe.extend_from_slice(&950i16.to_le_bytes()); // last entry wins
        mixe.push(99);
        mixe.extend_from_slice(&500i16.to_le_bytes()); // unknown device ignored
        push_chunk(&mut raw, *b"mixe", &mixe);
        push_chunk(&mut raw, *b"xxxx", b"unknown optional skipped");
        push_chunk(&mut raw, *b"NEND", &[]);
        raw.extend_from_slice(b"TRAILING IGNORED");

        let parsed = NsfContainer::parse(&raw).unwrap();
        assert_eq!(parsed.format, NsfFormat::Nsfe);
        assert!(parsed.banked);
        assert_eq!(parsed.load_addr, 0x6000);
        assert_eq!(parsed.effective_playlist(), vec![2, 0, 2]);
        assert_eq!(parsed.initial_playlist_index(), 0);
        assert_eq!(parsed.vrc7.device, NsfVrc7Device::Ym2413);
        assert_eq!(parsed.vrc7.custom_patches.unwrap()[0][0], 0x42);
        assert_eq!(parsed.metadata.mix.levels_mb[3], Some(950));
        assert_eq!(parsed.metadata.title.as_deref(), Some("Suite"));
        assert_eq!(parsed.metadata.ripper.as_deref(), Some("Ripper"));
        assert_eq!(parsed.metadata.tracks[1].author, None);
        assert_eq!(parsed.metadata.tracks[2].author.as_deref(), Some("Charlie"));
        assert_eq!(
            parsed.resolve_cadence(NsfRegion::Dendy),
            NsfPlayCadence::Microseconds(19_800)
        );

        // Unknown uppercase chunk must be rejected.
        let mut bad = NSFE_MAGIC.to_vec();
        push_chunk(&mut bad, *b"INFO", &info);
        push_chunk(&mut bad, *b"DATA", &[0x60]);
        push_chunk(&mut bad, *b"XXXX", &[1, 2]);
        push_chunk(&mut bad, *b"NEND", &[]);
        assert_eq!(
            NsfContainer::parse(&bad),
            Err(NsfError::UnsupportedMandatoryChunk(*b"XXXX"))
        );
    }

    #[test]
    fn optional_malformed_nsf2_suffix_falls_back_and_chunk_rules_reject_invalid_layouts() {
        // NSF2 bit 7 clear: malformed suffix is ignored and base header stays usable.
        let program = [0x60u8; 8];
        let mut nsf2 = minimal_nsf1(0x8000, 0x8000, 0x8003, 0, &program);
        nsf2[5] = 2;
        nsf2[0x7c] = Nsf2Features::IRQ; // bit 7 clear
        let len_bytes = u32::try_from(program.len()).unwrap().to_le_bytes();
        nsf2[0x7d..0x80].copy_from_slice(&len_bytes[..3]);
        push_chunk(&mut nsf2, *b"XXXX", &[1, 2, 3]); // unknown uppercase in optional suffix
        let parsed = NsfContainer::parse(&nsf2).unwrap();
        assert_eq!(parsed.format, NsfFormat::Nsf2);
        assert_eq!(parsed.metadata.title.as_deref(), Some("Test Album"));

        // NSF2 bit 7 set: forbidden BANK chunk in suffix must error.
        let mut nsf2_req = minimal_nsf1(0x8000, 0x8000, 0x8003, 0, &program);
        nsf2_req[5] = 2;
        nsf2_req[0x7c] = Nsf2Features::METADATA_REQUIRED;
        nsf2_req[0x7d..0x80].copy_from_slice(&len_bytes[..3]);
        push_chunk(&mut nsf2_req, *b"BANK", &[0; 8]);
        push_chunk(&mut nsf2_req, *b"NEND", &[]);
        assert_eq!(
            NsfContainer::parse(&nsf2_req),
            Err(NsfError::ForbiddenSuffixChunk(*b"BANK"))
        );

        // Standalone NSFe: DATA before INFO rejected; duplicate tlbl rejected.
        let mut out_of_order = NSFE_MAGIC.to_vec();
        push_chunk(&mut out_of_order, *b"DATA", &[0x60]);
        push_chunk(&mut out_of_order, *b"NEND", &[]);
        assert_eq!(
            NsfContainer::parse(&out_of_order),
            Err(NsfError::OutOfOrderChunk(*b"DATA"))
        );

        let mut dup = NSFE_MAGIC.to_vec();
        let mut info = Vec::new();
        info.extend_from_slice(&0x8000u16.to_le_bytes());
        info.extend_from_slice(&0x8000u16.to_le_bytes());
        info.extend_from_slice(&0x8003u16.to_le_bytes());
        info.extend_from_slice(&[0, 0, 1, 0]);
        push_chunk(&mut dup, *b"INFO", &info);
        push_chunk(&mut dup, *b"DATA", &[0x60; 8]);
        push_chunk(&mut dup, *b"tlbl", b"A\0");
        push_chunk(&mut dup, *b"tlbl", b"B\0");
        push_chunk(&mut dup, *b"NEND", &[]);
        assert_eq!(
            NsfContainer::parse(&dup),
            Err(NsfError::DuplicateChunk(*b"tlbl"))
        );
    }
}
