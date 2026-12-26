// SPDX-License-Identifier: MPL-2.0
//! Terraonion `MegaSD` — MD+ cartridge audio interface (device manual Rev. 2).
//!
//! # Used in
//!
//! Mega Drive / Genesis, as the explicit `MegaSD` MD+ cartridge-device
//! profile on a linear board: `Board::megasd = Some(Config)` in
//! `crate::board`. It is never inferred from a ROM, header or the key
//! bytes, is not routed through Mode 1/MSU-MD, and cannot be combined
//! with the older `md_plus` transport flag. This does not redefine the
//! existing `MegaSD` mapper profiles (`MegaSdSsf2`, `MegaSdWritable`); see
//! `crates/top-cart/src/profiles.rs` and `crates/top-cart/src/lib.rs` for
//! those contracts. Host pack import lives in
//! `crates/top-content/src/disc/mdplus.rs`; host companion matching in
//! `crates/top-runtime/src/megasd.rs`.
//!
//! # Overview
//!
//! The vendor manual \[1] is the primary contract. Where it is silent, this
//! device follows Genesis Plus GX \[7], compared with `PicoDrive` \[8]:
//! `consensus` where the two agree, `single-source (GPGX)` where they
//! differ or only \[7] models the point. Neither is a hardware
//! measurement; U-0531 and U-0532 list what a cartridge must confirm. Hack
//! driver source was read as the software under test; no source is
//! reproduced here. `official` below means authoritative for Terraonion's
//! own device. Driver observations are `single-source`, not measurements
//! of hardware. Page numbers count PDF pages of the DEV manual \[1],
//! including the cover. No PCM codecs, host I/O or wall-clock time sources
//! live here; all offsets in this module are sectors, and resident PCM
//! playback is clocked in emulated reference ticks (behaviour note 10).
//!
//! The default-disabled overlay occupies `$03F7F6–$03FFFF`; accesses
//! otherwise reach ordinary game ROM. Enable it with **one word write** of
//! `$CD54` to `$03F7FA`; two byte writes do not enable it. Any other word
//! written to that port closes it and restores ROM visibility (official
//! \[1] p. 2). Byte writes to the port change nothing, open or closed
//! (consensus \[7]\[8]). See `State::write`.
//!
//! # Register / port map
//!
//! ```text
//! Address           Open-overlay function ([1] p. 2, official)
//! $03F7F6           ID word $4241 (ASCII BA)
//! $03F7F8           ID word $5445 (ASCII TE)
//! $03F7FA           Overlay key/control; reads $CD54 while open ([7][8])
//! $03F7FC           Response to previous command, where defined
//! $03F7FE           Command write / command-completion read
//! $03F800-$03FFFF   2,048-byte shared parameter/result area
//!
//! Version data after command $10 ([1] pp. 2-3, official)
//! $03F800-$03F805   ASCII MEGASD
//! $03F806,$03F807,$03F808  version high/low/build bytes (hh.ll Rrr)
//! $03F809-$03F80B   $00, $FF, $FF
//! $03F80C           32-bit serial number; printed end address is the
//!                   malformed 3F800Fh (byte order unverified, U-0531)
//!
//! Audio commands ([1] pp. 2-5, official). Word write (opcode<<8)|param;
//! response at $03F7FC unless shared-area output is specified.
//! $10  unused; retrieve version/serial block. Response unused.
//! $11  track $01-$63, play once, stop at end. Response unused.
//! $12  track $01-$63, play with loop. Response unused.
//! $13  pause CDDA/WAV. FW<1.04 param unused; since 1.04 fade out for
//!      param audio sectors at 75 sectors/second. Response unused.
//! $14  unused; resume CDDA/WAV. Response unused.
//! $15  set CDDA/WAV volume $00-$FF. Response unused.
//! $16  unused; get playback status (since 1.04). 0/1 not playing/playing.
//! $1A  track $01-$63; loop at offset $03F800-$03F803, sectors from
//!      track start (since 1.04). Response unused.
//! $1B  0 once / 1 loop; shared u32 start at +$000, end at +$004, loop
//!      sector at +$008 relative to $03F800; at end stop or restart at
//!      loop sector (since 1.04). Response unused.
//! $1F  0 once / 1 loop WAV; shared sample loop offset at +$000; NUL-
//!      terminated path at +$004, max 1,023 chars + terminator. Zero
//!      offset loops whole file. 0 open/format error, 1 started.
//!
//! Data and file commands ([1] pp. 3-6, official): capability boundary,
//! not advertised as implemented by this audio device (note 6).
//! $17  data-sector read; 32-bit LBA at $03F800, incl. pregap (usual 150)
//! $18  copy last-read 2,048-byte sector to $03F800-$03FFFF
//! $19  request next CD sector
//! $1C  open file; path at $03F800 (max 1,023 + NUL); 0 error / 1 success
//! $1D  read current file: u32 offset +$000 ($FFFFFFFF continues), count
//!      at +$004, destination at +$008; 0/1. ROM DMA physical offsets
//!      $000000-$7FFFFF; execute/wait in RAM, interrupts off, no ROM
//!      access or ROM VDP DMA during transfer (since 1.04)
//! $1E  directory read: destination at +$000, path at +$004; 0/1. Count
//!      at destination +0-1, then up to 1,000 64-byte records: 63 bytes
//!      name/terminator, flags byte (0 file, 1 directory, $FF parent)
//! $20  read 2,048-byte file block into sector buffer; offset at $03F800
//! $21  read next file block into sector buffer; transfer with $18
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Identification.** The numeric ID words spell **BATE**. The manual
//!    prose says "RATE", contradicting its own numeric values; retain the
//!    numeric values and flag this typo. Do not copy another flashcart's
//!    identification into the `MegaSD` profile (official \[1] p. 2 for the
//!    numeric words; ASCII interpretation is arithmetic). A probe can
//!    enable the overlay, compare these ID words, issue `$1000`, wait for
//!    command completion, then inspect the version block and close the
//!    overlay. This is a proposed test/probe sequence derived from the
//!    documented ports, not proof that every MD+ hack performs it
//!    (official \[1] pp. 2–3, 6, for the constituent operations). See
//!    `State::read`.
//! 2. **Absence and FM fallback are software policy, not a hardware
//!    handshake.** The inspected Comix Zone driver \[4] has no ID/version
//!    probe; its music detour sends a track command and returns instead of
//!    invoking the original music routine, while non-music commands retain
//!    the original routine, and its writer opens, sends and closes without
//!    polling. Therefore a universal "no `MegaSD` → FM fallback" claim is
//!    unsupported and must not become an emulator behavior (single-source
//!    \[4] lines 63–105). Shinobi III \[3] likewise uses open/send/close
//!    and replaces the original music request with a stop request after
//!    selecting CDDA; its source does not establish a hardware-detection
//!    fallback. Twinkle Tale's \[5] optional probe at `$A130D4` is
//!    explicitly for Mega `EverDrive` PRO volume adjustment, not `MegaSD`
//!    detection. Which owner hacks actually provide FM fallback remains
//!    U-0531. Missing-device FM behavior is tested per hack, never
//!    synthesized by the emulator.
//! 3. **Commands and responses.** Commands require word writes. Response
//!    data is at `$03F7FC` unless a shared-area output is specified
//!    (official \[1] p. 2).
//!    - *Completion.* No source gives a processing time. \[7] completes
//!      every command inside the write and always reads the command port as
//!      `$0000`; \[8] does the same except that a play command stays busy
//!      until its next 1/75-second update. This device follows \[7]
//!      (single-source (GPGX)): the command takes effect at the next MD
//!      reference tick, which orders it after the write and before any later
//!      bus cycle, so software always reads ready. A real ARM is slower
//!      (U-0532). A pending edge restored from an older savestate still
//!      completes at its saved tick, reads busy as `$0100` until then, and
//!      ignores and counts further command writes.
//!    - *Parameters.* Shared u32 fields are big endian (consensus \[7]\[8]).
//!    - *Reset.* Power-on and console reset close the overlay (official
//!      \[1] p. 2), clear the response and stop playback (consensus
//!      \[7]\[8]), clear the shared area and restore volume 255
//!      (single-source (GPGX)). The volume is a register value, not the
//!      manual's separate 80% menu option (note 8).
//!    - *Unavailable commands.* `$1C`–`$21` are unsupported and answer 0
//!      (single-source (GPGX); 0 is also the documented error for
//!      `$1C`–`$1F`). `$17`–`$19` without a data track, and undefined
//!      opcodes, change nothing, including the previous response
//!      (single-source (GPGX); \[8] clears the response instead).
//!      Firmware 1.03 treats `$16`, `$1A` and `$1B` as undefined
//!      (official \[1] for their introduction in 1.04). All of these set a
//!      sticky opcode diagnostic bit and leave the shared area and playback
//!      untouched.
//!    - *Invalid selection.* A play command for an absent track is ignored:
//!      current playback and the response are kept and a diagnostic counts
//!      it (single-source (GPGX); \[8] clears the response).
//!
//!    See `State::advance`.
//! 4. **No stop opcode.** There is no separate stop opcode or track-select
//!    latch documented: track selection is the parameter of a play
//!    command. Drivers use `$1300` as stop (and as pause in Comix Zone),
//!    `$1400` as resume, and Shinobi III uses `$1396` for a 150-sector
//!    fade. Those are driver conventions; do not infer that pause resets
//!    the playback cursor (official \[1] pp. 3–5 for the command
//!    inventory; single-source \[4] lines 32–57 and \[3] stop/fade
//!    routines). 150/75 = 2 seconds; the 8-bit parameter allows at most
//!    255/75 = 3.4 seconds in that encoding (official units; bounds are
//!    arithmetic). There is no fade-in command. The manual does not define
//!    the points below; they are single-source (GPGX) \[7], because \[8]
//!    implements neither volume nor fades:
//!    - `$13` acts only while playing. Parameter 0 pauses at once and
//!      cancels a running fade. A nonzero parameter starts a fade of that
//!      many sectors, or restarts a running one from the volume register.
//!    - The fade is linear from the volume register to silence. At its end
//!      playback is paused, the cursor stays where it was and the volume
//!      register is unchanged, so `$14` resumes at full register volume.
//!    - `$14` acts only while paused. It neither restarts a stopped or
//!      ended track nor disturbs a running fade.
//!    - `$15` during a fade keeps the fade running: the new volume scales
//!      the rest of the envelope and is the volume left afterwards.
//!    - Volume is linear, register/255.
//!    - A play command cancels a fade and starts at the selection's first
//!      sample, including when the same track is already playing. A track
//!      that ends during a fade is ended and its fade cancelled.
//!
//!    See [`State::pcm_level`].
//! 5. **Ready is different from playing.** After command submission the
//!    ARM is busy; software must send no further command until it
//!    completes. Read `$03F7FE`: **high byte zero** means command
//!    processing finished; nonzero means still processing. The manual does
//!    not prescribe a `$FFFF` busy value or a particular low-byte value.
//!    The overlay may be closed while a command runs, then reopened to poll
//!    it (official \[1] p. 6). Command completion is not track completion:
//!    use `$16` for the documented playing/not-playing response, 0 or 1 in
//!    the response word (official \[1] p. 3; \[8] places it in the high
//!    byte). A fading track is still playing. The manual gives no busy
//!    duration, time to first sample, result visibility during busy or
//!    effect of a write while busy; note 3 states the adopted contract and
//!    U-0532 keeps the hardware question open.
//! 6. **Data and file commands.** These are part of the vendor interface
//!    (register map above), even though no use of them was found in the
//!    inspected music command paths; do not silently advertise them as
//!    implemented here (official \[1] pp. 3–6; single-source \[3]\[4]\[5]
//!    for the inspected driver paths). For file commands, `/` separates
//!    path components; `./` makes paths relative to the loaded ROM
//!    directory, otherwise they start at SD root. `$1F` requires 44,100 Hz,
//!    16-bit stereo WAV and uses the ordinary CDDA pause/resume commands
//!    (official \[1] pp. 4–5). The manual's `$1D` prose prints
//!    `3F807h–3F80Bh` as a physical ROM-offset byte range despite the
//!    preceding destination field; do not guess that apparent typo's lane
//!    semantics. It also documents `$03F808 = $00` as "Transfer to ROM",
//!    implying a destination-type selector whose other values it never
//!    defines; treat every other value as undefined (U-0531). Multi-byte
//!    file fields, short reads and bus ownership timing also need
//!    confirmation (U-0531, `unknown`). This device marks these opcodes
//!    unsupported (note 3) and never invents successful empty results;
//!    future file support must bind guest paths to an immutable prepared
//!    virtual SD content manifest, not the live host filesystem, with
//!    deterministic, restorable cursors and DMA events.
//! 7. **Soundpack layout.** The original launcher contract is a directory
//!    containing **one `.MD` ROM**, a `.CUE` and one or more `.BIN`
//!    files; the ROM basename does not matter. The folder appears as MD+.
//!    This is a device-launcher convention, not a same-basename ROM/CUE
//!    requirement (official \[2]). The manual also demonstrates CUE
//!    `FILE … WAVE` entries, so MD+ audio need not be a monolithic BIN
//!    (official \[1] p. 7). Track play commands select **CUE track numbers
//!    1–99**; there is no documented `rom-1.wav`, zero-padding or fixed
//!    numeric filename lookup rule for these commands. The CUE provides
//!    the association; `$1F` instead takes an explicit path (official
//!    \[1] pp. 3–5, 7). `MegaSD` runs CUE+BIN disc images (whether per-track
//!    BIN sets are accepted is not pinned in \[2]; treat it as
//!    unconfirmed) and requires uncompressed CDDA/WAV; \[2] explicitly
//!    excludes compressed audio ("MP3, FLAC, etc"). OGG support is not
//!    documented and is outside this uncompressed contract. Do not
//!    advertise MP3/OGG as `MegaSD` hardware formats; host transcoding, if
//!    separately chosen, would be a content-import feature (official
//!    \[2]; official \[1] p. 5 for WAV restrictions). Since firmware 1.04,
//!    per-track CUE comments override the code's loop mode and offset;
//!    they follow the applicable `TRACK` declaration: `REM LOOP` forces
//!    looping, `REM LOOP n` restarts `n` sectors from track start, and
//!    `REM NOLOOP` forces no loop (official \[1] pp. 6–7). Do not convert
//!    sample-offset `$1F` loop fields into sector offsets without
//!    preserving their units. A loop offset at or past the end of its track
//!    loops from the track start (single-source (GPGX)). For `$1B`
//!    (single-source (GPGX) unless noted; \[8] applies no CUE override):
//!    - Bit 0 of the parameter selects looping; other bits are ignored.
//!    - The start track is the first one that ends after the start sector.
//!      Without one the command is ignored like an absent track. A start
//!      sector before that track moves to its first sector.
//!    - The end sector is exclusive. One past the last track is clamped to
//!      that track's end. One at or before the start sector selects the end
//!      of the start track.
//!    - The start track's CUE comment replaces the command's loop mode and
//!      loop sector, with its offset counted from the track start.
//!    - The loop sector must lie from the start track's first sector up to
//!      the effective end, otherwise the start track's first sector is
//!      used. That sector can precede the start sector. \[7] also refuses a
//!      loop sector in a later track; the manual states no such limit, so
//!      it is accepted here (official \[1] pp. 2–5; \[8] accepts it too).
//!
//!    Conflicting repeated comments, parsing case/spacing and
//!    INDEX/pregap interactions are unspecified (`unknown`, U-0532). A soundpack can pair a CUE with audio files,
//!    leaving the ROM/patch separate; CUE filenames are lookup metadata,
//!    not a firmware identity test. The host import subset, its fail-closed
//!    boundaries and the pack fingerprint are in
//!    `crates/top-content/src/disc/mdplus.rs`.
//! 8. **Mixing with FM and PSG.** `MegaSD` adds cartridge audio while the hack
//!    controls the game's native sound requests: Comix Zone preserves
//!    non-music requests and substitutes MD+ music, Shinobi III preserves
//!    the horse-galloping effect while translating other music requests.
//!    That supports the software need to keep native effects during CDDA
//!    music; it does not measure relative FM/PSG gain (single-source \[4]
//!    lines 63–99, \[3]). The user manual's CDDA volume option defaults to
//!    **80%**, with RF5C164 PCM also defaulting to 80%; it says these mimic
//!    real Mega CD levels and higher settings may distort. This menu option
//!    must not be equated to an inferred `$15` register reset value
//!    (official \[2]). `$15` affects CDDA/WAV, with no documented command
//!    controlling console FM/PSG (official \[1] p. 3). 44.1 kHz/16-bit/
//!    stereo is explicitly specified for direct WAV playback (official
//!    \[1] p. 5). The mixer applies the documented 80% default as linear
//!    amplitude, the law \[7] uses for its own CD-DA percentage
//!    (single-source (GPGX); its default is 100%). The references do not
//!    provide `MegaSD` DAC rate,
//!    filtering, gain in dB relative to FM/PSG, clipping arithmetic, output
//!    delay, seek latency, gapless-loop sample boundaries or PAL/NTSC
//!    timing effects (U-0532, `unknown`). The 2023 WAV/SFX experiment \[6]
//!    is not proof of simultaneous independent WAV and CDDA streams: its
//!    author explicitly had no `MegaSD` to test it (single-source \[6]).
//! 9. **Other `MegaSD` features and profile separation.** The basic
//!    CD-enhancement mode does **not** expose extra Mega CD hardware. The
//!    manual separately describes `SEGA MEGASD` Mode 1 and the `SEGA SSF2`
//!    enhanced mapper. The Mode 1 overlay is available but the vendor
//!    discourages using it because it interferes with normal CD processing
//!    (official \[1] pp. 2, 7–8). The enhanced SSF2 profile can expose
//!    16 KiB odd-byte NV-SRAM as special bank `$80`, or the Mega CD PCM
//!    chip as bank `$81` in `$380000–$3FFFFF`, with writes gated by W in
//!    `$A130F0`. PCM registers are odd bytes `$380001–$381FFF` and wave
//!    memory odd bytes `$382001–$383FFF`. The manual directs `$1D` users to
//!    this mapper for physical ROM data beyond `$400000` (official \[1]
//!    pp. 5, 8–9). These capabilities do not establish that ordinary music
//!    hacks require them. No SRAM/mapper-overlay use was found in the
//!    inspected music paths; the optional other-cart volume probe is the
//!    exception already distinguished in note 2. The WAV experiment's
//!    author expressed interest in replacing effects but reported no
//!    hardware validation. This is a bounded source survey, not a census of
//!    every hack (single-source \[3]\[4]\[5]\[6]). Per-title extra-feature
//!    requirements remain U-0533.
//! 10. **Composition boundaries (P2/P3).** The device is selected only by
//!     `Board::megasd = Some(Config)` on a linear board; the older `md_plus`
//!     transport flag is separate and cannot be combined with this profile,
//!     and it is never routed through Mode 1/MSU-MD. Project each imported
//!     track into a CUE-number-indexed slice of [`Track`] (holes are
//!     zero-length entries), bind that immutable projection with
//!     [`Config::with_tracks`], and call `install_megasd_tracks` before
//!     running. [`Track::start_sector`] is copied without rebasing: sector
//!     zero is the beginning of the resident timeline, including the initial
//!     virtual 150-sector pregap (track 1 normally starts at 150); `$1B`
//!     range and loop sectors use that same origin when compared with track
//!     extents. The configuration binds the pack fingerprint and projection
//!     digest; the existing machine identity binds ROM bytes. There is no
//!     host import dependency in core: `top-core` receives and projects the
//!     immutable metadata through its own API (`install_megasd_audio` in
//!     `crates/top-core/src/md/machine.rs`). `Cartridge::megasd_state`
//!     reports command intent and sticky diagnostics;
//!     `tracks_not_installed` explicitly reports a bound but absent track
//!     projection, failed play requests increment `invalid_requests`
//!     alongside it, and it is recomputed from the actual immutable
//!     attachment on construction, reset, install and savestate load — a
//!     saved false value cannot hide an absent attachment in a fresh
//!     machine; reinstall the matching projection to clear it.
//!     `advance_to`/`next_output_change` use emulated reference ticks.
//!     State includes pending command parameters and its completion edge,
//!     shared data, selection, absolute sector range/loop, CUE provenance,
//!     playing/paused/ended tag, volume and requested fade duration
//!     (implicit zero destination), starting volume and emulated start edge,
//!     and (P3) a PCM cursor/fraction; P2 performed no audio progression or
//!     mixing. `install_megasd_audio` consumes the resident timeline without
//!     copying sector storage, checks the canonical MD+ pack fingerprint
//!     against the explicit board and extents against resident audio, and
//!     requires a matching attachment before loading a PCM savestate (a
//!     command-only P2 state may be inspected without it). The cursor
//!     position is an absolute stereo sample-pair index in the same resident
//!     timeline; sector and within-sector sample are derived without loss.
//!     Phase is a remainder over the exact MD reference tick frequency.
//!     End, loop and fade transitions are device deadlines, independent of
//!     the host mix grid. The source is projected onto the mixer as
//!     expansion PCM with the gain of note 8. The first pair becomes
//!     available on command completion and loops have no gap (single-source
//!     (GPGX)). The 48 kHz mixer uses the same band-limited reconstruction
//!     as Mode 1 CD-DA (ADR-0005 §4, U-3610). Its delay does not affect
//!     the cursor, FM or PSG. CART File chunk v3 appended the command state and
//!     v4 appends the clocked cursor; the frozen v2 layout and its migration
//!     (MD+ absent) are retained, the enclosing MD/CD/32X File chunks remain
//!     separate and retain their versions, and positional images still
//!     require an exact matching schema. A v3 save with a fade in progress
//!     restarts the full requested fade duration at the load cut; elapsed
//!     fade progress is unavailable. See [`State`], [`Cursor`] and
//!     `Cartridge::install_megasd_tracks`.
//! 11. **Verified media identities.** Metadata observation only; no hardware
//!     authority. Columns, `ArcadeTV` v20230330 (the smaller of two Columns
//!     entries): ZIP 90,302 bytes, SHA-1
//!     `a41b9a30ff04a2a911dbfe7eb642304e3ddb7b00`; one 262,144-byte `.md`
//!     prepatched ROM (SHA-1 `88a9e81128957bfb410ba8445cb82f327e6443c3`);
//!     no IPS, CUE or audio. `NewZealand` Story, Infinest v1.0 / Fabio color
//!     v1.0 (non-Extended entry): ZIP 22,066,477 bytes, SHA-1
//!     `9d06e1c80281b520240e1cda0c925034fe404a40`; one 524,288-byte `.md`
//!     prepatched ROM (SHA-1 `0ed8cfffd4f315d76e7fdc17a663fe6171d072b8`),
//!     one CUE (SHA-1 `b33e88a0a033d76334edf207b1c6ef1f66323260`), 16 `.wav`
//!     files, no IPS. Track SHA-1s in order: `e5d2f8ffccbee09d437adadcec8b3ae20260dfbe`,
//!     `d757ffccaafbad34353964e0b96c563154ec5ee4`,
//!     `73a6c2c3f88a4b1bc9e5e87c098c9dcb9d9d3270`,
//!     `45c5bcf277e33805130bb476cb1706a78a89bf4c`,
//!     `fd60069fae9e0f315bf2f9a0ac6bf1f5d9f30468`,
//!     `e7972261518c2f285aac23358b5dc1b49db66921`,
//!     `6a3afaaf9082dd899ae918e4bfd88dfcde385191`,
//!     `6eaccaa095fb615a474557fa01d69f95a2d324bd`,
//!     `25ae2c35e18c095e8934c261ecae2996e70ac09c`,
//!     `2463df09be530d8b27440e22f193cd125feb10bf`,
//!     `7fc1af35ea79d21b2029322a704b16e91d7a0efd`,
//!     `e8137662370193d1d5af21402d596924c52d61e1`,
//!     `0d5601f7c87e56c4118c87dd2fb1ebb53176469e`,
//!     `60c3848baa21ce79a87bec35f9a5d10ed0303d5e`,
//!     `87853e60411d808eb6970f32e4df0afb229bd768`,
//!     `30dc7dae0dad463e13fd7abaa7aba049f42d21c4`. Neither sample contained
//!     an IPS patch. WAV encoding and compatibility with other formats
//!     remain open (U-0533).
//!
//! # Known unknowns
//!
//! - [U-0531] — Per-hack FM fallback; hardware confirmation of the reset,
//!   readback and error contract; serial byte order, the malformed serial endpoint, `$1D` destination
//!   byte-range text and destination-type values, error/field gaps.
//! - [U-0532] — Real command latency, hardware confirmation of the audio
//!   transitions, DAC and mix level, simultaneous streams, CUE edge cases
//!   and `$1F` override rules.
//! - [U-0533] — Bounded corpus coverage (IPS presence, other audio
//!   formats), per-hack extra-device requirements.
//! - [U-0167] — Flash-cart command matrix for other vendors and shipping
//!   timing; partially answered for documented `MegaSD` commands, still open.
//!
//! # References
//!
//! 1. Terraonion, *MEGA SD DEV MANUAL REV.2*, 9 pages, PDF created
//!    2020-01-08 (`official`; same document as cartridge key K10).
//!    [Original URL](https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf)
//!    (404 during the research); [archived locator](https://web.archive.org/web/20230314184450/https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf);
//!    [vendor-authored PDF attached by ArcadeTV](https://github.com/ekeeke/Genesis-Plus-GX/files/11311641/MegaSD_DEV_Manual.pdf),
//!    actually inspected; SHA-1 `232584e40d586cfc4485cd95726a4f42ac3bf947`.
//!    Read in full; register and version pages also rendered and visually
//!    checked.
//! 2. Terraonion, *`MegaSD` Instruction Manual*, June 2019 (`official`
//!    hosted PDF, two large foldout pages; SHA-1
//!    `de3476366189e90e5c77a95310ed1a98ab7f1f4f`), sections named in the
//!    notes above.
//! 3. Infinest, [Shinobi III patch.asm](https://github.com/Infinest/Shinobi-III-MD-Plus/blob/4021edbeb62ec2297a14a2060d8571b7fbc478d9/patch.asm),
//!    `CDDA_STOP_LOGIC`, `CDDA_FADE_OUT_LOGIC`, `LOOP_LIST`,
//!    `WRITE_MD_PLUS_FUNCTION` (`single-source`, driver behavior).
//! 4. Infinest, [Comix Zone patch.asm](https://github.com/Infinest/Comix-Zone-MD-Plus/blob/9ef0d369d1935f854491ff5fa515e2442f581e83/patch.asm),
//!    lines 32–105 (`single-source`, driver behavior).
//! 5. Infinest, [Twinkle Tale patch.asm](https://github.com/Infinest/Twinkle-Tale-MD-Plus/blob/4c2436e02cced32618fc081e0a684af62b72de48/patch.asm),
//!    reset detour and command writer (`single-source`, driver behavior).
//! 6. `ArcadeTV`, [2023-04-24 MD+ WAV experiment](https://github.com/ekeeke/Genesis-Plus-GX/issues/503),
//!    opening post and `ArcadeTV`'s replies only (`single-source`; the
//!    author explicitly lacked `MegaSD` hardware, so not a hardware result).
//!    The inspected media identities in note 11 are a metadata observation
//!    with SHA-1 identities only; no bytes are reproduced here. Test
//!    strategy follows from the notes: an authored test ROM logging command
//!    reads against emulated timestamps, one-shot/loop/range/volume/fade
//!    exercises compared by sample hash and transition timestamp, replay
//!    under different host buffer sizes, and per-hack acceptance against
//!    recorded hardware runs. The `msuplus-tracker` API lookup returned 404, and the
//!    accessible `msu-md-sonic`/`msu-md-sonic2` repositories are MSU-MD, so
//!    they were not substituted as MD+ driver evidence.
//! 7. Genesis Plus GX (GPGX), commit `6f6d34f43e4bb691588361f99f0733b78424c698`
//!    (`single-source`, the only complete MD+ model found):
//!    `core/cart_hw/megasd.c:79-101` reset, `:355-474` playback, loop and
//!    fade progress, `:479-890` overlay writes and commands, `:892-973`
//!    overlay reads, `core/cd_hw/cdd.c:212-234` CD reset, `:1500-1590`
//!    volume and mix percentage. Its own comment says that command
//!    processing time is not emulated.
//! 8. `PicoDrive`, commit `acf78313371b412fb021c849298ad7b03b9e8d95`,
//!    `pico/cd/megasd.c:38-272` (`single-source`; its author states that it
//!    was written from \[1] without the device). It returns `RATE` instead
//!    of the manual's numeric ID; note 1 stands.
//!
//! [U-0167]: archived source
//! [U-0531]: archived source
//! [U-0532]: archived source
//! [U-0533]: archived source
use top_state::{Pod, Put, Xxh64, pod_struct};

