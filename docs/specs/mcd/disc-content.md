<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega CD disc content, resident import v1

> M2 extension: [disc-media.md](disc-media.md) adds CHD and ISO, streams raw members instead of holding them resident (the 256 MiB cap then applies to decoded compressed audio only), and adds disc-set identity and tray rules. The canonical fingerprint below is unchanged.

- System / chip: `mcd` / host media boundary
- Status: C1/C2 implemented; local Linux x86-64 qualification recorded below; cross-host qualification pending

This contract specializes the [drive input contract](cd-drive.md#disc-input-contract)
for the capped, loose-pack MSU-MD milestone. It specifies host policy, not a
physical mastering standard. Hardware confidence is confined to the evidence
table below. No emulator reference source or console firmware was read for R0.
The host prepares one immutable, fully resident disc before execution; the core
receives no paths, codecs, host waits or filesystem objects. C3 will add streaming.

## Evidence and scope

| Key | Claim / scope | Public documentation | Confidence |
|---|---|---|---|
| CUE | FILE/TRACK/INDEX syntax, stored versus virtual gaps, file-relative time | [GNU ccd2cue manual](https://www.gnu.org/software/ccd2cue/manual/ccd2cue.html), CUE-sheet format; [CUE conventions](https://wiki.hydrogenaudio.org/index.php?title=Cue_sheet); [libodraw format document](https://github.com/libyal/libodraw/blob/main/documentation/CUE%20sheet%20format.asciidoc), §§2.7, 2.9, 5.3, 5.6, 5.8, 5.10, 6.1 | File-format documentation; no silicon confidence claim |
| WAV | RIFF/WAVE chunks and PCM/IEEE-float representations | [McGill WAVE specification](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html), fmt/data chunks and PCM format, linking Microsoft's specifications | File-format documentation |
| FLAC | Native FLAC stream and decoded sample count | [RFC 9639](https://www.rfc-editor.org/rfc/rfc9639.html), §§6, 8.2, 9; STREAMINFO count may be unknown | File-format standard |
| MP3 | Encoder priming/padding and decoder latency are distinct | [LAME Technical FAQ](https://libzplay.sourceforge.net/LAMETAG.html), delay discussion; [LAME decoder options](https://github.com/lameproject/lame/blob/master/doc/html/detailed.html#decode-mp3delay) | Format/decoder documentation; not a universal sample-offset oracle |
| DEC | Pinned backend supports MP3 gapless decoding; scalar feature control | [Symphonia 0.6.1 documentation](https://docs.rs/symphonia/0.6.1/symphonia/), support and optimizations; [0.6.1 FormatOptions](https://docs.rs/symphonia-core/0.6.1/symphonia_core/formats/struct.FormatOptions.html) | Software documentation, not cross-architecture qualification |
| H1 | 2352 audio bytes = 588 signed 16-bit stereo pairs, 75 sectors/s = 44100 pairs/s | [Drive spec, CD-DA and subcode](cd-drive.md#cd-da-and-subcode), ECMA-130 recording format and LC7883 evidence | `official` (inherited) |
| H2 | Mode 1 sync/header, 2048 payload, EDC, reserve and P/Q error-correction bytes | [ECMA-130, second edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/), recording format/error coding; [drive decoder controls](cd-drive.md#decoder-controls-storage-and-status) | `official` (inherited) |
| H3 | Position Q, P–W symbol packing and CRC transport | [Drive CD-DA/subcode](cd-drive.md#cd-da-and-subcode), ECMA-130 subcoding and Sega H p.55 | `official` for format; gate publication timing is [U-0213](../../unknowns/U-0213-mcd-subcode-publication-timing.md), `unknown` |

The rules below are normative **project policy v1**. Their bounds are deliberate
supported-subset limits, not claims that other CUE layouts or audio rates are invalid.

## CUE grammar and bounds

One session, 1–99 tracks numbered consecutively from 01, 1–99 FILE declarations,
and at most 100 index entries per track (00–99). Reject unused FILE declarations
and re-opening the same resolved member in another FILE block; multiple tracks
inside one block are supported. Keywords and enum tokens are ASCII case-insensitive.
Accept spaces/tabs, LF/CRLF, a final line without newline, UTF-8 (optional UTF-8 BOM),
and BOM-marked UTF-16LE/BE converted strictly to UTF-8. Reject invalid encoding/NUL.
Limit original and converted text to 1 MiB each, 16384 lines, 4096 UTF-8 bytes per
line and 1024 UTF-8 bytes per member path. Check before allocating/converting.

| Directive | Accepted form and ordering |
|---|---|
| `FILE path type` | Before its tracks. Path is unquoted without whitespace, or double-quoted including spaces; no escape syntax inside quotes. Type is BINARY, WAVE, MP3 or the project extension FLAC. |
| `TRACK nn type` | Inside current FILE. Type is AUDIO, MODE1/2048 or MODE1/2352. |
| `FLAGS ...` | Once per track, before indices. PRE and DCP accepted; data bit derives from track type. PRE on data, 4CH, SCMS or unknown flags fail. |
| `PREGAP mm:ss:ff` | At most once, before indices. Adds virtual sectors; never consumes file bytes. |
| `INDEX nn mm:ss:ff` | Exactly one INDEX 01; optional 00 first and 02–99 afterwards. Numbers strictly increase; times strictly increase except equal 00/01 may describe an empty stored gap. No missing or duplicate 01. |
| `POSTGAP mm:ss:ff` | Once, after all indices. Adds virtual sectors after the stored extent. |
| `REM text`, `TITLE`, `PERFORMER`, `SONGWRITER`, `CATALOG`, `ISRC` | Preserve bounded text as provenance, with track/global scope. No CD-TEXT/MCN/ISRC Q synthesis in v1. Preserve REM LOOPSTART/LOOPEND/LOOPLENGTH verbatim for a future MD+ adapter; never loop on the host. |

Blank lines and full-line `;` or `//` comments are ignored. Unknown directives,
multi-session/layout REM commands (SESSION, LEAD-OUT, RUN-OUT, MSF), CDTEXTFILE,
and non-listed track/file types are explicit `UnsupportedLayout/UnsupportedFormat`,
not silently skipped timing. Metadata strings use the same quoting rule as paths.
Time is decimal `mm:ss:ff`, two digits per field, seconds 00–59 and frames 00–74;
`f = 4500*mm + 75*ss + ff`. All arithmetic is checked. Lead-out in the current
transport's absolute coordinate must be strictly below 450000, and every track
must have at least one sector at/after INDEX 01 before the next track start.

Resolve relative paths from the CUE's parent. Accept `/` or `\` as separators;
reject absolute/drive/UNC paths and `..` escape outside that root, including via
symlinks. Search exact spelling first, then a unique ASCII-case-insensitive match
per component; diagnose multiple case-fold matches even if one spelling is exact.
No Unicode normalization or filesystem traversal order chooses a winner. Relative
subdirectories are allowed. Missing, unreadable and ambiguous members are distinct
errors. Never use a basename match from another library directory.

## FILE declarations and actual content

Probe bytes/container metadata, rather than trusting extension. The matrix is
exhaustive; a recognized but incompatible payload is `DeclarationMismatch`.

| FILE token | Accepted payload and track use |
|---|---|
| BINARY | Raw sectors; MODE1/2048 (2048 bytes), MODE1/2352 or AUDIO (2352). No codec probing can establish a headerless file's meaning: the declaration is required. For AUDIO-only FILEs, a RIFF/WAVE-looking member is imported raw as declared: header bytes become audio and the final partial sector is zero-padded. Record the visible warning “member declared BINARY looks like WAVE; imported raw as declared” in import provenance and session/desktop status. All other recognizable container/declaration mismatches remain DeclarationMismatch. |
| WAVE | RIFF/WAVE PCM or IEEE float, or native `fLaC` (common FLAC-under-WAVE convention, supported explicitly). AUDIO only. |
| FLAC | Native FLAC; AUDIO only. This token is our CUE extension. |
| MP3 | MPEG Layer III elementary audio, with recognized metadata; AUDIO only. Confirm frame structure, not an isolated sync-looking word. MP1/MP2 are unsupported. |

WAVE v1 accepts unsigned 8-bit PCM, signed 16/24/32-bit PCM, IEEE binary32/64,
and WAVE_FORMAT_EXTENSIBLE with those subformats and valid-bit alignment.
Native FLAC accepts supported integer depths through 32 bits. One or two channels
only; duplicate mono, preserve stereo L/R. Reject multichannel, changing sample
rate/channel layout, unsupported masks, malformed chunk/block alignment and empty
decoded audio. Supported input rate is 8000–192000 Hz inclusive. Skip bounded
non-audio chunks/tags, including artwork, without retaining their payloads. Do not
apply ReplayGain, tag volume, automatic de-emphasis or embedded cue/loop actions.

Raw BINARY AUDIO is **little-endian** signed interleaved L,R (CUE BINARY convention,
not the optical serial bit order). Pair `(L=0x1234, R=-2)` is `34 12 FE FF`;
do not swap its channels or words. MODE1/2352 preserves all raw bytes, including
anomalous header/EDC/ECC; importer validation reports anomalies as provenance,
not repairs. MODE1/2048 constructs sync, absolute BCD MSF, mode 1, EDC, eight zero
reserved bytes and ECC per H2, without scrambling the already normalized bytes.
Track control and sector type remain explicit even when raw header bytes disagree.

Within a BINARY FILE all track sector widths must match. Shared 2352 data/audio
is supported; shared 2048/2352 is `UnsupportedLayout` in v1. A separate FILE resets
its file-relative origin to zero. A BINARY FILE containing data must end on a whole sector. AUDIO-only BINARY FILE length is ceil(bytes/2352); retain every byte, including an odd final byte, then zero-pad only the last sector to 2352 bytes. Source hashes cover original bytes only; canonical identity includes padding.

## Timeline, gaps and length

Use three different coordinates: FILE frame `f` above; signed program LBA `l`;
and absolute drive frame `a = l + 150`. The present `CdToc` uses `a`, including
the bias (`crates/top-core/src/mcd/cdd.rs`, `CdToc::new`). Convert exactly once at
the host boundary. CUE indices contain no extra 150-frame bias. Sector headers,
Q and CDD reports use the same `a`; filesystem offsets never do.

For track `t`, let `s` be its INDEX 00 if present, otherwise INDEX 01. Its stored
extent ends at the next track's `s` in the same FILE, or at the member's EOF.
Later INDEX 02–99 subdivide this extent; they never terminate the track. Every
index must be inside its extent; no overlap, backward time or unreferenced prefix
is accepted. The first track in each FILE must have `s=0`. For decoded audio,
decode/trim/normalize the entire FILE once, then use CUE frame `f` at normalized
sample-pair offset `588*f`. Never reset resampling at an index or packet boundary.

Append, in order, a track's virtual PREGAP, stored INDEX 00..01, stored program
and virtual POSTGAP. The PREGAP and stored gap are additive if both are declared;
record them separately. Track start is the beginning of its first pregap extent;
INDEX 01 is the first program sector. POSTGAP belongs to the preceding track,
retains its last index and advances its relative time. Virtual audio is zero
PCM; virtual data is a Mode 1 zero-payload sector with constructed checksums.

Track 1 is special: INDEX 01 must map to `a=150`. Require its FILE INDEX 01=0,
no nonempty stored INDEX 00, and absent or exactly `PREGAP 00:02:00`. Both forms
produce the **same single** virtual initial 150-sector gap, `a=[0,150)` (LBA
[-150,0)); the explicit directive does not add another gap. Hidden first-track
audio and other initial pregaps are `UnsupportedLayout`, never shifted to fit.
Track 1 start is consequently `a=0`. The 150-sector virtual pregap is
materialized as ordinary timeline sectors (`a=[0,150)`). There is no further
lead-in: TOC Q and the physical lead-in are not synthesized, and no lead-out
sector body is materialized past the exclusive lead-out point. Lead-out is that
exclusive end of the final postgap. TOC lead-out reports do not grant access to
invented lead-out sectors.

For audio, let `D` be frames actually decoded through clean EOF, `T` removed by
the trim policy, `N=D-T`, and input rate `R`. The normalized pair count is
`M=ceil(N*44100/R)`; its FILE frame length is `F=ceil(M/588)`. Only the final
partial sector of the FILE is zero-padded. Its final stored extent length is
`F-s_last`, not an estimate from bitrate, file bytes, packet count, duration tags
or FLAC STREAMINFO. Check declared trustworthy counts against actual decode;
truncation/corruption fails instead of producing shortened playable content.
Rate conversion and padding happen once per FILE, not once per track.

### Worked examples (project expectations, independently calculable)

1. A 1000-sector BINARY data FILE with track 1 INDEX 01=0 is followed by a
   separate 100-sector audio FILE, track 2 PREGAP=00:02:00, INDEX 01=0,
   POSTGAP=00:00:10. Initial gap is `[0,150)`, data `[150,1150)`, track 2
   virtual gap `[1150,1300)`, audio `[1300,1400)`, postgap `[1400,1410)`.
   Track 2 INDEX 01 is absolute 1300 = 00:17:25, program LBA 1150. Lead-out
   is 1410 = 00:18:60, LBA 1260. No second 150 is added to the FILE index.
2. One 900-sector 2352 BINARY FILE: track 1 INDEX 01=0; track 2 INDEX 00=600,
   INDEX 01=750, INDEX 02=825. Track 1 program is absolute `[150,750)`;
   track 2 stored gap `[750,900)`, program `[900,1050)`, INDEX 02 at 975.
   Lead-out=1050 (LBA 900). Sector 899 has track 02/index 00, relative 00:00:01;
   sector 900 has relative zero. Adding track 2 PREGAP=75 inserts `[750,825)`,
   moves its stored gap to `[825,975)`, INDEX 01 to 975, INDEX 02 to 1050 and
   lead-out to 1125. The 150 stored sectors are consumed only once in both cases.
3. Decoded/trimmed mono at 48000 Hz has `N=48001`. Then `M=44101`, `F=76`,
   final-sector padding is `76*588-44101=587` pairs. In a shared audio FILE,
   a final track starting at FILE frame 10 has 66 sectors through EOF. Mono
   duplication changes bytes per pair, never these counts.

## MP3 trim policy `mp3-gapless-v1`

Pin Symphonia **=0.6.1**, defaults off, features `wav`, `pcm`, `flac`, `mp3`;
disable **all** `opt-simd*` through the resolved feature closure. C2 audits and
records transitive features, math dependencies and license inventory. The pin
is a software reproducibility choice; it proves no cross-platform float parity.

Decode sequentially from the beginning with `AudioDecoderOptions::gapless`
left at its default `true`. Use the track's recognized, validated Xing/Info +
LAME `Track::delay` and `Track::padding`, together with decoder compensation,
exactly once. Do not drop those track fields, and do not trim the returned
output again. Do not add a guessed universal 529/576/1152.
Backend documentation DEC supports gapless operation; C2 records recognized
tags and effective leading/trailing removed counts in provenance. Do not use the removed `FormatOptions::enable_gapless`
field from older Symphonia APIs: it is absent from 0.6.1 `FormatOptions`.
`AudioDecoderOptions::gapless` is the 0.6.1 control.

C2 qualifies LAME-tagged CBR/VBR, mono/stereo and MPEG-1/2 in the authored
[fixture recipe](../../../crates/top-content/tests/fixtures/README.md#synthetic-disc-audio-fixtures-c2).
Supported MP3 metadata is leading ID3v2 (v2–v4), an optional ID3v1 footer,
and an initial Xing/Info frame with LAME/Lavf/Lavc trim fields. ID3 payloads
are hashed/skipped, never interpreted. VBRI, free-format MP3 and other trailing
metadata are outside this first adapter's qualified subset and are rejected;
leading garbage and mid-stream metadata are not resynchronized away.
The bounded frame scan uses the [MPEG header format description](https://www.datavoyage.com/mpgscript/mpeghdr.htm)
(frame lengths, version/rate/bitrate and consecutive framing) and
[Xing/LAME layout documentation](https://libzplay.sourceforge.net/LAMETAG.html)
as file-format references, not hardware evidence. It validates complete frames
and declared counts before the single decode, without buffering their payloads.
A source without a length declaration cannot reveal that whole valid final
frames were removed before import; it can still reject a partial frame or bytes
skipped by the decoder.

The v1 rule is the pinned backend's gapless PCM output, with these constraints:
absent supported metadata means retain all emitted PCM (label `untrimmed`);
recognized invalid/conflicting delay/padding means `InvalidTrim`, not fallback;
do not infer silence, trust a VBR duration estimate, apply iTunSMPB as a second
trim, or append synthesizer drain samples the backend does not emit. The adapter
must reject a recognized trim declaration it cannot validate/apply. Xing/Info
header frames identified as metadata are not extra soundtrack samples.

For count verification, a decoder result with 10000 pre-trim pairs and effective
leading/trailing removals 1105/443 has N=8452, M=8452 at 44100 Hz, 15 sectors and
368 zero pairs. The effective counts include any decoder compensation; this
example does not equate them to the two encoded LAME fields. Record raw decoded,
removed, retained, resampled and padded counts separately. C2 authored tagged/
untagged CBR/VBR impulses must detect double trim, packet-boundary errors and
invalid tags. When a requested packet trim exceeds its MPEG frame's actual
sample count, count only the removal the decoder can apply (end first, then
start). Do not sum unclamped trailing requests across fully removed packets.
This changes accounting only, never the pinned PCM output. A backend or
trim-law change requires a new policy version and qualification. The
[C2 qualification record](disc-audio-qualification.md) states the tested scope.

## Integer normalizer `pcm-triangle-v1`

All rounding below is exact round-to-nearest, ties-to-even (also for negative
values); saturation clamps after rounding. No random dither. Convert each source
channel to signed Q1.31: a signed b-bit integer becomes `x*2^(32-b)`; unsigned
8-bit first subtracts 128. For float, interpret finite IEEE bits as an exact
binary rational, multiply by 2^31, round and clamp to [-2^31,2^31-1]. Reject
NaN/infinity; handle negative zero as zero. WAVE valid bits are extracted before
scaling. Extensible integer containers must have zero unused low bits; v1 rejects
nonzero padding as `InvalidSamples`. This specifies conversion without host floating-point arithmetic.

For N retained pairs at constant R, output k=0..M-1, M=ceil(N*44100/R).
If R=44100 bypass filtering. Otherwise define the following fixed rational FIR
law independently for L and R, using mathematical integers:

```
A = max(R, 44100)
w(k,j) = max(0, A - abs(j*44100 - k*R))
z[k] = round_even(sum_j w(k,j)*x[clamp(j,0,N-1)] / sum_j w(k,j))
```

Sum over every integer j with positive weight, including j outside the stream
with the stated endpoint extension. Accumulate in checked signed 128-bit
arithmetic. Coefficients depend only on integer rate/phase, not a platform math
library. This is a centered triangular FIR with zero timeline delay: import
lookahead supplies future samples, and the endpoints are held. At 22050 Hz,
input `[0, 2^30]` gives four Q31 outputs `[0, 2^29, 2^30, 2^30]`.
It is a bounded baseline filter, not a claim of ideal band limitation or
losslessness for alternate rates. Changing the filter requires a new version.

Quantize z to i16 by `clamp(round_even(z/65536), -32768,32767)`, then serialize
L low byte, L high byte, R low byte, R high byte. At 44100 Hz signed i16 input
is byte-exact. Duplicate mono before serialization (filtering either one or both
identical channels must agree). Pad final FILE sector with zero pairs after
resampling/quantization. A bounded sliding window and tail buffer suffice; do
not retain the whole pre-conversion PCM stream. Whole-file counts and phase
must be invariant under all packet splits.

This establishes the disc's 44100-pair source timeline. It does not replace the
existing native 48000 Hz mixed-output grid or move host decoding into the core.
CD-DA sample holding, fader and projection remain in the existing audio path.

## Synthesized subcode `pq-position-v1`

For every resident sector produce exactly 96 packed symbols (sync symbols are
not part of `CdSector.subcode`). Use H3's format: bit 7 P, bit 6 Q, bits 5..0
R–W. R–W are zero with `synthesized/missing` provenance, not recovered CD+G.
P is 1 for a virtual pregap, for stored INDEX 00, and for POSTGAP. P is 0 for
program sectors (INDEX 01 and later), including the zero pairs that pad a final
partial audio sector. There is no end-of-file pause inserted between tracks
sharing a FILE. Stored INDEX 00 may contain sound; retain it and keep P at 1.

Construct 12 Q bytes: CONTROL/ADR (ADR=1), BCD track, BCD current index, relative
minute/second/frame, zero separator, absolute minute/second/frame, then CRC high
and low. CONTROL bits: PRE=1, DCP=2, data=4, four-channel=0. INDEX 00 counts down
as INDEX01-a; indices >=01 use a-INDEX01 (do not reset at INDEX 02). Absolute
MSF is a, with no second bias. For a virtual pregap before stored INDEX 00,
use the upcoming track/index 00 and the same countdown. POSTGAP retains the
preceding track's last index and continuing relative time, while P is one.
CRC is the CRC-16 of ECMA-130: polynomial 0x1021, initial zero, MSB first over
the first 10 bytes, then bitwise complement, transmitted high byte first. Pack
Q bits MSB first through the 96 symbols. Example Q header at track 2 AUDIO INDEX 01 a=1300 is
`01 02 01 00 00 00 00 00 17 25` before CRC (all time fields BCD).

These are synthesized position fields for this subset, not a measured gate
publication law. Lead-in TOC Q, supplied subchannels, error/erasure flags,
CD+G and Q ADR 2/3 are outside v1. Keep absence explicit. Do not invent good
physical error evidence. U-0213 still governs sync-slot/IRQ6 timing.

## Canonical fingerprint `disc-canon-v1`

Hash actual guest-visible content with SHA-256 over this exact byte stream;
integers are unsigned little-endian, no struct padding or platform `usize`:

1. ASCII `TOP-CD-CANON` followed by one NUL; u32 schema=1; u32 first absolute
   frame (0); u32 exclusive lead-out; u32 track count.
2. Tracks in number order: u8 track number; u8 CONTROL, where CONTROL is the
   PRE/DCP/data value in `0..7` (PRE=1, DCP=2, data=4), not the Q-channel
   CONTROL/ADR byte; u32 absolute start, the timeline track start (the first
   sector of that track, including a virtual pregap, so `a=0` for track 1);
   u32 INDEX01; u32 index count. For each represented index in number order:
   u8 index number, u32 absolute position. Include a synthesized INDEX 00 for
   the initial 150-sector gap and for any virtual pregap when the CUE has no
   explicit INDEX 00. An explicit INDEX 00 stays at the stored-gap start, which
   remains after a virtual PREGAP rather than moving to the virtual-pregap start.
3. u32 sector count (=lead-out-first). For each sector in absolute order:
   u8 sector kind (0=audio, 1=Mode 1), 2352 raw/PCM bytes, 96 packed symbols.

Gaps, control flags, later indices, padding and lead-out therefore affect
identity. Stored/virtual origin, container codec, source path, title, source
hash and tool versions are provenance outside this hash: equivalent WAV/FLAC
or raw/cooked inputs can share identity only if all canonical fields/bytes
agree. Keep a versioned provenance record containing encoded SHA-256, declared/
probed formats, extents, gap origins, all conversion-policy versions, effective
trim/counts, decoder/compiler/target/options/math versions and anomalies.
No normalized source names enter guest state. If provenance ever changes
guest-visible behavior, extend the canonical schema before implementation.

`CdToc::with_sectors` currently hashes only sector/subcode bytes. That digest
alone is insufficient for this contract; C1/C2 adapt the mounted descriptor
and state boundary to bind the complete fingerprint, not just reuse its name.

## Hard resident budget

**256 MiB = 268435456 bytes** is the admission ceiling for one immutable disc.
Compute it from the parsed timeline, with checked arithmetic, before the sector
allocation. WAVE/BINARY are admitted before their member payload is read.
Compressed members have unknown decoded length and use this additional C2 rule:

**Running admission, no counting decode:** before appending each decoded packet's
normalized output, compute its exact projected normalized count from the retained
input count, including pending FIR tail samples, and apply the same sector,
metadata and staging formula. Include known FILE extents, all virtual gaps and
synthesized indices; not-yet-decoded FILEs contribute no program sectors until
observed. Recheck the complete assembled timeline before final publication.
Any overrun drops the unpublished result. This is not a bitrate/STREAMINFO-based
allocation. The MPEG frame validation pass is structural, not a second decode.

Compressed output goes directly into a single sector vector in FILE order,
with at most one partial-sector tail and a bounded FIR window. Once exact lengths
are known, grow that same vector and place compressed sectors backwards into
their final timeline positions; fill WAVE/BINARY and virtual sectors afterwards.
No complete normalized byte copy is retained beside the resident sectors.
The vector's spare growth is bounded to 64 sectors inside the staging reserve.
The formula is:

- sector storage is lead-out × (2352 + 96), counting materialized virtual sectors;
- a conservative metadata bound is a fixed allowance per track, per represented
  index and per FILE (including contextual import warnings), plus the stored
  cue text. That metadata term itself must
  fit in the **4 MiB** metadata ceiling;
- the **16 MiB** staging ceiling is added in full. Those 16 MiB and 4 MiB are
  the **20 MiB** reserve. They are not a second live counter, and the 4 MiB
  ceiling is not nested inside the 16 MiB ceiling.

Over that sum, or over the 4 MiB metadata ceiling: fail closed, publish nothing,
and leave the running session untouched. This is a ceiling on one disc's
admission, not on the app's entire RSS, and not a process-wide reservation that
follows a retained disc. Cue text is size-checked before it is read. UTF-16 is
length-checked before it is converted. Both stay within 1 MiB; a failed check
does not allocate the expanded text.

Decode one FILE at a time. Bounded metadata readers must skip artwork rather
than allocate it. C2 hashes and skips all native FLAC metadata after the first
34-byte STREAMINFO, exposing only that STREAMINFO and audio to the pinned
backend (its FLAC reader otherwise retains artwork/application/cue payloads).
Require decoded FLAC packet byte lengths to cover the complete encoded audio,
including when STREAMINFO has an unknown sample count; decoder resynchronization
or an incomplete final packet must not silently shorten the result. Check FLAC
frame CRCs through the backend and enable its decoded MD5 verification when a
STREAMINFO checksum is supplied. Prefixes, skipped metadata and trailing tags
remain part of the original encoded source hash. Do not load compressed members
wholesale, mmap an unaccounted source, retain a second soundtrack or spill to a hidden runtime disk cache.
Exclude unrelated ROM/BIOS, machine RAM, render/audio output queues, the
executable/allocator baseline and OS page cache; measure total process peak RSS
separately, so a budget claim cannot masquerade as an RSS measurement.

When the metadata term is charged at its full 4 MiB ceiling, exact 2448-byte
sector storage fits at most floor((256-20)*1048576/2448)=101088 sectors. A
smaller metadata term leaves the unused part of that ceiling inside the 256 MiB
sum, so the sector term can grow by that unused amount and still cannot push
the sum over 256 MiB. 101088 sectors is under 22 min 28 s including gaps/data,
not album-length support. Four minutes of audio alone is 42336000 PCM bytes
plus 1728000 subcode bytes = 44064000 bytes (~42.02 MiB); an hour is 660960000
bytes (~630.34 MiB) including subcode, before metadata. The cap supports useful
short packs while limiting one media import to a quarter GiB; larger packs
need C3. It deliberately trades coverage for bounded first delivery.

A size declaration is a bound to validate, not permission to allocate beyond
the budget. Handle allocation failure and cancellation, drop staging promptly
on every exit and retain no decoder after successful import. Measure import
duration on generated inputs in C1/C2; R0 supplies arithmetic only.

## Errors and transactional import

| Stable category | Meaning / minimum context |
|---|---|
| `CueSyntax`, `TextEncoding`, `BoundExceeded` | CUE line/column/directive; bound and observed value |
| `UnsupportedFormat`, `UnsupportedLayout`, `DeclarationMismatch` | Declared/probed type, member, track, unsupported construct |
| `MissingMember`, `AmbiguousMember`, `UnsafePath`, `Io` | CUE and relative member; candidates or host error, operation |
| `InvalidTimeline`, `ArithmeticOverflow` | Track/index/FILE, source position and conflicting extent/count |
| `DecodeCorrupt`, `DecodeTruncated`, `InvalidTrim`, `InvalidSamples` | Member, packet/sample offset where known, effective counts/rate/channels |
| `ResidentLimit`, `AllocationFailed` | Cap limit and requested total (sectors, metadata, staging); allocation stage |
| `Cancelled`, `SourceChanged` | Stage/member; no partially prepared disc may be published |
| `IdentityMismatch`, `FirmwareMissing`, `FirmwareMismatch` | Expected/actual canonical or firmware digest/profile, before state mutation |

Invalid PCM cannot be replaced with silence. Source mutation during import
invalidates the whole staging result (hold handles, compare identity/size and
hash the bytes consumed; verify a second complete encoded hash before publishing
and fail if it changed). Once imported,
the immutable resident disc is authoritative even if the original moves.
Errors include no media bytes/dumps. Automatic discovery failure permits plain
MD with a visible attachment error; explicit attachment failure refuses the
composite request and leaves the previous session intact.

## Determinism and acceptance

State/replay/netplay identity binds the complete canonical disc, cartridge and
patch identity, actual regional BIOS hash, MD firmware, board/model/region,
clock phases/ratios and hypothesis profile. Validate before mutating live state.
One bit of decoded PCM/layout/subcode difference fails closed; matching encoded
MP3 hashes are insufficient. No lossy-audio exemption or digest tolerance.
States hold transport/cursors, held sample, fader/filter, packet/DMA and clock
continuations, never codec objects or the soundtrack itself.

**MP3 cross-platform normalization is unqualified** until a full x86-64/ARM64
byte-equality run covers pinned scalar builds, OS/math/compiler settings,
tagged/untagged CBR/VBR, mono/stereo, alternate rates, truncation and invalid tags.
Local playback is permitted with the label and fail-closed identity. A shared
canonical artifact can preserve identity but cannot qualify the MP3 decoder.
Rerun after dependency/math/normalizer changes, including same-ISA OS changes.

C1/C2 acceptance uses authored generators, not copied media: independently
calculate the worked timelines, asymmetric endian/channel patterns, cooked/raw
equivalence, Q countdown/CRC, final extents, packet-split invariant FIR counts,
WAV/FLAC equality where lossless, exact MP3 pinned expectations, cap boundaries,
allocation failure/cancellation and pre-mutation identity rejection. Fixture
reader agreement alone is insufficient. No implementation or parity tests were
performed by this documentation task.


C2 qualification and the resolved dependency/feature/license audit are recorded
in [disc-audio-qualification.md](disc-audio-qualification.md). No hardware claim
is added by this implementation. The ordinary C1 cancellation points remain;
compressed import additionally checks packet boundaries, every 64 validated
MPEG frames and the sector-placement stride. No GUI is required for qualification.
