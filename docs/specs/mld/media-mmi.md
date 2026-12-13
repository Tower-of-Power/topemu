<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega LD / Mixed Media Image (MMI)

- System / chip: `mld` / Mixed Media Image (MMI)
- Status: draft (M-MLD R1, reference 791)

**Provenance.** Stage 1 under [clean room](../../process/CLEAN-ROOM.md).
I read reference source and will never implement any M-MLD component.

## Claims, citations and confidence

[Pin](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98)
means `ref: ares@99a40a48677075c4b6b120ef69c656fe48fbed98`.
Ranges are inclusive. Each pin citation assigns **single-source (ares)**
to its paragraph or table, including derived examples, unless marked otherwise.
P0 gives the manual links and comparison sources.
Plan rules are project
choices. No new hardware measurements or retail runs.

R = pin `ares/md/mcd/megald.cpp`, D = `ares/md/mcd/cdd.cpp`,
M = `nall/nall/decode/mmi.hpp`, Z = `nall/nall/decode/zip.hpp`,
C = `nall/nall/vfs/cdrom.hpp`, Q = `thirdparty/qon/qon.h`,
P = `thirdparty/qon/qoi2.h`, L = `mia/medium/mega-ld.cpp`.
These describe a file format and one reader. **Profile** below marks
admission, diagnostics and identity decisions for plan D3/D4 and C2,
not claims about all released images.

## Behaviour

### 1. Archive and sides

Z:11–81,86–170,178–205, M:9–105,120–155, L:7–62, R:14–86.
An `.mmi` is a ZIP archive, including ZIP64 for large sizes and offsets.
The root member `MediaInfo.json` describes the set. ZIP member lookup
in the pin ignores case. It can extract stored or deflated members.
RawVideo **must be stored**, permitting random access inside QON.
No separate manifest or index file is needed.

| JSON scope | Fields and meaning |
|---|---|
| Root | `name` title, `catalogId` optional label, `system` selector, `regionCode` region hint and nonempty `media` array |
| Each medium | `name` selection key, `type` (LD for LaserDisc), `format` ending in CLV selects CLV, numeric `sequenceNo`, `volumeNo`, `sideNo`, descriptive `physicalType`, `masterReference` and array `streams` |
| Each stream | `name`, `type`, `file` (archive member), `format`, `channels` and, for video, integer picture counts `framesInLeadInRegion`, `framesInActiveRegion`, `framesInLeadOutRegion` |

Sort numerically by increasing `sequenceNo`. The pin selects the named
entry, falling back to the first. Its drive classifies LD from the
**first** entry's type even when another provides the selected format
and side number (R:22–51, D:538–563). The loader accepts `MegaLD`, `LD`,
`MegaCD` and `CD`. For `MegaCD`, J/U can select the corresponding region.
The loader does not establish guest recognition (L:7–51,
[bridge §5](pac-bridge.md)).

**Manifest parsing** (single-source (ares), M:20–30,45–56,102–104,
pin `nall/nall/string/markup/json.hpp:136–164,173–178`,
`nall/nall/string/markup/node.hpp:68–71`). The pin converts both JSON
numbers and quoted digits through text, so `1` and `"1"` sort alike.
It tests the trimmed medium format for a case-sensitive `CLV` suffix
and otherwise selects CAV (R:43–49, pin
`nall/nall/string/compare.hpp:48–55`). It reads stream `format` and
`channels` but selects streams by type and name and takes the picture
channel count from QON (M:20–30, L:54–60, R:36–51,73–92).

**Profile.** Use one unique sequence and unambiguous name per side,
retain volume and side separately, and select the first only when no
side was requested. Reject ambiguous identities and mixed CD/LD sets.
Require `sequenceNo`, `volumeNo` and `sideNo` as unsigned decimal JSON
integer tokens in 0…2,147,483,647. Reject strings, signs, fractions
and exponents. The LD medium `format` may have any prefix, including
none, followed by exactly `CAV` or `CLV` after trimming. Both
`NTSC-CAV` and `NTSC-CLV` qualify. The prefix has no timing effect.

