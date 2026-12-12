<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega CD disc media: CHD, streaming, tray and the BIOS CD player (M2)

- System / area: `mcd` / disc images, sector delivery, tray, CD player path
- Status: draft (milestone M2 of the Mega CD plan)

M2 lets the owner put a real Redump CHD in the virtual tray and use the
BIOS CD player. It adds:

1. CHD reading next to CUE/BIN/ISO, behind one disc-image interface.
2. Streaming sector delivery in place of the 256 MiB resident cap.
3. Tray, insert and swap, with identity and savestate rules.
4. The gaps on the CDD / CD-DA path the CD player uses.

Booting a retail game is M3.

This spec extends [disc-content.md](disc-content.md) (resident import v1,
canonical fingerprint `disc-canon-v1`), [cd-drive.md](cd-drive.md)
(CDD, CD-DA, subcode) and [cd-boot.md](cd-boot.md) (§7 drive with no disc,
§7.1 reply model). Where it restates their rules it cites them. Reference
choice follows [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): Genesis Plus
GX for Mega CD behaviour, BlastEm and ares for comparison.

## Evidence key

| Key | Source |
|---|---|
| **G** | ref: Genesis Plus GX@`2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/cdd.c`, `libretro/libretro.c` |
| **B** | ref: BlastEm@`1935a96634f89ff43ee43bcdbeb1d7257c70afdb`, `cdd_mcu.c` |
| **A** | ref: ares (archived ares reference)@`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/md/mcd/cdd.cpp` |
| **MAME** | [chdman documentation, `createcd`/`extractcd`](https://docs.mamedev.org/tools/chdman.html#createcd) (`official` for the CHD tool's CD layout options) |
| **C** | `chd` crate 0.4.0 (SnowflakePowered/chd-rs), BSD-3-Clause, inspected as a dependency candidate (§1.4) |
| **O** | This task's observation of one corpus CHD, hashes and metadata only (§1.2) |
| **CB**, **CD**, **DC** | [cd-boot.md](cd-boot.md), [cd-drive.md](cd-drive.md), [disc-content.md](disc-content.md), by section |

## 1. Disc images

### 1.1 One interface for every container

All containers normalize to the same **disc timeline** that DC already
defines: tracks, indices, CONTROL flags, lead-out and, per absolute frame,
2,352 raw bytes plus 96 packed P–W symbols. The first track starts at absolute frame **0**; importers materialize its
initial pregap. A hand-built timeline starting at frame 150 is refused at
admission with a missing-pregap error. Containers differ only in how
a frame is fetched. The interface the core sees (§2) is the same for all.

| Container | Status | Frame source |
|---|---|---|
| CUE + BINARY (raw 2352, `MODE1/2048`, `AUDIO`) | exists (C1) | file offset per FILE/track |
| CUE + WAVE | exists (C1) | decoded PCM, resident (§2.6) |
| CUE + FLAC/MP3 (MSU-MD packs) | exists (C2) | decoded PCM, resident (§2.6) |
| ISO (single cooked Mode 1 track) | **new**, small | 2,048-byte payload. Sync, header, EDC and ECC are synthesized deterministically (CD "Disc input contract"). One data track, lead-out after the last sector. |
| CHD v5, CD codecs | **new** | §1.2–1.3 |

ISO admission probes offset zero for the raw sync prefix `00 FF×10 00`.
A matching image is refused with a message to use a MODE1/2352 CUE, even
when its length also happens to be divisible by 2,048 (host admission policy).

### 1.2 CHD layout (Redump Mega CD set)

**O:** one corpus image, *Lunar - Eternal Blue (Japan) (Demo)*
(file SHA-256 `aedd5e9e…7ad1`, header raw SHA-1
`632e0ff15100112b11ee9d9be3c0ee82d0836f5d`):

- CHD **v5**, compressors `cdlz`, `cdzl`, `cdfl`.
- Hunk = 19,584 bytes = 8 frames. Unit = 2,448 bytes (2,352 + 96).
- Logical size 41,978,304 = 17,148 frames. Two `CHT2` metadata entries:
  - `TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:16457 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0`
  - `TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:685 PREGAP:150 PGTYPE:VAUDIO PGSUB:NONE POSTGAP:0`
- 16,457 pads to 16,460 and 685 pads to 688, and 16,460 + 688 = 17,148.
  This confirms the 4-frame track padding.

These rules follow from that layout, from the chdman CD format (MAME,
`official` for the tool) and from G's reader (`cdd.c:424–600`,
`single-source` for G's interpretation, matched by the observation):

| Rule | Contract |
|---|---|
| Frame | Each CHD unit is one frame: 2,352 main bytes, then 96 subcode bytes. |
| Track order | `CHT2` (or legacy `CHTR`) entries, one per track, in track-number order starting at 1. A missing, duplicate or non-increasing number, or a negative count, is an import error. G stops reading tracks there (`cdd.c:506–508`). We fail closed instead. |
| Padding | Each track occupies `ceil(FRAMES / 4) × 4` units in the CHD. The padding units are not disc frames. G `cdd.c:566`. |
| Pregap stored | `PGTYPE` starting with `V` means `PREGAP` frames are stored at the start of the track's `FRAMES` (they are part of the file). They become the track's INDEX 00 interval. G `cdd.c:549–557`. |
| Pregap not stored | Any other `PGTYPE` means `PREGAP` frames are a virtual gap that occupies disc time but no CHD units. Synthesize it as DC does for a CUE `PREGAP` (silence or a generated data sector, per track type). |
| `POSTGAP` | Virtual frames after the track, like CUE `POSTGAP`. G `cdd.c:563`. |
| Track types | `MODE1_RAW` (2,352), `MODE1` (2,048 cooked; synthesize sync/header/EDC/ECC), `AUDIO`. `MODE2_RAW`, `MODE2_FORM1/2` and others are refused in M2 (DC refuses Mode 2 today). |
| Audio byte order | **Big-endian** 16-bit samples in CHD, little-endian in BIN. Normalize to the canonical little-endian layout. G `cdd.c:1517–1540` (CHD, "big-endian") versus `:1655–1690` (BIN). |
| Subcode | `SUBTYPE:NONE` (the Redump case) means the 96 bytes are absent or zero. Synthesize P/Q with DC `pq-position-v1` exactly as for CUE+BIN. `RW` or `RW_RAW` means the CHD carries subcode. The two layouts are uncited ([U-0571](../../unknowns/U-0571-mcd-chd-rw-vs-rw-raw-subcode.md)). R–W come from the file, converted to the packed form DC uses. P/Q (and CONTROL) come from the file only when the stored Q passes its CRC-16; otherwise keep the synthesized P/Q. Record the provenance. |
| Control flags | CHT2 has no PRE/DCP/4CH field. CONTROL is data (4) for data tracks and 0 for audio unless the CHD's own subcode Q says otherwise. A CUE with `FLAGS PRE` and its CHD conversion therefore differ in identity. That is correct: the information is lost in the container. |
| Parent CHD | Refused in M2 (`parent` SHA-1 non-zero, or any map entry that references a parent hunk). Redump sets are standalone. |
| Header checks | Validate the v5 header, hunk size a multiple of 2,448 and at most 1 MiB (chdman CD hunks are 19,584 bytes), unit size 2,448, and logical size equal to the sum of padded track units. Bound the map length by the file before it is read. At admission, check every map entry: a compressed hunk needs room for its CD codec header plus data, at most the hunk size plus that header, inside the file; an uncompressed hunk must lie inside the file; a self reference must name an earlier hunk that holds data (no self or parent chain). Refuse the file otherwise. During play, a short read of an uncompressed hunk or a decoder panic is a media fault, never zero-filled data. Verify each decompressed hunk's CRC from the CHD map, and refuse a mismatch (§2.4). |

### 1.3 CUE/BIN/ISO alike

A CHD made by `chdman createcd` from a CUE/BIN produces the **same
canonical fingerprint** (DC `disc-canon-v1`) as that CUE/BIN when CONTROL
flags and subcode agree. This holds because gap materialization, padding
removal, byte order and P/Q synthesis are all specified above.
Equivalence is tested with an authored CUE/BIN and its chdman-built CHD
(§6).

### 1.4 CHD reader: crate or our own

| Criterion | `chd` 0.4.0 (chd-rs) | Own reader |
|---|---|---|
| Licence | BSD-3-Clause. Default dependencies: `claxon` (Apache-2.0), `flate2` with `zlib-rs` (MIT/Apache-2.0 + Zlib), `lzma-rust2` (Apache-2.0), `zrip` (MIT), `crc`/`bitreader`/`arrayvec`/`text_io` (MIT OR Apache-2.0), `zerocopy` (BSD-2/Apache/MIT), `byteorder` (Unlicense/MIT). All are compatible with MPL-2.0 distribution and need NOTICE attribution only. The GPL-3.0 `rc-chd` is **excluded**. | No new licences. |
| Scope | v1–v5, every CD codec (`cdlz`, `cdzl`, `cdfl`, `cdzs`), hunk CRC, metadata access by tag. CHT2 parsing is ours (raw metadata only). | Would have to reimplement LZMA, Deflate, FLAC and Huffman decoders, or depend on the same crates anyway. |
| Safety | No `unsafe` in the crate (O, grep). Library code returns `Result` with no `unwrap`/`panic!` outside tests (O). | Ours to audit. |
| Determinism | Pure integer decoders. FLAC and LZMA are lossless, so the output is the stored bytes whatever the decoder's internals. | Same. |
| Errors | Typed errors for header, codec and CRC. | Ours. |
| Precedent | ADR-0001 already lists "CHD (pure-Rust `chd` crate)". | — |

**Recommendation: use `chd` = "=0.4.0", `default-features = false`,
features `std` + `want_subcode` + `want_raw_data_sector` (needed for CD
frames) + `verify_block_crc` (hunk CRC checks).** Leave out `fast_lzma`
unless it measurably helps, `fast_zstd` (C `zstd-safe`) and `encode`.
Pin the version like `symphonia`. Add the dependency rows to the
licence/NOTICE check. Wrap it in `top-content` so `top-core` never sees
it. Any defect found becomes a local fix or an upstream report decided by
the owner (upstream contribution policy).

## 2. Streaming sector delivery

### 2.1 Why

DC caps one disc at 256 MiB resident. Decoded Redump images run 300–700
MiB (audit). M2 replaces the resident sector vector with on-demand reads
for raw containers. The resident path stays for decoded compressed audio
(§2.6).

### 2.2 Interface between core and host

`top-core` is `no_std` + `alloc` and does no I/O. It gets a provider
object:

- `CdMedia` (immutable, shared): the timeline (tracks, indices, CONTROL,
  lead-out), the canonical fingerprint, and a handle to a **frame source**.
- `FrameSource::read(frame: u32, out: &mut Frame) -> Result<(), MediaFault>`.
  `Frame` = 2,352 main + 96 packed subcode + sector kind. The call is
  synchronous and may block the emulation thread.
- `MediaFault` is an opaque host error code plus a message, never guest
  data.

The core reads a frame **when the drive needs it**: at the drive edge
that delivers a data sector to the CDC, and at the first CD-DA sample
pair of an audio sector. It keeps the current frame in a one-frame
**cache that is not state**. A load or cut refetches it. Every byte the
guest sees therefore comes from the immutable media at a deterministic
point in guest time.

### 2.3 Determinism contract

- **Host timing never moves guest time.** A slow read blocks the host
  thread. Emulated time does not advance during the block, and pacing
  shows a stall. No sector is skipped, delayed or zero-filled because the
  host was slow.
- **Read-ahead is host-only.** `top-content` may prefetch the next hunks
  on a worker thread from the head position and direction. The core
  never sees whether a read hit the cache. Output, state and digests are
  bit-identical with prefetch on or off whenever the media remains available.
  That comparison is a gate test. If a host file vanishes, cached or in-flight
  reads may still succeed, so the first fault can differ with read-ahead on/off.
- **No speculative fill.** The core never fabricates frame bytes for a
  missing or failed read.

### 2.4 Faults

A read that fails, or a CHD hunk whose CRC does not match, raises a
**media stop**. It works like the existing `Unknown` stops:

- The machine stops **before** the drive edge that needed the frame. The
  cut is valid, and state has no partial effect.
- The run reports `MediaFault { frame, container, path, reason }`. It is
  not guest-visible and not part of state.
- Retrying after the host problem is fixed (file restored, disk
  remounted) continues identically from the cut. If the media changed,
  the identity check (§2.5) refuses instead.
- Once a host file vanishes or becomes unreadable, a previously cached frame
  may remain available. Read-ahead on/off can therefore fault at different
  frames; this host availability exception does not change results while all
  media is available. Speculative failures are discarded; demand retries them.
- Both profiles, strict and non-strict, stop. Emulating a drive read
  error to the guest (CDC error status, retry behaviour) is a separate,
  future model and never a substitute for a host fault.

### 2.5 Identity and fingerprint

- The **canonical fingerprint** (DC `disc-canon-v1`) stays the media
  identity. Streaming does not change its definition.
- It needs one full pass over the timeline. Compute it at first import,
  on a worker with progress and cancellation, streaming through a hasher,
  never resident. Cache it in the data folder, keyed by:
  - CHD: file size + header SHA-1 + SHA-256 over the raw metadata entries
    and the raw map bytes + the parsed layout (track formats, gaps, frame
    counts, CONTROL) + `CANON_SCHEMA`. The header SHA-1 alone is not enough:
    the reader never verifies it, and an uncompressed map has no CRC, so an
    edited metadata entry or map could otherwise reuse a stale identity.
  - CUE/ISO: CUE bytes hash + each member's resolved path, size and
    modification time + `CANON_SCHEMA`. Unix also binds ctime (nanoseconds),
    device and inode. Windows volume/file-index identifiers are not collected
    by this importer; other hosts currently use path/size/mtime.
    Preserved-mtime edits on those hosts require a full re-hash.
- `media_digest` is SHA-256 of every normalized frame's 2,352 raw bytes
  followed by its 96 packed subcode bytes, in absolute timeline order. The
  host computes it alongside `disc-canon-v1` in the same full pass. The
  verified source publishes both hashes; `CdMedia::with_frame_source` does
  not accept a separate caller-supplied digest. Both hashes are cached together.
- A cache miss recomputes the fingerprint. CUE/ISO cache entries also bind the
  resolved member paths to avoid reusing equal size/mtime tuples from another
  directory, and the PCM/decoder policy versions. ISO uses its equivalent
  single-track CUE description plus the same member metadata. An unavailable
  or pre-epoch mtime disables caching, without refusing the disc. Each entry
  carries a SHA-256 integrity hash over its lookup key and payload; a mismatch
  recomputes both identities. `with_frame_source` trusts the provider hashes;
  a metadata cache hit does not verify the current bytes with a full pass.
- The application explicitly supplies the identity cache directory under its
  configured data Root; the library default disables disk caching and reads no
  environment variables. Empty and relative cache paths are ignored. Headless
  imports currently disable this optional cache. Entries are bounded to 16 MiB,
  evicting the oldest written entries (hits refresh them). At import startup,
  abandoned `.pid-n.tmp` files older than 24 hours are cleaned; fresh temporary
  files are retained for concurrent imports. A successful write also enforces
  the bound. Cache housekeeping is best effort and never refuses media.
- At open time, re-check member sizes. A CHD's header SHA-1, raw metadata
  and raw map must match the cached key. A mismatch recomputes before launch and never silently
  reuses an old fingerprint.
- During play, CHD hunk CRCs catch corruption (§2.4). A BIN changed in
  place after fingerprinting is not detected per sector. Size and mtime
  are checked at open. `StreamOptions::bypass_cache` forces a full re-hash for
  a future "Verify disc" action and refreshes the cache after success.
  State the per-sector limitation in the session status.

### 2.6 Memory bounds

| Item | Bound |
|---|---|
| Decoded hunk/frame cache | **32 MiB** default payload, LRU by hunk (CHD) or 64-frame block (BIN). Metadata, at most two in-flight 64-frame output blocks (demand + worker), and one raw 64-frame input buffer per reader are extra bounded overhead. A setting, not identity. |
| Read-ahead window | At most 16 hunks / 128 frames ahead of the head. BIN queues one next 64-frame block (at most 127 ahead); completed blocks share the cache bound, in-flight blocks use the overhead above. A worker already reading an older request may finish it after a head move. |
| Resident audio tracks (WAV/FLAC/MP3 members) | Keep DC's resident path and 256 MiB admission ceiling for **decoded PCM** only (including the existing metadata/staging allowances). Raw disc members (BINARY, ISO, CHD) no longer count against this cap. |
| MD+ cartridge packs | Explicit exception: `import_mdplus_cue` admits the entire WAV or raw BINARY pack as resident PCM under the resident admission ceiling. `install_megasd_audio` refuses source-backed media. MD+ per-sample playback therefore performs no host I/O. |
| Timeline metadata | DC metadata bounds unchanged. |

A CUE that mixes raw BINARY data with FLAC/MP3 audio (MSU-style) streams
the raw part and keeps the decoded audio resident. Its identity is still
the one canonical fingerprint.

## 3. Tray, insert and swap

### 3.1 What exists

The drive already models tray open (RS0 = 5) and close for guest commands
D and C (CB §7). The host API has `MediaControl`
(`ejected`/`set_ejected`, `image_index`/`set_image_index`) and the host
events `DiscEjected(bool)` and `DiscIndex(u32)`, in libretro's disk-control
shape. Nothing connects them to the Mega CD yet. Media is part of
`CdConfig`, which makes it machine identity.

### 3.2 Contract

| Event | Effect | Evidence |
|---|---|---|
| Host "open tray" (Model 1 eject button / Model 2 lid), a timestamped host event at a cut | Drive state → tray open. CD-DA muted (D/M = 1). The head stops. The next status reply reports RS0 = 5 under the CB §7.1 reply model. Guest command D does the same. | G libretro `disk_set_eject_state` (`libretro.c:2698–2714`): status open, `$FF8036` D/M = 1; G cmd D (`cdd.c:2334–2352`) |
| Host "select disc *i*" | Allowed only while the tray is open, or before power-on. Changes the inserted disc to entry *i* of the session's **disc set** (§3.3), or to none. No guest-visible effect until close. | G `disk_set_image_index` loads the image while open (`libretro.c:2732–2754`) |
| Host "close tray", or guest command C | Tray closed. With a disc: the drive enters "reading TOC" and the TOC becomes available as for a power-on with that disc (CD row 9). Without a disc: no-disc (RS0 = `$B`). Report stopped once on a guest close (CB §7). | G close (`cdd.c:2310–2332`), host close → `CD_TOC`/`NO_DISC` (`libretro.c:2709–2712`) |
| Guest command while open | Seek/play/read commands are refused with the existing bad-command handling. Report RS0 = 5. | CD "Command and status space" (B refuses with `DS_DOOR_OPEN`, `cdd_mcu.c:418,499,537`) |
| Main front-panel reset | Not a tray event. The BIOS may react to it by commanding D ("Press RESET to open the CD tray", Europe BIOS, observed in CB §14.3). That is guest software. | CB §4 |
| Tray mechanics timing | Instant in the baseline, matching G. Physical tray travel time is unknown and recorded in [U-0570](../../unknowns/U-0570-mcd-tray-travel-and-toc-read-time.md). | G (no tray delay) |

### 3.3 Disc set, identity and state

- **Machine identity** binds the **disc set**: an ordered list of
  canonical fingerprints. It is one disc for a single CHD or CUE, *n*
  discs for a multi-disc title from an `.m3u` list or the No-Intro/Redump
  "(Disc N)" naming. A no-disc session has an empty set.
  `toc.media_digest` in today's identity is replaced by the disc-set
  digest. That is an identity version bump.
- **State** holds the inserted index (or none), tray state, head
  position and all drive/CDC/subcode state, as today. Loading a state
  requires the identity's disc set, so a state saved with disc 2 inserted
  loads in any session with the same set. A missing or different disc
  set refuses the load with the existing identity message, naming the
  disc titles.
- **Movies, netplay, rewind and run-ahead** record tray and disc-select
  host events with their cut, like pad input. Replaying reproduces the
  swap.
- **Prepared sets (owner clarification, 2026-12-10):** opening a disc image
  starts disc boot with that image inserted. An M3U's order is authoritative;
  a `(Disc N)` family sorts by numeric N, and opening a numbered member
  selects that member. Raw BIN paths need their same-stem CUE. Every entry
  uses the common `stream_disc` importer, including future CHD support.
  A session's set remains fixed: adding unrelated media to a running no-disc
  session would change identity and is future work. That session still has
  tray open/close; its disabled Disc action explains how to open a disc set.
- **Movies:** the initial API is `CdSwapMovie`, an identity-bound recording of
  admitted tray/select inputs at exclusive cuts, replayed in recorded order.
  A full general-purpose movie container, netplay, rewind and run-ahead remain
  separate frontend work; MdCd currently advertises rewind/run-ahead unavailable.
- Swap recordings bind the starting inserted index and tray state, checked before
  replay event zero. A successful savestate load or admitted reset clears an
  active recording: its discontinuity cannot be represented by swap events.
- **Mode 1 / MSU-MD** keeps the same model with a disc set of one CUE.
  An MSU pack may also be a CHD made from it: same fingerprint rule, same
  streaming path. Mode 1 needs no tray UI. A cartridge that opens the
  tray through the drive gets the same behaviour.
- **Hybrid with a cartridge** (Mode 1 + CD game disc) is M5.

## 4. The BIOS CD player path, end to end

Inventory against the current code (`crates/top-core/src/mcd/cdd.rs`,
`mod.rs`) and the CD/CB contracts:

| Function the player uses | Today | M2 action |
|---|---|---|
| TOC: first/last track (fmt 4), lead-out (fmt 3), track start (fmt 5) | Implemented | Check against the CHD timeline incl. virtual pregaps (§6) |
| Play from MSF (cmd 3), seek-and-pause (cmd 4) | Implemented, fixed **11-sector** seek (U-0020 profile) | Adopt G's seek latency (§4.1) |
| Pause / resume (6 / 7) | Implemented | none |
| Scan forward / back (8 / 9) | Implemented, 30 frames per report (G) | none |
| Track skip | The BIOS seeks to the next track's INDEX 01 with cmd 3/4. Cmd **0xA** (track jump) still stops `Unknown::Cdd` | Adopt CB §6 row "0xA": report paused, head unchanged, mute (G/A `consensus`) |
| Stop (1), tray C/D | Implemented. No-disc reply rules from CB §7.1 | Tray contract §3 |
| Time display: abs (fmt 0), rel (fmt 1, magnitude before INDEX 01), track (fmt 2) | Implemented | Pregap countdown with stored (VAUDIO) and virtual gaps (§6) |
| Subcode P/Q per sector, IRQ6 | Implemented (atomic publication baseline, U-0213) | Synthesized Q for CHD with `SUBTYPE:NONE`, same as CUE |
| CD+G (R–W) | Transported if present. Redump CHDs have none | none in M2 |
| CD-DA samples | From resident `CdSector.raw` | From the frame source (§2.2) |
| CD-DA into the 48 kHz grid | Point-sampled hold of the 44.1 kHz level | Use the box-mean rule of pcm.md C7 with the 44.1 kHz period (point sampling folds images into the audio band) |
| Fader (`$FF8034`) | One-step-per-sample ramp. **DEF bits stop** (`Unknown::Fader`) | Adopt CB §6 row "DEF bits": store DEF, no filter on the default board (G) |
| Fader gain above `$400` | Stop | Keep the stop |
| Unassigned commands 5/B/E/F | Stop | Adopt CB §6 / U-0552 (G/B `consensus`) only if a trace hits them |
| Lead-out reached during play | State 12 (lead-out) | none |
| Tray open/close from the player UI | Guest C/D implemented. Host events not wired | §3 |

### 4.1 Seek latency

G models the drive's access time in CDD report periods (1/75 s).

For a seek or play to absolute frame *lba* from current frame *cur*:
latency = 12 + ⌊|*lba* − *cur*| × 120 / 270,000⌋ reports. Status stays
"seeking" until it elapses. With G's default `cd_latency = 1`, this is
`2 + 10` plus the distance term (`cdd.c:1960–2002`, comments cite Wolf
Team titles, Sonic CD and Switch). It is `single-source` (G). It replaces
the fixed 11-sector profile ([U-0020](../../unknowns/U-0020-mcd-seek-latency-per-mechanism.md)
stays open for hardware). Because the MSU-MD profile shares the drive,
both profiles bump (§5). The physical seek curve per mechanism remains
unknown.

The track-jump command 0xA has these admission rules, adopted in
prior discussion:

| Media / tray | Contract | Evidence / confidence |
|---|---|---|
| Disc present, tray closed | Paused, head unchanged, D/M = 1. | CB §6: G/A `consensus` for no movement; G for paused/mute. |
| Tray open, with or without a disc | Refuse the command and keep state 5; no movement or audio. | Owner-adopted model policy, following the seek/scan admission guard. Hardware confirmation `unknown`. |
| No disc, tray closed | Return the CB §7.1 no-disc reply, preserving RS1–RS8 and recomputing the checksum; no movement or audio. | Owner-adopted model policy using CB §7.1. Hardware confirmation `unknown`. |

## 5. Profiles and identity

- M2e's seek, 0xA, DEF and CD-DA resampling changes bump both profiles:
  `mcd-cd-boot-nonstrict-v4` and `msu-md-physical-nonstrict-v4`, at
  behaviour epoch **17**. Older states are refused (pre-release).
- M2d's disc-set identity (§3.3) is **not included in v4**. Landing M2d
  requires `mcd-cd-boot-nonstrict-v5` / `msu-md-physical-nonstrict-v5`
  and behaviour epoch **18**, with older identities refused.
- The [disc-present CDD reply rules](cd-boot.md#71-cdd-status-packets-the-bios-sees-adopted-after-m1e)
  advance both profiles to `mcd-cd-boot-nonstrict-v6` and
  `msu-md-physical-nonstrict-v6` at behaviour epoch **20**. Earlier
  identities are refused. The `MCD ` v10 state layout still applies.
- The [CDC streaming correction pipeline](cd-drive.md#decoder-controls-storage-and-status)
  advances both profiles to v7 at behaviour epoch **21** and the portable
  `MCD ` chunk to v11. Earlier identities are refused.
- The streaming cache size and prefetch are not identity (§2.3).

## 6. Tests

| # | Test |
|---|---|
| S1 | Authored CUE/BIN: one Mode 1 track and two audio tracks, one with a stored INDEX 00 and one with a virtual PREGAP, plus a POSTGAP. Build its CHD with a pinned `chdman` in a private temp directory. **Equal canonical fingerprints.** Recorded per tool version: the CHD hash. |
| S2 | CHD parser negatives, built in the test: out-of-order track, bad unit size, parent CHD, unsupported Mode 2 track, CRC mismatch in one hunk. Each refuses at import with a contextual error, except the CRC case, which raises a media stop at the first read of that hunk (§2.4). |
| S3 | Streaming vs resident: the same authored disc imported resident and streamed. Bit-identical state, video and audio digests at every exclusive cut, with prefetch on and off. |
| S4 | Fault injection: a frame source that fails at frame *k*. The run stops before the edge needing *k*. The cut replays identically after the source recovers. A changed source is refused by identity. |
| S5 | Memory: streaming a 700 MiB authored image (generated on the fly, never stored) keeps resident memory under the cache bound plus a fixed overhead. |
| S6 | Tray: a guest D then C with no disc. A host open, select disc 2, close. The state saved with disc 2 inserted loads in a session with the same set and is refused with a different set. A movie with a swap replays. |
| S7 | Drive: cmd 0xA reply, DEF store, seek latency vectors (0, 1, 270,000 frames), pregap countdown in fmt 1 across a VAUDIO stored gap and a virtual gap. |
| S8 | CD-DA box mean: a constant level passes unchanged. A one-sector pulse gives the hand-computed weights for NTSC and PAL. Save/load mid-interval continues byte for byte. |
| S9 | Exact-cut gate on S3, S6, S7 (Play vs Global Exact at every exclusive cut). |

No corpus image enters the repository or CI. S1/S5 media are generated.

## 7. Acceptance (owner hand test)

On a desktop build, with a USA, Europe or Japan BIOS:

1. Open a Redump CHD with audio tracks (or CUE/ISO before CHD support).
   The Mega CD starts in disc boot with that disc inserted. For a multi-disc
   swap, open its M3U or one numbered member to prepare the complete set.
2. In the BIOS CD player: the track list and total time appear. Play
   track 2, skip forward and back, scan, pause and resume, and watch the
   time display. CD-DA plays without gaps or glitches at the speed the
   build reaches.
3. Open the tray, select another prepared Disc N, close. The new TOC appears.
   A single-disc set may select No disc or reinsert Disc 1. Opening an unrelated
   image starts a new session; dynamic set rebinding is future work.
4. Save a state while playing, quit, relaunch, load. Playback resumes.

Report BIOS and CHD hashes, region and host seconds per emulated second.
At F8's measured ~6 host s/s, CD-DA plays at roughly one sixth speed, so
the owner hears slowed audio until M4 lands. The acceptance then checks
function, not real-time playback. A headless run also captures a 10 s WAV
of track 2 for an automated sanity check (non-DC, sample range).

## 8. Implementation PR split

Implementing agents must differ from this research agent.

| PR | Scope | Main files | Tests | Depends on |
|---|---|---|---|---|
| **M2a — frame-source interface** | `CdMedia` + `FrameSource` in `top-core`. The drive and CD-DA read through it with the one-frame non-state cache. `MediaFault` stop. Resident CUE becomes one `FrameSource` implementation. No behaviour change otherwise. | `top-core/src/mcd/{cdd.rs,mod.rs}`, `top-content/src/disc/import.rs` | S3 (resident vs adapter), S4 | — |
| **M2b — streaming CUE/BIN/ISO** | Streaming raw members, LRU cache, read-ahead worker, fingerprint pass on a worker with cache. Cap applies to decoded compressed audio only. ISO container. | `top-content/src/disc/{import,budget,source}.rs`, new `stream.rs` | S3, S4, S5 | M2a |
| **M2c — CHD** | `chd` crate (§1.4 features, pinned), CHT2 parsing, padding, pregap types, byte order, subcode, header/CRC checks, NOTICE rows. | `top-content/src/disc/chd.rs`, `Cargo.toml`, NOTICE | S1, S2 | M2b |
| **M2d — tray and disc set** | Disc-set identity, `MediaControl` for `MdCd`, host tray/select events with cut admission, state/movie rules, desktop "Open tray / Choose disc / Close tray" and multi-disc `.m3u`, headless `{"op":"tray"…}` and `{"op":"insert"…}`, libretro disk control (if F2 is in scope). | `top-core/src/mcd/{mod.rs,cdd.rs}`, `top-session/src/mdcd.rs`, `apps/top-app` | S6 | M2a |
| **M2e — CD player drive fixes** | §4 rows: 0xA, DEF, seek latency, CD-DA box mean, pregap countdown. Profile `-v4`. | `cdd.rs`, `mod.rs`, `top-audio` | S7, S8, S9 | M2a |
| **M2f — acceptance trace** | Owner hand test (§7), headless WAV capture, trace report. Hand any new stall back to research. | `docs/research/` | — | M2b–M2e |

M2a and M2e can proceed in parallel after the interface lands. M2c needs
the streaming path of M2b to be useful on full-size images.

## 9. Unknowns

- [U-0570](../../unknowns/U-0570-mcd-tray-travel-and-toc-read-time.md) — tray travel and TOC read time after close.
- [U-0571](../../unknowns/U-0571-mcd-chd-rw-vs-rw-raw-subcode.md) — CHD `RW` versus `RW_RAW` subcode layouts.
- Existing: [U-0020](../../unknowns/U-0020-mcd-seek-latency-per-mechanism.md) seek curve, [U-0019](../../unknowns/U-0019-mcd-cdd-protocol-status-timing.md) packet timing, [U-0212](../../unknowns/U-0212-mcd-cdda-control-path-per-board.md) fader/de-emphasis, [U-0213](../../unknowns/U-0213-mcd-subcode-publication-timing.md) subcode publication.

## Revision history

- 2026-12-10 — first draft for M2 (Claude Opus 5.5, research only).

- 2026-12-10 — M2b implementation clarification: initial-gap admission,
  paired canonical/media hashing, CUE/ISO cache namespace and explicit
  resident MD+ PCM admission. These are host contracts, not hardware claims.

- 2026-12-10 — M2b review fixes: explicit app cache policy, integrity and Unix
  metadata binding, optional cache bypass/fallback, bounded disk housekeeping,
  host availability exception and in-flight memory accounting.