use crate::Beat;
use crate::megasd_v3::StateV3;

/// Reference ticks from a command write to its effect (note 3): after the
/// write, before any later bus cycle. The real ARM latency is U-0532.
const COMMAND_TICKS: u64 = 1;

pub const PCM_RATE: u64 = 44_100;
pub const SAMPLES_PER_SECTOR: u64 = 588;
pub const SECTORS_PER_SECOND: u64 = 75;
/// Full scale of the linear `$15` volume register (note 4).
pub const VOLUME_FULL_SCALE: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    /// Absolute MD reference tick of this cursor/phase.
    pub at: u64,
    /// Absolute stereo sample pair in the resident timeline, including pregap.
    pub position: u64,
    /// Numerator remainder, denominator `hz`, at 44,100 samples per second.
    pub phase: u64,
    /// Three times the MD master frequency; zero means P2 command-only mode.
    pub hz: u64,
    /// Last play, pause, resume, loop, fade-end or track-end edge.
    pub transition_tick: u64,
    pub loops: u64,
}
pod_struct!(Cursor { 1 => at: u64, 2 => position: u64, 3 => phase: u64,
    4 => hz: u64, 5 => transition_tick: u64, 6 => loops: u64 });
impl Cursor {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            at: 0,
            position: 0,
            phase: 0,
            hz: 0,
            transition_tick: 0,
            loops: 0,
        }
    }
    #[must_use]
    pub fn sector(&self) -> u32 {
        u32::try_from(self.position / SAMPLES_PER_SECTOR).unwrap_or(u32::MAX)
    }
    #[must_use]
    pub fn sample_in_sector(&self) -> u16 {
        u16::try_from(self.position % SAMPLES_PER_SECTOR).unwrap_or(0)
    }
    fn seek(&mut self, at: u64, sector: u32) {
        self.at = at;
        self.position = u64::from(sector) * SAMPLES_PER_SECTOR;
        self.phase = 0;
        self.loops = 0;
        self.transition_tick = at;
    }
    fn valid(&self, state: &State) -> bool {
        (self.hz == 0 || matches!(self.hz, 161_079_525 | 159_610_272))
            && (if self.hz == 0 {
                self.phase == 0
            } else {
                self.phase < self.hz
            })
            && (self.hz == 0
                || state.play != 1
                || self.position < u64::from(state.end_sector) * SAMPLES_PER_SECTOR)
            && (state.source == 0
                || (u64::from(state.first_sector()) * SAMPLES_PER_SECTOR
                    ..=u64::from(state.end_sector) * SAMPLES_PER_SECTOR)
                    .contains(&self.position))
    }
}
fn sample_ticks(frames: u64, phase: u64, hz: u64) -> u64 {
    u64::try_from(
        (u128::from(frames) * u128::from(hz))
            .saturating_sub(u128::from(phase))
            .div_ceil(u128::from(PCM_RATE)),
    )
    .unwrap_or(u64::MAX)
}