**Profile.** Stream `format` and `channels` are optional declarations.
If present, require these exact case-sensitive strings and JSON
integers. Validate the actual data even when both are omitted.

| Stream type | `format` | `channels` |
|---|---|---|
| `RawVideo` | `"QON"` | Must match the QON header (3 or 4) |
| `RawAudio` | `"PCM"` | 2 |
| `Redbook` | `"CUE"` | 2, including mixed data/audio layouts |

A Mega LD side has one stream each of types `RawVideo`, `RawAudio` and
`Redbook`. The latter must also have name `DigitalAudio` because L:54–60
publishes by name and R:36–55 opens by type. Treat plain CD metadata
as a separate digital-only experiment. No claim of support for
analog-only movies, NEC `LDROM2`,
raw RF, TBC, bare CUE or a derivative conversion format (plan D3,
P0 §§4–5). No retail sample establishes additional mandatory spellings
for descriptive fields (U-0870).

### 2. QON and independent pictures

**Byte layout** (Q:17–36,56–107,138–192, R:73–117,2801–2828).
All multibyte integers are unsigned little-endian. Offsets below
are bytes from the start of the uncompressed video member.

| Offset | Width | Meaning |
|---|---|---|
| 0 | 4 | ASCII `qon1` |
| 4, 8 | 4 each | Width and height |
| 12, 13 | 1 each | Channels 3 or 4, colour space 0 sRGB or 1 linear |
| 14 | 2 | Flags, bit 0 interframe, bit 1 loop |
| 16, 20 | 4 each | Picture count N > 0 and duration of **one picture** in microseconds |
| 24 | 8 × N | Index in presentation order, low 48 bits offset, high 16 bits picture flags |
| 24 + 8N | variable | Base for all index offsets. Each points to a four-byte length followed by that many QOI2 payload bytes. |

N equals the sum of lead-in, active and lead-out counts in that order
(**profile**). Require active > 0. Region indices start at zero. Reject
interframe dependency at file or picture level (picture flag 8000 hex).
The header supplies dimensions for every picture. No per-picture
`qoi2` header, alpha blend, previous frame or ordinary QOI trailer.
Offset 20 is independent of N (Q:28–36,130–133,156–165). At 30000/1001
pictures/s, a 35-picture fixture can use 33,367 µs, the rounded period
of one picture. Duration and loop metadata do not retime or loop the player. See
[drive §2](ld-drive.md) for positional lookup (R:83–117,2494–2523,
2801–2828, P:60–70,437–468,531–553).

**QOI2 codebook** (P:32–39,107–126,437–553). Each picture starts with
previous RGBA (0,0,0,255) and 64 transparent-black slots. Emit in row
order, left to right with no row reset. For every emitted colour the
slot is (3R + 5G + 7B + 11A) modulo 64 and holds that RGBA, including
each literal in a block. Channel arithmetic wraps modulo 256. Preserve
alpha unless replaced, including for the hash. Deliver RGB24.

**Initial run** (single-source (ares), P:118,437–441,464–478,506–507,
524–532). Both repeat opcodes write the slot on the first pixel of
the run. Further repeats leave it unchanged. Thus a run at pixel zero
stores opaque black in slot 53 (hex `35`). In a four-pixel payload
`C0 35 FC 01 00 00 38`, the index read retains alpha 255, so the
literal hashes to slot 56 (hex `38`). The last pixel is RGB (1,0,0).

| First byte, hex | Following bytes | Pixels |
|---|---|---|
| 00–3F | None | One colour from the numbered slot |
| 40–7F except 6A | None | One delta from previous. Low six bits give three 2-bit values in R,G,B order, each biased by 2 (−2…1). |
| 6A | R,G,B,A | One replacement including alpha |
| 80–BF | Two nibbles in one byte | Green delta = low six bits minus 32. Red and blue deltas are green delta plus high and low nibble respectively, each nibble biased by 8. |
| C0–DF | None | Repeat previous 1 + low five bits times |
| E0–FB | None | Repeat previous (2 + low five bits) × 32 times, 64…928 |
| FC–FF | 1…4 RGB triples | Emit 1 + low two bits literal colours |

