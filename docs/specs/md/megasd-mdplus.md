<!-- SPDX-License-Identifier: MPL-2.0 -->
# MegaSD MD+ cartridge audio interface

Research date: 2026-12-09. Status: researched contract, **not an implementation**.
Owner decision (2026-12-09): MD+ is a separate cartridge-device profile targeting
Terraonion MegaSD hardware. MSU-MD retains the physical Mega CD contract.
This document does not redefine either existing MegaSD mapper profile.

## Evidence boundary and sources

No emulator MD+/MegaSD source or FPGA implementation was read. Hack driver
source was read as the software under test; no source is reproduced here.
`official` below means authoritative for Terraonion's own device, consistent
with [board profiles](../../../crates/top-cart/src/board.rs). Driver observations are
`single-source`, not measurements of hardware. Page numbers count PDF pages,
including the cover. Every table row inherits the citation and confidence
explicitly stated in its evidence column or table introduction.

| Key | Source and locator | Authority |
|---|---|---|
| D | Terraonion, *MEGA SD DEV MANUAL REV.2*, 9 pages, PDF created 2020-01-08. [Original URL](https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf) (404 during this research); [archived locator](https://web.archive.org/web/20230314184450/https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf); [vendor-authored PDF attached by ArcadeTV](https://github.com/ekeeke/Genesis-Plus-GX/files/11311641/MegaSD_DEV_Manual.pdf), actually inspected; SHA-1 `232584e40d586cfc4485cd95726a4f42ac3bf947` | `official`; same document as cartridge spec K10 |
| U | Terraonion, *MegaSD Instruction Manual*, June 2019, [official hosted PDF](https://shop.terraonion.com/media/public/shop/products/manuals/MegaSD_user_manual.pdf), two large foldout PDF pages; SHA-1 `de3476366189e90e5c77a95310ed1a98ab7f1f4f` | `official`; sections named below |
| S | Infinest, [Shinobi III patch.asm](https://github.com/Infinest/Shinobi-III-MD-Plus/blob/4021edbeb62ec2297a14a2060d8571b7fbc478d9/patch.asm), `CDDA_STOP_LOGIC`, `CDDA_FADE_OUT_LOGIC`, `LOOP_LIST`, `WRITE_MD_PLUS_FUNCTION` | `single-source`, driver behavior |
| C | Infinest, [Comix Zone patch.asm](https://github.com/Infinest/Comix-Zone-MD-Plus/blob/9ef0d369d1935f854491ff5fa515e2442f581e83/patch.asm), lines 32–105 | `single-source`, driver behavior |
| T | Infinest, [Twinkle Tale patch.asm](https://github.com/Infinest/Twinkle-Tale-MD-Plus/blob/4c2436e02cced32618fc081e0a684af62b72de48/patch.asm), reset detour and command writer | `single-source`, driver behavior |
| A | ArcadeTV, [2023-04-24 MD+ WAV experiment](https://github.com/ekeeke/Genesis-Plus-GX/issues/503), opening post and ArcadeTV's replies only | `single-source`; author explicitly lacked MegaSD hardware, so **not** a hardware result |
| O | Owner corpus inspection, 2026-12-09, method and SHA-1 identities in §6 | Metadata observation only; no hardware authority |

D was read in full; register and version pages were also rendered and visually
checked. U was read by its named sections. Only the vendor PDF attachment was
fetched from the emulator repository; no linked emulator implementation was
opened. ArcadeTV's `msuplus-tracker` API lookup returned 404; the accessible
ArcadeTV repositories named `msu-md-sonic` and `msu-md-sonic2` are MSU-MD,
so were not substituted as MD+ driver evidence.

## 1. Detection, enable and version handshake

The default-disabled overlay occupies `$03F7F6–$03FFFF`; accesses otherwise
reach ordinary game ROM. Enable it with **one word write** of `$CD54` to
`$03F7FA`; two byte writes do not enable it. Any other value written to that
port closes it and restores ROM visibility. (D p. 2, `official`.)

| Address | Open-overlay function | Evidence / confidence |
|---|---|---|
| `$03F7F6` | ID word `$4241` (ASCII `BA`) | D p. 2, `official` |
| `$03F7F8` | ID word `$5445` (ASCII `TE`) | D p. 2, `official` |
| `$03F7FA` | Overlay key/control | D p. 2, `official` |
| `$03F7FC` | Response to previous command, where defined | D p. 2, `official` |
| `$03F7FE` | Command write / command-completion read | D pp. 2, 6, `official` |
| `$03F800–$03FFFF` | 2,048-byte shared parameter/result area | D p. 2, `official` |

The numeric ID words spell **BATE**. D's prose says “RATE”, contradicting its
own numeric values; retain the numeric values and flag this typo. Do not copy
another flashcart's identification into the MegaSD profile. (D p. 2,
`official` for numeric words; ASCII interpretation is arithmetic.)

A probe can enable the overlay, compare these ID words, issue `$1000`, wait
for command completion, then inspect the version block below and close the
overlay. This is a proposed test/probe sequence derived from the documented
ports, not proof that every MD+ hack performs it. (D pp. 2–3, 6, `official`
for the constituent operations.)

| Version data after command `$10` | Meaning | Evidence / confidence |
|---|---|---|
| `$03F800–$03F805` | ASCII `MEGASD` | D p. 2, `official` |
| `$03F806`, `$03F807`, `$03F808` | Version high byte, low byte, build byte; displayed `hh.ll Rrr` | D p. 3, `official` |
| `$03F809–$03F80B` | `$00,$FF,$FF` | D p. 3, `official` |
| Starting `$03F80C` | 32-bit serial number; printed end address is the malformed `3F800Fh` | D p. 3, `official` for start/width; byte order and typo resolution unverified, U-0531 |

**Absence and FM fallback are software policy, not a hardware handshake.**
The inspected Comix Zone driver has no ID/version probe; its music detour
sends a track command and returns instead of invoking the original music
routine, while non-music commands retain the original routine. Its writer
opens, sends and closes without polling. Therefore a universal “no MegaSD →
FM fallback” claim is unsupported and must not become an emulator behavior.
(C lines 63–105, `single-source`.) Shinobi III likewise uses open/send/close
and replaces the original music request with a stop request after selecting
CDDA; its source does not establish a hardware-detection fallback. (S,
`single-source`.) T's optional probe at `$A130D4` is explicitly for Mega
EverDrive PRO volume adjustment, not MegaSD detection. (T reset detour,
`single-source`.) Which owner hacks actually provide FM fallback remains
[U-0531](../../unknowns/U-0531-mdplus-identification-reset-errors.md).

## 2. Commands, responses and timing

Commands require word writes. The high byte is the opcode and the low byte
is its parameter, i.e. `(opcode << 8) | parameter`. Response data is at
`$03F7FC` unless a shared-area output is specified. (D p. 2, `official`.)

### 2.1 Audio commands

| Opcode | Parameter / effect | Response | Evidence / confidence |
|---|---|---|---|
| `$10` | Unused; retrieve version and serial block (§1) | Port unused; shared data filled | D pp. 2–3, `official` |
| `$11` | Track `$01–$63` (1–99); play once, stop at end | Unused | D p. 3, `official` |
| `$12` | Track `$01–$63`; play with loop | Unused | D p. 3, `official` |
| `$13` | Pause CDDA/WAV. Through firmware 1.03 parameter unused; since 1.04 fade out for parameter audio sectors, at 75 sectors/second | Unused | D p. 3, `official` |
| `$14` | Unused; resume CDDA/WAV | Unused | D p. 3, `official` |
| `$15` | Set CDDA/WAV volume `$00–$FF` | Unused | D p. 3, `official` |
| `$16` | Unused; get playback status (since 1.04) | `0` not playing; `1` playing | D p. 3, `official` |
| `$1A` | Track `$01–$63`; loop using offset at `$03F800–$03F803`, in sectors from track start (since 1.04) | Unused | D p. 4, `official` |
| `$1B` | `0` once / `1` loop; shared 32-bit start sector at `+$000`, end at `+$004`, loop sector at `+$008`, relative to `$03F800`. At end, stop or restart at loop sector (since 1.04) | Unused | D p. 4, `official` |
| `$1F` | `0` once / `1` loop WAV; shared loop offset in samples at `+$000`; NUL-terminated path at `+$004`, max 1,023 characters plus terminator. Zero offset loops whole file | `0` open/format error; `1` opened and playback started | D p. 5, `official` |

There is **no separate stop opcode or track-select latch** documented: track
selection is the parameter of a play command. Drivers use `$1300` as stop
(and as pause in Comix Zone), `$1400` as resume, and Shinobi III uses `$1396`
for a 150-sector fade. Those are driver conventions; do not infer that pause
resets the playback cursor. (D pp. 3–5, `official` for command inventory;
C lines 32–57 and S stop/fade routines, `single-source`.) 150/75 = 2 seconds;
the 8-bit parameter allows at most 255/75 = 3.4 seconds in that encoding.
(D p. 3, `official` units; bounds are arithmetic.)

D does not define volume gain law, initial volume, fade curve, post-fade
cursor/gain restoration, repeated-play restart semantics, invalid tracks or
missing media responses for `$11/$12`. See U-0531 and U-0532 (`unknown`,
absence in D pp. 2–7). Do not invent a fade-in command.

### 2.2 Ready is different from playing

After command submission the ARM is busy; software must send no further
command until it completes. Read `$03F7FE`: **high byte zero** means command
processing finished; nonzero means still processing. D does not prescribe a
`$FFFF` busy value or a particular low-byte value. The overlay may be closed
while a command runs, then reopened to poll it. (D p. 6, `official`.)

Command completion is not track completion: use `$16` for the documented
playing/not-playing response. Busy duration in 68000 cycles, time to first
sample, command-to-audio ordering, result visibility during busy, writes while
busy, and whether a fade command remains busy through its duration are not
specified. No cycle count or instantaneous-completion assumption is licensed
by this spec. (D pp. 3, 6, `official` for separate interfaces; remaining
questions `unknown`, [U-0532](../../unknowns/U-0532-mdplus-audio-timing-mix.md).)

### 2.3 Data and file commands: capability boundary

These are part of the vendor interface, even though no use of them was found
in the inspected C/S/T music command paths. Do not silently advertise them as
implemented in a future audio-only milestone. (D pp. 3–6, `official`; C/S/T,
`single-source` for the inspected driver paths.)

| Opcode | Contract summary | Evidence / confidence |
|---|---|---|
| `$17` | Request data-sector read; 32-bit LBA at `$03F800`, includes pregap (usual initial sector 150) | D p. 3, `official` |
| `$18` | Copy last-read 2,048-byte sector into `$03F800–$03FFFF` | D p. 4, `official` |
| `$19` | Request next CD sector | D p. 4, `official` |
| `$1C` | Open file; NUL-terminated path at `$03F800`, max 1,023 chars plus terminator; response `0` error / `1` success | D p. 4, `official`, since 1.04 |
| `$1D` | Read current file: 32-bit offset at `+$000` (`$FFFFFFFF` continues), count at `+$004`, destination at `+$008`; response `0` error / `1` success. ROM DMA uses physical offsets `$000000–$7FFFFF`; execute and wait in RAM, interrupts off, no ROM access/ROM VDP DMA during transfer | D pp. 4–5, `official`, since 1.04 |
| `$1E` | Directory read: destination at `+$000`, path at `+$004`; response `0` error / `1` success. Output count at destination `+0–1`, then up to 1,000 64-byte records: 63 bytes name/terminator, flags byte (`0` file, `1` directory, `$FF` parent) | D p. 5, `official` |
| `$20` | Read 2,048-byte file block into internal sector buffer; offset at `$03F800`; `$18` transfers it to shared area | D p. 6, `official` |
| `$21` | Read next file block into sector buffer; transfer with `$18` | D p. 6, `official` |

For file commands, `/` separates path components; `./` makes paths relative
to the loaded ROM directory, otherwise they start at SD root. `$1F` requires
44,100 Hz, 16-bit stereo WAV and uses the ordinary CDDA pause/resume commands.
(D pp. 4–5, `official`.) D's `$1D` prose prints `3F807h–3F80Bh` as a physical
ROM-offset byte range despite the preceding destination field; do not guess
that apparent typo's lane semantics. D also documents `$03F808 = $00` as
"Transfer to ROM", which implies a destination-type selector whose other
values D never defines; treat every other value as undefined (U-0531). Multi-byte field endianness, short reads
and bus ownership timing also need confirmation (U-0531, `unknown`).

## 3. Audio source, track lookup and soundpack layout

The original launcher contract is a directory containing **one `.MD` ROM**,
a `.CUE` and one or more `.BIN` files; the ROM basename does not matter.
The folder appears as MD+. This is a device-launcher convention, not a
same-basename ROM/CUE requirement. (U, “Running CD enhanced Mega Drive/Genesis
games”, `official`.) D p. 7 also demonstrates CUE `FILE … WAVE` entries, so
MD+ audio need not be a monolithic BIN. (D p. 7, `official`.)

Track play commands select **CUE track numbers 1–99**; D's examples associate
arbitrarily named WAV files with `TRACK 01 AUDIO`, `TRACK 02 AUDIO`, etc.
There is no documented `rom-1.wav`, zero-padding or fixed numeric filename
lookup rule for these commands. The CUE provides the association; `$1F`
instead takes an explicit path. (D pp. 3–5, 7, `official` for numbered tracks
and examples; no extra filename rule found.)

MegaSD runs CUE+BIN disc images (whether per-track BIN sets are accepted is
not pinned in U; treat it as unconfirmed) and requires uncompressed
CDDA/WAV; U explicitly excludes compressed audio (“MP3, FLAC, etc”). OGG
support is not documented and is outside this uncompressed contract. Do not
advertise MP3/OGG as MegaSD hardware formats; host transcoding, if separately
chosen, would be a content-import feature. (U, “Running CD games”, `official`;
D p. 5, `official` for explicit WAV restrictions.)

Since firmware 1.04, these per-track CUE comments **override the code's loop
mode and offset**. They follow the applicable `TRACK` declaration. (D pp. 6–7,
`official` for every row.)

| CUE comment | Effect | Evidence / confidence |
|---|---|---|
| `REM LOOP` | Force looping | D p. 7, `official` |
| `REM LOOP n` | Force looping; restart `n` sectors from track start | D p. 7, `official` |
| `REM NOLOOP` | Force no loop | D p. 7, `official` |

Do not convert sample-offset `$1F` loop fields into sector offsets without
preserving their units. Conflicting repeated comments, parsing case/spacing,
invalid offsets, INDEX/pregap interactions and whether comments override
sector-range `$1B` playback are unspecified (D pp. 4–7; `unknown`, U-0532).

A soundpack can therefore pair a CUE with audio files, leaving the ROM/patch
separate; the owner sample also demonstrates a ZIP bundling the prepatched
ROM, CUE and WAVs (§6, O, metadata observation). CUE filenames are lookup
metadata, not a firmware identity test.

## 4. Mixing with FM and PSG

MegaSD adds cartridge audio while the hack controls the game's native sound
requests. Comix Zone preserves non-music requests and substitutes MD+ music;
Shinobi III preserves the horse-galloping effect while translating other
music requests. That supports the software need to keep native effects during
CDDA music; it does not measure relative FM/PSG gain. (C lines 63–99; S
command-handler detour, `single-source`.)

The user manual's CDDA volume option defaults to **80%**, with RF5C164 PCM
also defaulting to 80%; it says these mimic real Mega CD levels and higher
settings may distort. This menu option must not be equated to an inferred
`$15` register reset value. (U, options “CDDA audio volume” and “RF5c164 PCM
audio volume”, `official`.) `$15` affects CDDA/WAV, with no documented command
controlling console FM/PSG. (D p. 3, `official`.)

44.1 kHz/16-bit/stereo is explicitly specified for direct WAV playback (D
p. 5, `official`). The permitted references do not provide MegaSD DAC rate,
filtering, gain in dB relative to FM/PSG, clipping arithmetic, output delay,
seek latency, gapless-loop sample boundaries or PAL/NTSC timing effects.
These are [U-0532](../../unknowns/U-0532-mdplus-audio-timing-mix.md), `unknown`.
ArcadeTV's WAV/SFX experiment is not proof of simultaneous independent WAV
and CDDA streams: he explicitly had no MegaSD to test it (A, `single-source`).

## 5. Other MegaSD features and profile separation

The basic CD-enhancement mode does **not** expose extra Mega CD hardware.
D separately describes `SEGA MEGASD` Mode 1 and the `SEGA SSF2` enhanced
mapper. The Mode 1 overlay is available but the vendor discourages using it
because it interferes with normal CD processing. (D pp. 2, 7–8, `official`.)
Use [board profiles](../../../crates/top-cart/src/board.rs)
and [cartridge spec](../../../crates/top-cart/src/lib.rs) for the existing mapper contracts; no
third-party emulator observations from those documents are imported here.

The enhanced SSF2 profile can expose 16 KiB odd-byte NV-SRAM as special bank
`$80`, or the Mega CD PCM chip as bank `$81` in `$380000–$3FFFFF`, with writes
gated by W in `$A130F0`. PCM registers are odd bytes `$380001–$381FFF` and
wave memory odd bytes `$382001–$383FFF`. D directs `$1D` users to this mapper
for physical ROM data beyond `$400000`. (D pp. 5, 8–9, `official`.) These
capabilities do not establish that ordinary music hacks require them.

No SRAM/mapper-overlay use was found in the inspected C/S/T music paths;
T's optional other-cart volume probe is the exception already distinguished
in §1. A's author expressed interest in replacing effects but reported no
hardware validation. This is a bounded source survey, not a census of every
hack. (C/S/T/A, `single-source`.) Per-title extra-feature requirements remain
[U-0533](../../unknowns/U-0533-mdplus-corpus-coverage.md).

## 6. Verified media identities

The inspected archives are identified by their hashes below.

| Inspected archive | ZIP bytes | ZIP SHA-1 | Member findings |
|---|---:|---|---|
| Columns, ArcadeTV v20230330 (the smaller of the two Columns entries) | 90,302 | `a41b9a30ff04a2a911dbfe7eb642304e3ddb7b00` | One 262,144-byte `.md` prepatched ROM; no IPS, CUE or audio |
| NewZealand Story, Infinest v1.0 / Fabio color v1.0 (non-Extended entry) | 22,066,477 | `9d06e1c80281b520240e1cda0c925034fe404a40` | One 524,288-byte `.md` prepatched ROM, one CUE, 16 `.wav` files; no IPS |

Content identities for later local acceptance (SHA-1 only; no bytes):

| Member | SHA-1 |
|---|---|
| Columns ROM | `88a9e81128957bfb410ba8445cb82f327e6443c3` |
| NewZealand Story ROM | `0ed8cfffd4f315d76e7fdc17a663fe6171d072b8` |
| NewZealand Story CUE | `b33e88a0a033d76334edf207b1c6ef1f66323260` |
| NewZealand Story Track 01.wav | `e5d2f8ffccbee09d437adadcec8b3ae20260dfbe` |
| NewZealand Story Track 02.wav | `d757ffccaafbad34353964e0b96c563154ec5ee4` |
| NewZealand Story Track 03.wav | `73a6c2c3f88a4b1bc9e5e87c098c9dcb9d9d3270` |
| NewZealand Story Track 04.wav | `45c5bcf277e33805130bb476cb1706a78a89bf4c` |
| NewZealand Story Track 05.wav | `fd60069fae9e0f315bf2f9a0ac6bf1f5d9f30468` |
| NewZealand Story Track 06.wav | `e7972261518c2f285aac23358b5dc1b49db66921` |
| NewZealand Story Track 07.wav | `6a3afaaf9082dd899ae918e4bfd88dfcde385191` |
| NewZealand Story Track 08.wav | `6eaccaa095fb615a474557fa01d69f95a2d324bd` |
| NewZealand Story Track 09.wav | `25ae2c35e18c095e8934c261ecae2996e70ac09c` |
| NewZealand Story Track 10.wav | `2463df09be530d8b27440e22f193cd125feb10bf` |
| NewZealand Story Track 11.wav | `7fc1af35ea79d21b2029322a704b16e91d7a0efd` |
| NewZealand Story Track 12.wav | `e8137662370193d1d5af21402d596924c52d61e1` |
| NewZealand Story Track 13.wav | `0d5601f7c87e56c4118c87dd2fb1ebb53176469e` |
| NewZealand Story Track 14.wav | `60c3848baa21ce79a87bec35f9a5d10ed0303d5e` |
| NewZealand Story Track 15.wav | `87853e60411d808eb6970f32e4df0afb229bd768` |
| NewZealand Story Track 16.wav | `30dc7dae0dad463e13fd7abaa7aba049f42d21c4` |

The inspected media included prepatched ROMs and a CUE/WAV soundpack. Neither sample contained an IPS patch. WAV encoding and compatibility with other formats remain open. See U-0533.

## 7. Implementation outline for a later plan (project proposals)

This section is an architectural proposal, **not additional hardware evidence**.
No code changes or timing defaults are authorized by this research document.

1. **`top-cart`:** add a distinct explicit MegaSD MD+ device/profile with ROM
   passthrough, overlay latch, documented ID/version response, command/result
   registers and 2 KiB shared data. Keep board mapping and saves composable.
   Do not select this profile merely because a ROM contains the key bytes or
   because the user loads a patched game. Record profile and firmware identity
   in launch metadata. Never route MSU-MD through this device.
2. **`top-content`:** parse the selected CUE, its track associations and MD+
   loop directives; validate ranges and units; decode supported input formats
   before emulation into canonical resident PCM plus immutable track metadata.
   The existing `ResidentDisc` import boundary is a design reference, not a
   requirement to instantiate a Mega CD. Any host-only transcoding policy must
   be explicit and separate from the documented MegaSD input formats.
3. **`top-core` composition / `top-audio`:** consume resident PCM and timestamped
   device state, using emulated clocks and integer/rational sample position.
   No codec, path traversal, host filesystem I/O, wall-clock completion,
   randomness or worker scheduling inside `top-core`. Define behavior only
   after resolving timing unknowns or registering any interim timing hypothesis
   under [HACKS.md](../../process/HACKS.md). Mixing belongs in the audio path;
   host output buffer latency must not change guest-visible busy/status.
4. **Future file support:** bind guest paths to an immutable prepared virtual
   SD content manifest, not the live host filesystem. File selection, cursors,
   directory results and DMA events must be deterministic and restorable.
   Keep unsupported commands visible as unsupported capabilities pending an
   evidence-backed error contract; never invent successful empty results.
5. **Savestates:** include firmware/profile identity, overlay enable, command
   word, pending command and completion event time, result, shared buffer,
   internal sector buffer, selected track/range, play/pause/end state, PCM
   cursor and fractional phase, loop mode/offset and provenance (command vs
   CUE), volume/fade state and remaining emulated duration. Include any enabled
   mapper/write-protect latches, writable ROM deltas, SRAM/PCM state and
   file/DMA cursors. Bind state to ROM, CUE/track PCM and virtual-SD content
   hashes plus decoder/normalizer identity; keep host handles out of state.
   Do not serialize speculative hardware fields as established facts.

### Test strategy

- Write our own small test ROM and original short tone tracks. Log command
  reads against emulated timestamps. Verify disabled-overlay ROM passthrough,
  exact word unlock, failed byte unlock, close/reopen, both IDs and version,
  every supported command, readiness vs playback status, and shared-area
  preservation. Derive tests independently from this spec, not driver code.
- Exercise one-shot end, loop, explicit loop offsets, CUE override, sector
  ranges, volume, pause/resume and fade; compare sample hashes and transition
  timestamps. Test save/load while busy, fading, paused and near loop/end.
  Replay identical input under different host buffer sizes and fast-forward;
  require identical device state and canonical PCM hashes.
- On named real MegaSD hardware and firmware, run the same ROM to settle
  U-0531/U-0532 (byte lanes, reset, invalid commands, busy timing, audio onset,
  seek/fade/cursor behavior). Expectations without a hardware run remain
  `official`/`single-source` as appropriate, never `hw-measured` by test alone.
- Real-hack acceptance: use owner-supplied media locally, referenced only by
  SHA-1 (§6). Start with Columns and NewZealand Story for launcher/CUE/track
  pairing; add locally verified Shinobi III for fade/timing and Comix Zone
  for pause/resume and native effects. Confirm each exact ROM revision and
  soundpack before calling it accepted. Compare FM/PSG effects, music triggers,
  transitions, looping, pause/resume and game timing to a recorded hardware
  run. Missing-device FM behavior is tested per hack, never synthesized by the
  emulator. No acceptance run occurred in this research.

## 8. Unknowns and handoff

- [U-0531](../../unknowns/U-0531-mdplus-identification-reset-errors.md):
  per-hack fallback, identification/reset/lane behavior and error/field gaps.
- [U-0532](../../unknowns/U-0532-mdplus-audio-timing-mix.md): command latency,
  audio transitions, fade/volume/mix and CUE edge cases.
- [U-0533](../../unknowns/U-0533-mdplus-corpus-coverage.md): bounded corpus
  coverage, IPS presence, other audio formats and extra-device use.

[U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md) is partially
answered for **documented MegaSD commands**, not shipping timing or other
vendors. It remains open. No emulator behavior was used to fill the gaps.

### Automatic host companion matching (owner decision, 2026-12-09)

Automatic MD+ and Mode 1 discovery checks only `rom.with_extension("cue")`,
then `rom.with_extension("CUE")`. It never lists the ROM directory, searches
subdirectories, or falls back to an unrelated CUE because it is the only one
in the folder. The first regular file at those paths wins. Filesystem case
rules apply: ordinary macOS/Windows volumes accept case differences; on
case-sensitive Linux the stem must have the ROM's exact spelling and the
extension must be `.cue` or `.CUE`. Other names use the existing manual
**Choose pack…** / disc selection path. Explicitly saved pairings still apply.

Discovery does not open ZIP/BIN payloads or import disc tracks. MD+ eligibility
reads at most 64 KiB plus one overflow byte from the matching CUE; data tracks
are rejected for MD+. Full track validation, hashing and resident import occur
only after an actual pack/disc association is selected, never merely because
an unrelated CUE/BIN is nearby. This is host selection policy, not hardware
behavior; it does not change MegaSD's device-launcher naming convention.