/// Immutable projection of imported CUE metadata; no PCM allocation is copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Track {
    /// Absolute resident-timeline sector, including C1's initial 150-sector gap.
    /// Track 1 normally starts at 150; `$1B` uses this same coordinate origin.
    pub start_sector: u32,
    pub length_sectors: u32,
    /// 0 inherit, 1 force loop, 2 force once.
    pub cue_loop: u8,
    pub cue_offset_sectors: u32,
}
pod_struct!(Track { 1 => start_sector: u32, 2 => length_sectors: u32,
    3 => cue_loop: u8 => 0..3, 4 => cue_offset_sectors: u32 });

/// Explicit MD+ profile. Never derived from ROM bytes or used for MSU-MD.
/// The enclosing machine identity binds the ROM; this binds the imported pack,
/// firmware and immutable track projection too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Supported identities: 3 (1.03), 4 (1.04).
    pub firmware: u8,
    pub build: u8,
    /// Canonical MD+ pack identity, including CUE loop directives.
    pub pack_fingerprint: [u8; 32],
    /// Digest of the immutable track projection installed before running.
    pub tracks_digest: u64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            firmware: 4,
            build: 0,
            pack_fingerprint: [0; 32],
            tracks_digest: tracks_digest(&[]),
        }
    }
}
impl Config {
    /// Bind the immutable projection before constructing the explicit board.
    /// Index zero means CUE track 1; omitted trailing entries are absent.
    #[must_use]
    pub fn with_tracks(mut self, tracks: &[Track]) -> Self {
        self.tracks_digest = tracks_digest(tracks);
        self
    }