**Raster** (R:3181–3187, pin `ares/md/mcd/mcd.hpp:469–478` and
[MiSTer converter](https://github.com/MukiEX/MegaCD_MiSTer/blob/1d812165429f7914c734f17ce4e3c947e668225a/tools/mmidsc/src/main.c#L61-L85),
**single-source** per reader). The full raster is 910 × 525, 477,750 pixels,
1,433,250 RGB bytes. Retain the full coded rows for VBI. First field
starts at row 0, second at 263. Only [display](overlay-audio.md) drops
the first 118 columns, leaving 792. No alternating-row deinterleave.

**Profile.** Admit coded widths 1…910 and heights 1…525. Only the
full 910 × 525 raster qualifies for VBI extraction and the display
geometry above. Smaller rasters such as 160 × 120 qualify for reader
and codec tests with the explicit no-VBI result in §4. Validate their
complete picture payloads against the coded dimensions.

### 3. Digital and analog alignment

**Digital** (C:33–40,110–180,194–260,367–430, D:176–188,302–326,
538–563). `Redbook.file` identifies a CUE in the ZIP. Resolve each
BINARY file from the CUE's archive directory. This is the digital
channel even for a data track. Preserve track order, control, index
boundaries and virtual versus stored gaps. The pin expands cooked
Mode 1, retains 2,352-byte raw sectors or stereo PCM, and synthesizes
96 bytes of subcode per sector. Its matching CUE-stem `.sub` overlays
channel-major P–W bytes from LBA 0, then `.sbi` can patch Q. Do not
confuse that byte layout with 96 packed symbols.

**Profile.** Use [CUE grammar, sectors and subcode](../../../crates/top-content/src/disc/mod.rs)
for BINARY AUDIO, MODE1/2352 and MODE1/2048 and
[streaming media](../../../crates/top-content/src/disc/stream.rs) for large members. CUE times
are file-relative. Only the session adds the 150-sector origin offset.
Convert supported subcode overlays to canonical symbols before hashing
or delivery. Diagnose unsupported overlays explicitly. Never consult
external siblings. A full-length BIN over 256 MiB is admissible.
Neither ZIP offsets nor the virtual 7,500-sector lead-in in C:114–116,
167,227 belongs in an ABA-based analog address.

**RawAudio** (R:57–71, pin `ares/md/mcd/mcd.hpp:473–478`, D:176–190,
233–240). Headerless signed 16-bit little-endian L then R, 44,100
pairs/s. Let B be the number of **video** lead-in pictures. The first
active analog pair is at index

    skip = floor(B × 44100 × 1001 / 30000)

At address (ABA a, pair j) the byte offset is 4 × (skip + 588a + j),
0 ≤ j < 588. Truncate once for the entire lead-in. B=3 gives 4,414,
not 4,413. This is a mapping, separate from the pin's post-advance
analog sampling order in [audio §5](overlay-audio.md). Do not align
to LBA zero or infer an integral pair count per picture.

**Normalized extent** ([ADR-0017](../../adr/0017-mega-ld-composition.md#immutable-inputs-and-picture-access),
profile). The raw lead-in precedes the playable origin. Keep its bytes
in the source digest but declare silence for requests before ABA 0.
For T complete raw pairs, require T ≥ skip and let A = T − skip.
The normalized extent starts at pair zero and contains ceil(A/588)
groups. Copy A pairs beginning at skip. Declare just the remaining
0…587 pairs in the final group silent. Each group has 96 zero subcode
bytes. Bind the origin, real pair count and padding. No other hole
or failed read authorizes synthesized sound. For example, 589 pairs
after skip give two groups with 587 silent pairs at the tail.

### 4. Picture → VBI table

**Profile.** Use 910 × 525 fixtures for VBI extraction. For any smaller
admitted raster, skip the row search entirely, even if all four rows
exist. Return **no VBI** for each picture. Record an explicit absence
for each field (valid false, code 0, stop false). Include both entries in the
§5 digest. Never scale the row numbers or infer a stop from compact
markers. The pin uses fixed lines and a 525-line time base even though
QON carries its own dimensions (single-source (ares), R:89–92,126–143,
2766–2777,2971–2974, pin `ares/md/mcd/mcd.hpp:469–478`).

R:119–143,2755–2798,2950–3016, plan C2b. On the full raster use **one-based** lines
16 then 17 for field A, 279 then 280 for B (array rows 15/16 and
278/279). Work on the uncropped decoded RGB picture. Record a 24-bit
code per field or zero if none. Retain the field identity, validity
and whether the accepted code is a stop. For each field the secondary row is
used only if the primary returns zero. A valid non-stop primary masks
a secondary stop.

- At width W, a 2 µs cell spans c = W × 525 × (30000/1001) × 2/1000000
  samples, about 28.636 at W=910. Find the smallest x in
  [floor(0.15W), floor(0.25W)) such that pixels x…x+floor(c/4)−1 all
  have every channel ≥128. The window may extend past the upper bound.
  At W=910, x=136…226 and the last candidate covers pixels 226…232.
  If no candidate qualifies return zero. The origin is x − floor(c/2).
- For bit i = 0…23 sample at origin plus floor((i + ¼)c) and
  floor((i + ¾)c). Each is high only if all channels are ≥192.
  Equal levels invalidate the row. Low then high is 1, high then low
  is 0, most significant bit first. Use the first candidate only.
  The pin expects a rising key but does not separately validate bit 23.
- Preserve both results in QON order including non-active regions.
  A CAV `$82CFFF` in either selected row can stop the drive subject
  to [drive §4](ld-drive.md). Do not test just the visible field,
  gate extraction on playback or replace an invalid row with its
  neighbour in time.

### 5. Validation and identity

**Profile, plan C2a/C2b and A1.** Fail before accepting a malformed
side. Keep the error category and include side, stream, member, offset
or picture number and expected versus observed values as applicable.
The categories describe observable failures, not prescribed API names.

| Category | Reject |
|---|---|
| Archive / member | Invalid ZIP64 bounds, conflicting local and directory metadata, encryption, unsupported compression, bad CRC on a referenced member, ambiguous names including case collisions, unsafe paths or missing references |
| Manifest / side | Missing or malformed root JSON, duplicate keys, wrong system, absent or ambiguous sides, invalid types, negative or overflowing counts |
| Unsupported stream | Unknown stream type (report spelling), ambiguous roles, compressed RawVideo, unsupported format, channels or interframe dependency |
| Video index | Bad magic or dimensions, region sum mismatch, truncated index, invalid flags, overflowing or out-of-member length/offset, overlapping records |
| Picture data | Truncated literal or delta, run past final pixel, incomplete raster or trailing payload. Absence of a VBI code is valid. |
| Audio extent | Misaligned stereo length, missing lead-in, or normalized groups short of the playable digital interval after the declared final padding |
| Digital layout | Invalid CUE/index or gap, unsupported overlay, unavailable extent, incompatible track size. Preserve underlying disc diagnostic. |
| Identity mismatch | Any required side or input digest differs on rebind |

Use checked wide arithmetic before allocation or access, including
24 + 8N, the 48-bit relative offsets and full records. Support stored
members throughout. The pin also accepts deflated audio, BIN and text
(Z:178–205, C:200–211, R:61–71). Distinguish unsupported compression
from bad data.

**Auxiliary members.** The pin looks up members by name (single-source
(ares), Z:26–33,166–175, M:62–72, R:61–80, C:33–40,171–172,200–211).
**Profile.** Allow unreferenced ZIP entries, including a stored pad
that places a stream beyond 4 GiB. Apply archive structure, method,
encryption, path and collision checks to every entry. Only read,
CRC-check and hash payloads for the manifest and members used by any
side, including CUE dependencies and matching subcode overlays. Adding
or moving unused padding cannot change side identity. An unknown
stream declared in the manifest still fails validation.

**Profile.** Fold ASCII letters only when looking up ZIP member names
and checking collisions. Before staging payloads, cap a side's sum of
uncompressed CUE BINARY lengths at `(450000 − 150 − 1) × 2352` bytes
and cap RawAudio at `4 × (skip + 450000 × 588)` bytes, where `skip`
is the lead-in pair count from §3. These limits apply to the declared
lengths for both stored and deflated members.

**Coverage.** The pin indexes the three regions independently of the
digital TOC and clamps picture lookup in lead-out (single-source
(ares), R:95–117,2584–2596,2801–2813). **Profile.** Require RawAudio
coverage as above. `framesInActiveRegion` need only be positive and
satisfy the §2 region sum. It need not span the digital duration or
align with the last sector. A 3 + 30 + 2 picture side may accompany
a 30-minute digital extent. Beyond active video, use [drive §2](ld-drive.md)
to select lead-out, holding its last picture or returning no picture
if lead-out is empty.

**Side identity inputs** (plan D4/A1, [disc-canon-v1](../../../crates/top-content/src/disc/mod.rs)).
Bind the ordered sequence/volume/side, medium type, CAV/CLV and region
counts, stream lengths and analog alignment to the following SHA-256
digests under [ADR-0017](../../adr/0017-mega-ld-composition.md#identity-state-and-replay):

1. Canonical digital TOC, sectors and effective subcode (`disc-canon-v1`)
   plus the media digest over each raw sector followed by packed subcode.
2. Complete uncompressed RawAudio member, including skipped material,
   plus normalized `mld-analog-v1` identity and the digest over each
   normalized group followed by its zero subcode, including tail silence.
3. Complete stored QON member, including header, index and VBI rows.
4. Versioned VBI table in picture order, first field then second, with
   validity, code and stop status for each. Include absent entries and
   retain extraction version even if two tables happen to agree. The
   `mld-vbi-v1` SHA-256 input begins with the domain string, then a u64
   little-endian picture count, then two seven-byte entries per picture
   in field A, field B order. An entry contains `[field, valid, code
   u32 LE, stop]`. A and B encode as 0 and 1, and booleans encode as
   0 or 1. Prefix the domain string, the picture count and each entry
   with its byte length as a u64 little-endian integer.

Keep the manifest and source-member hashes for provenance. A filename,
catalogue label, ZIP CRC or digital digest alone cannot identify the
playback inputs. Use ordered side identities for the set. The enclosing
state identity and serialization belong to A1.

## Divergences

The pin falls back on a missing side name and may return early from
video setup or tolerate surplus index entries (R:22–26,73–117).
The profile diagnoses those conditions. A metadata-only LD without
digital content does not survive initial connection (pin
`ares/md/mcd/mcd.cpp:78–97`). P0 §5 found no verified complete public
RF-to-MMI workflow. Format acceptance alone cannot validate a capture.

## Open questions

- [U-0870](../../unknowns/U-0870-mld-media.md) — retail layouts, field
  and audio alignment, VBI and independent capture qualification

## Test expectations

**Single-source (ares), §§1–4, plan C2.** Independently author two sides
in reverse JSON sequence order, with CAV and CLV markers, a nested CUE,
stereo ramps and distinct fields. Check all seven opcode classes,
multi-literal slot reuse, first/last picture of each region, B=3,
ABA 0 and 150, the pair 587 rollover, malformed primary with valid
fallback, conflicting valid codes and a second-field-only stop. Include
a ZIP64 member offset above 4 GiB and a full digital extent.

**Profile, §5.** Mutate each error category independently. Swap only
analog, QON or effective subcode and require identity mismatch. Reorder
ZIP entries without changing selected content and retain the same
side digests. Report indexing time separately from playback.