    pub(crate) fn identity(&self, out: &mut impl Put) {
        out.put(b"MEGASD-MD+\0");
        self.firmware.put(out);
        self.build.put(out);
        self.pack_fingerprint.put(out);
        self.tracks_digest.put(out);
        // Retired model gate. Every constructible profile had it on, so the
        // byte stays to keep existing machine identities unchanged.
        true.put(out);
    }
    pub(crate) fn valid(&self) -> bool {
        matches!(self.firmware, 3 | 4)
    }
}

/// MD+ command and clocked playback state. Tags are explicit policy:
/// source 0 none / 1 track / 2 range; play 0 stopped / 1 playing / 2 paused /
/// 3 ended; loop provenance 0 command / 1 CUE. Fade is a request, not elapsed PCM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent overlay, busy, loop and diagnostic latches.
pub struct State {
    pub firmware: u8,
    pub overlay: bool,
    pub command: u16,
    pub pending: bool,
    pub completion_tick: u64,
    pub parameters: [u8; 12],
    pub response: u16,
    pub shared: [u8; 2048],
    pub source: u8,
    pub track: u8,
    pub start_sector: u32,
    pub end_sector: u32,
    pub looping: bool,
    pub loop_sector: u32,
    pub loop_from_cue: bool,
    pub play: u8,
    pub volume: u8,
    pub fade_sectors: u8,
    pub fade_start_tick: u64,
    pub fade_start_volume: u8,
    /// Sticky opcode capability bits, including unavailable firmware commands.
    pub unsupported: [u8; 32],
    pub rejected_busy: u32,
    pub invalid_requests: u32,
    /// Frozen layout marker with no meaning: once the activation flag of a
    /// retired provisional model. Always true for an installed profile.
    pub hack_active: bool,
    /// Attachment diagnostic, recomputed from live immutable metadata on load.
    /// True means the bound track projection is missing; play cannot select it.
    pub tracks_not_installed: bool,
    pub cursor: Cursor,
}
pod_struct!(State { 1 => firmware: u8, 2 => overlay: bool, 3 => command: u16,
    4 => pending: bool, 5 => completion_tick: u64, 6 => parameters: [u8; 12],
    7 => response: u16, 8 => shared: [u8; 2048], 9 => source: u8 => 0..3,
    10 => track: u8 => 0..100, 11 => start_sector: u32, 12 => end_sector: u32,
    13 => looping: bool, 14 => loop_sector: u32, 15 => loop_from_cue: bool,
    16 => play: u8 => 0..4, 17 => volume: u8, 18 => fade_sectors: u8,
    20 => unsupported: [u8; 32], 21 => rejected_busy: u32,
    22 => invalid_requests: u32, 23 => hack_active: bool, 24 => fade_start_tick: u64,
    25 => fade_start_volume: u8, 26 => tracks_not_installed: bool, 27 => cursor: Cursor; since(4) });
impl From<State> for StateV3 {
    fn from(state: State) -> Self {
        Self {
            firmware: state.firmware,
            overlay: state.overlay,
            command: state.command,
            pending: state.pending,
            completion_tick: state.completion_tick,
            parameters: state.parameters,
            response: state.response,
            shared: state.shared,
            source: state.source,
            track: state.track,
            start_sector: state.start_sector,
            end_sector: state.end_sector,
            looping: state.looping,
            loop_sector: state.loop_sector,
            loop_from_cue: state.loop_from_cue,
            play: state.play,
            volume: state.volume,
            fade_sectors: state.fade_sectors,
            fade_start_tick: state.fade_start_tick,
            fade_start_volume: state.fade_start_volume,
            unsupported: state.unsupported,
            rejected_busy: state.rejected_busy,
            invalid_requests: state.invalid_requests,
            hack_active: state.hack_active,
            tracks_not_installed: state.tracks_not_installed,
        }
    }
}

impl From<StateV3> for State {
    fn from(old: StateV3) -> Self {
        Self {
            firmware: old.firmware,
            overlay: old.overlay,
            command: old.command,
            pending: old.pending,
            completion_tick: old.completion_tick,
            parameters: old.parameters,
            response: old.response,
            shared: old.shared,
            source: old.source,
            track: old.track,
            start_sector: old.start_sector,
            end_sector: old.end_sector,
            looping: old.looping,
            loop_sector: old.loop_sector,
            loop_from_cue: old.loop_from_cue,
            play: old.play,
            volume: old.volume,
            fade_sectors: old.fade_sectors,
            fade_start_tick: old.fade_start_tick,
            fade_start_volume: old.fade_start_volume,
            unsupported: old.unsupported,
            rejected_busy: old.rejected_busy,
            invalid_requests: old.invalid_requests,
            hack_active: old.hack_active,
            tracks_not_installed: old.tracks_not_installed,
            cursor: Cursor {
                position: u64::from(old.start_sector) * SAMPLES_PER_SECTOR,
                ..Cursor::cold()
            },
        }
    }
}

impl State {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            firmware: 0,
            overlay: false,
            command: 0,
            pending: false,
            completion_tick: 0,
            parameters: [0; 12],
            response: 0,
            shared: [0; 2048],
            source: 0,
            track: 0,
            start_sector: 0,
            end_sector: 0,
            looping: false,
            loop_sector: 0,
            loop_from_cue: false,
            play: 0,
            volume: VOLUME_FULL_SCALE,
            fade_sectors: 0,
            fade_start_tick: 0,
            fade_start_volume: 0,
            unsupported: [0; 32],
            rejected_busy: 0,
            invalid_requests: 0,
            hack_active: false,
            tracks_not_installed: false,
            cursor: Cursor::cold(),
        }
    }
    pub(crate) fn reset(config: Config) -> Self {
        Self {
            firmware: config.firmware,
            hack_active: true,
            tracks_not_installed: !valid_tracks(config, &[]),
            ..Self::cold()
        }
    }
    #[must_use]
    pub fn unsupported_opcode(&self, opcode: u8) -> bool {
        self.unsupported[usize::from(opcode / 8)] & (1 << (opcode % 8)) != 0
    }
    /// First sector the selection can play. A `$1B` loop sector may precede
    /// the start sector (note 7).
    fn first_sector(&self) -> u32 {
        if self.looping {
            self.start_sector.min(self.loop_sector)
        } else {
            self.start_sector
        }
    }
    pub(crate) fn valid(&self, config: Option<Config>) -> bool {
        let Some(config) = config else {
            return *self == Self::cold();
        };
        self.firmware == config.firmware
            && self.hack_active
            && self.source <= 2
            && self.track <= 99
            && self.play <= 3
            // Only a play command leaves the stopped state, and it selects.
            && (self.play == 0 || self.source != 0)
            && self.cursor.valid(self)
            && (self.firmware >= 4 || self.fade_sectors == 0)
            && (self.source == 0
                || (self.start_sector < self.end_sector
                    && (!self.looping || self.loop_sector < self.end_sector)))
            // Older saves can hold a later edge than this model schedules.
            && (!self.pending || self.completion_tick >= COMMAND_TICKS)
    }
    /// Overlay reads: the numeric BATE ID words at `$03F7F6/$03F7F8`, the
    /// previous response at `$03F7FC`, and busy-as-`$0100` / ready-as-`$0000`
    /// at `$03F7FE`. The key/control port reads back `$CD54` while open.
    /// Shared-area reads are big-endian word pairs.
    pub(crate) fn read(&self, addr: u32) -> Option<(u16, u16)> {
        if !self.overlay {
            return None;
        }
        Some(match addr {
            0x03_f7f6 => (0x4241, 0xffff),
            0x03_f7f8 => (0x5445, 0xffff),
            0x03_f7fa => (0xcd54, 0xffff),
            0x03_f7fc => (self.response, 0xffff),
            0x03_f7fe => (if self.pending { 0x0100 } else { 0 }, 0xffff),
            0x03_f800..=0x03_fffe => {
                let i = (addr - 0x03_f800) as usize;
                (
                    u16::from_be_bytes([self.shared[i], self.shared[i + 1]]),
                    0xffff,
                )
            }
            _ => return None,
        })
    }
    /// Overlay writes. A word write of `$CD54` to `$03F7FA` opens the
    /// overlay and any other word closes it; byte writes there change
    /// nothing. Commands are word writes to `$03F7FE` only, ignored and
    /// counted while busy (note 3 of the module header).
    pub(crate) fn write(&mut self, beat: Beat, tick: u64) -> bool {
        if beat.addr == 0x03_f7fa {
            if beat.word() {
                self.overlay = beat.data == 0xcd54;
            }
            return true;
        }
        if !self.overlay || !(0x03_f7f6..=0x03_fffe).contains(&beat.addr) {
            return false;
        }
        if beat.addr >= 0x03_f800 {
            let i = (beat.addr - 0x03_f800) as usize;
            if beat.high() {
                self.shared[i] = beat.high_byte();
            }
            if beat.low() {
                self.shared[i + 1] = beat.low_byte();
            }
        } else if beat.addr == 0x03_f7fe && beat.word() {
            if self.pending {
                self.rejected_busy = self.rejected_busy.saturating_add(1);
            } else {
                self.command = beat.data;
                self.parameters.copy_from_slice(&self.shared[..12]);
                self.pending = true;
                self.completion_tick = tick.saturating_add(COMMAND_TICKS);
            }
        }
        true
    }
    /// Complete a pending command at its edge (note 3). Firmware < 1.04
    /// treats `$16/$1A/$1B` as undefined. Every unimplemented or undefined
    /// opcode sets a sticky unsupported bit; the file commands `$1C–$21`
    /// also answer 0. A play command that selects no track preserves
    /// playback intent and increments `invalid_requests`.
    pub(crate) fn advance(&mut self, config: Config, tracks: &[Track], tick: u64) {
        if !self.pending || tick < self.completion_tick {
            self.advance_pcm(tick);
            return;
        }
        self.advance_pcm(self.completion_tick);
        self.pending = false;
        let [op, param] = self.command.to_be_bytes();
        if config.firmware < 4 && matches!(op, 0x16 | 0x1a | 0x1b) {
            self.unsupported[usize::from(op / 8)] |= 1 << (op % 8);
            self.advance_pcm(tick);
            return;
        }
        match op {
            0x10 => {
                self.shared[..16].copy_from_slice(&[
                    b'M',
                    b'E',
                    b'G',
                    b'A',
                    b'S',
                    b'D',
                    1,
                    config.firmware,
                    config.build,
                    0,
                    255,
                    255,
                    0,
                    0,
                    0,
                    0,
                ]);
            }
            0x11 | 0x12 | 0x1a => self.select_track(config, tracks, op, param),
            // Notes 3 and 4: pause and resume act only from the opposite state.
            0x13 if self.play == 1 => {
                self.fade_sectors = if config.firmware >= 4 { param } else { 0 };
                self.fade_start_tick = self.completion_tick;
                self.fade_start_volume = self.volume;
                if self.fade_sectors == 0 {
                    self.play = 2;
                    self.cursor.transition_tick = self.completion_tick;
                }
            }
            0x14 if self.play == 2 => {
                self.play = 1;
                // An older save can hold a fade requested while paused.
                self.fade_sectors = 0;
                self.cursor.transition_tick = self.completion_tick;
            }
            0x13 | 0x14 => {}
            0x15 => {
                self.volume = param;
                // Rescale a running envelope without moving its edges.
                if self.play == 1 && self.fade_sectors != 0 {
                    self.fade_start_volume = param;
                }
            }
            0x16 => self.response = u16::from(self.play == 1),
            0x1b => self.select_range(config, tracks, param),
            _ => {
                self.unsupported[usize::from(op / 8)] |= 1 << (op % 8);
                // Note 3: a file command must not leave a stale playing=1
                // response as apparent open/read success.
                if (0x1c..=0x21).contains(&op) {
                    self.response = 0;
                }
            }
        }
        self.advance_pcm(tick);
    }
    /// Advance the exact rational cursor; no audio/output buffer is involved.
    pub(crate) fn advance_pcm(&mut self, to: u64) {
        if self.cursor.hz == 0 || to < self.cursor.at {
            return;
        }
        let until = self.fade_end().map_or(to, |edge| edge.min(to));
        if self.play == 1 {
            let phase = self.cursor.phase;
            let total = u128::from(until.saturating_sub(self.cursor.at)) * u128::from(PCM_RATE)
                + u128::from(phase);
            let frames = u64::try_from(total / u128::from(self.cursor.hz)).unwrap_or(u64::MAX);
            self.cursor.phase = u64::try_from(total % u128::from(self.cursor.hz)).unwrap();
            let end = u64::from(self.end_sector) * SAMPLES_PER_SECTOR;
            let remaining = end.saturating_sub(self.cursor.position);
            if frames >= remaining && remaining != 0 {
                let first_edge =
                    self.cursor
                        .at
                        .saturating_add(sample_ticks(remaining, phase, self.cursor.hz));
                if self.looping {
                    let restart = u64::from(self.loop_sector) * SAMPLES_PER_SECTOR;
                    let length = end - restart;
                    let excess = frames - remaining;
                    let loops = 1 + excess / length;
                    self.cursor.transition_tick = self.cursor.at.saturating_add(sample_ticks(
                        remaining + (loops - 1) * length,
                        phase,
                        self.cursor.hz,
                    ));
                    self.cursor.loops = self.cursor.loops.saturating_add(loops);
                    self.cursor.position = restart + excess % length;
                } else {
                    self.cursor.position = end;
                    self.cursor.phase = 0;
                    self.cursor.transition_tick = first_edge;
                    self.play = 3;
                    self.fade_sectors = 0;
                }
            } else {
                self.cursor.position = self.cursor.position.saturating_add(frames);
            }
        }
        self.cursor.at = to;
        if self.play == 1 && self.fade_end().is_some_and(|edge| edge <= to) {
            self.cursor.transition_tick = self.fade_end().unwrap();
            self.play = 2;
            self.fade_sectors = 0;
        }
    }
    fn fade_end(&self) -> Option<u64> {
        (self.cursor.hz != 0 && self.fade_sectors != 0 && self.play == 1).then(|| {
            self.fade_start_tick.saturating_add(
                (u64::from(self.fade_sectors) * self.cursor.hz).div_ceil(SECTORS_PER_SECOND),
            )
        })
    }
    pub(crate) fn pcm_deadline(&self) -> u64 {
        if self.cursor.hz == 0 || self.play != 1 {
            return u64::MAX;
        }
        let frames =
            (u64::from(self.end_sector) * SAMPLES_PER_SECTOR).saturating_sub(self.cursor.position);
        self.cursor
            .at
            .saturating_add(sample_ticks(frames, self.cursor.phase, self.cursor.hz))
            .min(self.fade_end().unwrap_or(u64::MAX))
    }
    /// Linear amplitude and fade envelope (note 4); division truncates toward zero.
    #[must_use]
    pub fn pcm_level(&self, frame: [i16; 2]) -> [i32; 2] {
        if self.play != 1 || self.cursor.hz == 0 {
            return [0; 2];
        }
        let (gain, numerator, denominator) = self.fade_end().map_or((self.volume, 1, 1), |_end| {
            (
                self.fade_start_volume,
                (u64::from(self.fade_sectors) * self.cursor.hz).saturating_sub(
                    self.cursor
                        .at
                        .saturating_sub(self.fade_start_tick)
                        .saturating_mul(SECTORS_PER_SECOND),
                ),
                u64::from(self.fade_sectors) * self.cursor.hz,
            )
        });
        frame.map(|v| {
            i32::try_from(
                i128::from(v) * i128::from(gain) * i128::from(numerator)
                    / (i128::from(VOLUME_FULL_SCALE) * i128::from(denominator)),
            )
            .unwrap_or(0) // The bounded gain cannot exceed the signed-16 source.
        })
    }

    fn field(&self, offset: usize) -> u32 {
        u32::from_be_bytes(
            self.parameters[offset..offset + 4]
                .try_into()
                .expect("fixed parameter field"),
        )
    }
    fn select_track(&mut self, config: Config, tracks: &[Track], op: u8, param: u8) {
        let Some(track) = param
            .checked_sub(1)
            .and_then(|i| tracks.get(usize::from(i)))
            .filter(|t| t.length_sectors != 0)
        else {
            self.invalid_requests = self.invalid_requests.saturating_add(1);
            return;
        };
        let mut looping = op != 0x11;
        let mut offset = if op == 0x1a { self.field(0) } else { 0 };
        let from_cue = config.firmware >= 4 && track.cue_loop != 0;
        if from_cue {
            looping = track.cue_loop == 1;
            offset = if looping { track.cue_offset_sectors } else { 0 };
        }
        if offset >= track.length_sectors {
            offset = 0; // Note 7: loop from the track start.
        }
        self.cursor.seek(self.completion_tick, track.start_sector);
        self.source = 1;
        self.track = param;
        self.start_sector = track.start_sector;
        self.end_sector = track.start_sector + track.length_sectors;
        self.looping = looping;
        self.loop_sector = track.start_sector + offset;
        self.loop_from_cue = from_cue;
        self.play = 1;
        self.fade_sectors = 0;
    }
    /// `$1B` sector range, corrected against the track list (note 7).
    fn select_range(&mut self, config: Config, tracks: &[Track], param: u8) {
        let (start, end, restart) = (self.field(0), self.field(4), self.field(8));
        // Installed extents are checked, so a track end cannot overflow.
        let track_end = |t: &Track| t.start_sector + t.length_sectors;
        let present = || tracks.iter().filter(|t| t.length_sectors != 0);
        let (Some(track), Some(last_end)) = (
            present().find(|t| track_end(t) > start),
            present().map(track_end).max(),
        ) else {
            self.invalid_requests = self.invalid_requests.saturating_add(1);
            return;
        };
        let start = start.max(track.start_sector);
        let end = if end <= start {
            track_end(track)
        } else {
            end.min(last_end)
        };
        let from_cue = config.firmware >= 4 && track.cue_loop != 0;
        let (looping, restart) = match track.cue_loop {
            1 if from_cue => (true, track.start_sector + track.cue_offset_sectors),
            _ if from_cue => (false, track.start_sector),
            _ => (param & 1 != 0, restart),
        };
        self.cursor.seek(self.completion_tick, start);
        self.source = 2;
        self.track = 0;
        self.start_sector = start;
        self.end_sector = end;
        self.looping = looping;
        self.loop_sector = if (track.start_sector..end).contains(&restart) {
            restart
        } else {
            track.start_sector
        };
        self.loop_from_cue = from_cue;
        self.play = 1;
        self.fade_sectors = 0;
    }
}

/// Canonical metadata identity. Trailing absent tracks have no effect.
fn tracks_digest(tracks: &[Track]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(b"MD+ tracks v1");
    for i in 0..99 {
        tracks.get(i).copied().unwrap_or_default().put(&mut hash);
    }
    hash.finish()
}
pub(crate) fn valid_tracks(config: Config, tracks: &[Track]) -> bool {
    tracks.len() <= 99
        && config.tracks_digest == tracks_digest(tracks)
        && tracks.iter().all(|t| {
            t.cue_loop <= 2
                && t.start_sector.checked_add(t.length_sectors).is_some()
                && (t.cue_loop != 1 || t.cue_offset_sectors < t.length_sectors)
        })
}

#[cfg(test)]
mod tests {
    use super::{Config, Cursor, State, Track};
    use crate::{Board, CartScalars, Cartridge, Format, Image};
    use alloc::vec::Vec;
    use top_bus::{CycleKind, CycleReq, Device, Size};
    use top_state::{Pod, Put, Stateful};
    use top_time::Time;

    struct Bytes(Vec<u8>);
    impl Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }
    const COMMAND: u32 = 0x03_f7fe;
    const TRACKS: [Track; 1] = [Track {
        start_sector: 150,
        length_sectors: 100,
        cue_loop: 0,
        cue_offset_sectors: 0,
    }];
    fn open_cart() -> Cartridge {
        let mut cart = Cartridge::new(
            Image::load(&[], Format::Raw).unwrap(),
            Board {
                megasd: Some(Config::default().with_tracks(&TRACKS)),
                ..Board::linear(160_000)
            },
            *b"test",
        )
        .unwrap();
        cart.install_megasd_tracks(&TRACKS).unwrap();
        write(&mut cart, 0x03_f7fa, 0xcd54, 0);
        cart
    }
    fn request(addr: u32, kind: CycleKind, data: u16) -> CycleReq {
        CycleReq {
            addr,
            kind,
            size: Size::Word,
            data: data.into(),
            ..CycleReq::default()
        }
    }
    fn write(cart: &mut Cartridge, addr: u32, data: u16, tick: u64) {
        cart.apply(&request(addr, CycleKind::Write, data), Time::md(tick));
    }
    fn command_port(cart: &Cartridge) -> u16 {
        cart.read_driven(&request(COMMAND, CycleKind::Read, 0), Time::md(0))
            .data
    }
    /// Encode and decode altered scalars, then load them into a fresh machine.
    fn restore(cart: &Cartridge, alter: impl FnOnce(&mut State)) -> Cartridge {
        let mut saved = CartScalars::power_on();
        cart.save_scalars(&mut saved);
        alter(&mut saved.megasd);
        let mut bytes = Bytes(Vec::new());
        saved.put_file(&mut bytes);
        let mut decoded = CartScalars::power_on();
        decoded.get_file(&mut bytes.0.as_slice()).unwrap();
        let mut restored = open_cart();
        Cartridge::validate(&decoded, restored.config()).unwrap();
        restored.load_scalars(&decoded);
        restored
    }

    #[test]
    fn firmware_103_rejects_nonzero_fade_in_saved_state() {
        let config = Config {
            firmware: 3,
            ..Config::default()
        };
        let mut state = State::reset(config);
        assert!(state.valid(Some(config)));
        state.fade_sectors = 1;
        assert!(!state.valid(Some(config)));
    }

    #[test]
    fn retired_model_gate_keeps_its_identity_byte_and_layout_marker() {
        let config = Config::default();
        let mut bytes = Bytes(Vec::new());
        config.identity(&mut bytes);
        assert_eq!(bytes.0.len(), 11 + 2 + 32 + 8 + 1);
        assert_eq!(bytes.0.last(), Some(&1));
        let mut state = State::reset(config);
        assert!(state.hack_active);
        state.hack_active = false;
        assert!(!state.valid(Some(config)));
    }

    #[test]
    fn legacy_pending_edge_stays_busy_until_its_saved_tick() {
        let mut cart = open_cart();
        write(&mut cart, COMMAND, 0x1201, 100);
        // Older versions saved a completion edge 1,152 ticks after the write.
        let mut restored = restore(&cart, |state| state.completion_tick = 1252);
        assert_eq!(restored.next_output_change(), Time::md(1252));
        restored.advance_to(Time::md(1251));
        assert_eq!(command_port(&restored), 0x0100);
        write(&mut restored, COMMAND, 0x1300, 1251);
        let state = restored.megasd_state().unwrap();
        assert_eq!((state.play, state.rejected_busy), (0, 1));
        assert_eq!(state.completion_tick, 1252);
        restored.advance_to(Time::md(1252));
        assert_eq!(command_port(&restored), 0);
        let state = restored.megasd_state().unwrap();
        assert_eq!((state.play, state.looping, state.pending), (1, true, false));
        assert_eq!(state.cursor.transition_tick, 1252);
    }

    #[test]
    fn resume_drops_a_fade_an_older_save_holds_while_paused() {
        let mut cart = open_cart();
        for (word, tick) in [(0x1201, 100), (0x1300, 200)] {
            write(&mut cart, COMMAND, word, tick);
            cart.advance_to(Time::md(tick + 1));
        }
        let mut restored = restore(&cart, |state| state.fade_sectors = 150);
        write(&mut restored, COMMAND, 0x1400, 300);
        restored.advance_to(Time::md(301));
        let state = restored.megasd_state().unwrap();
        assert_eq!((state.play, state.fade_sectors), (1, 0));
    }

    #[test]
    fn saved_cursor_may_precede_the_start_only_down_to_an_earlier_loop_sector() {
        let config = Config::default();
        let state = |position: u64, looping| State {
            source: 2,
            start_sector: 160,
            end_sector: 170,
            looping,
            loop_sector: 150,
            play: 1,
            cursor: Cursor {
                position,
                ..Cursor::cold()
            },
            ..State::reset(config)
        };
        assert!(state(150 * 588, true).valid(Some(config)));
        assert!(!state(150 * 588 - 1, true).valid(Some(config)));
        assert!(!state(160 * 588 - 1, false).valid(Some(config)));
        assert!(state(160 * 588, false).valid(Some(config)));
        let mut late_loop = state(160 * 588, true);
        late_loop.loop_sector = 170;
        assert!(!late_loop.valid(Some(config)));
    }
}
