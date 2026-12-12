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

**Profile.** Use one unique sequence and unambiguous name per side,
retain volume and side separately, and select the first only when no
side was requested. Reject ambiguous identities and mixed CD/LD sets.
A Mega LD side has one stream each of types `RawVideo`, `RawAudio` and
`Redbook`. The latter must also have name `DigitalAudio` because L:54–60
publishes by name and R:36–55 opens by type. Require explicit CAV or
CLV suffix for LD. Treat plain CD metadata as a separate digital-only
experiment. No claim of support for analog-only movies, NEC `LDROM2`,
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
| 16, 20 | 4 each | Picture count N > 0 and duration in microseconds |
| 24 | 8 × N | Index in presentation order, low 48 bits offset, high 16 bits picture flags |
| 24 + 8N | variable | Base for all index offsets. Each points to a four-byte length followed by that many QOI2 payload bytes. |

N equals the sum of lead-in, active and lead-out counts in that order
(**profile**). Require active > 0. Region indices start at zero. Reject
interframe dependency at file or picture level (picture flag 8000 hex).
The header supplies dimensions for every picture. No per-picture
`qoi2` header, alpha blend, previous frame or ordinary QOI trailer.
Duration and loop metadata do not retime or loop the player. See
[drive §2](ld-drive.md) for positional lookup (R:83–117,2494–2523,
2801–2828, P:60–70,437–468,531–553).

**QOI2 codebook** (P:32–39,107–126,437–553). Each picture starts with
previous RGBA (0,0,0,255) and 64 transparent-black slots. Emit in row
order, left to right with no row reset. For every emitted colour the
slot is (3R + 5G + 7B + 11A) modulo 64 and holds that RGBA, including
each literal in a block. Channel arithmetic wraps modulo 256. Preserve
alpha unless replaced, including for the hash. Deliver RGB24.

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
**single-source** per reader). Profile uses 910 × 525, 477,750 pixels,
1,433,250 RGB bytes. Retain the full coded rows for VBI. First field
starts at row 0, second at 263. Only [display](overlay-audio.md) drops
the first 118 columns, leaving 792. No alternating-row deinterleave.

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

**Profile.** Use [CUE grammar, sectors and subcode](../mcd/disc-content.md)
for BINARY AUDIO, MODE1/2352 and MODE1/2048 and
[streaming media](../mcd/disc-media.md) for large members. CUE times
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

**Normalized extent** (ADR-0017,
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

R:119–143,2755–2798,2950–3016, plan C2b. Use **one-based** lines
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
| Archive / member | Invalid ZIP64 bounds, conflicting local and directory metadata, encryption, unsupported compression, bad CRC, ambiguous names including case collisions, unsafe paths or missing references |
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
from bad data. Bounds and coverage are profile checks. Do not demand
integer alignment of the last picture and the last digital sector.

**Side identity inputs** (plan D4/A1, [disc-canon-v1](../mcd/disc-content.md#canonical-fingerprint-disc-canon-v1)).
Bind the ordered sequence/volume/side, medium type, CAV/CLV and region
counts, stream lengths and analog alignment to the following SHA-256
digests under ADR-0017:

1. Canonical digital TOC, sectors and effective subcode (`disc-canon-v1`)
   plus the media digest over each raw sector followed by packed subcode.
2. Complete uncompressed RawAudio member, including skipped material,
   plus normalized `mld-analog-v1` identity and the digest over each
   normalized group followed by its zero subcode, including tail silence.
3. Complete stored QON member, including header, index and VBI rows.
4. Versioned VBI table in picture order, first field then second, with
   validity, code and stop status for each. Include absent entries and
   retain extraction version even if two tables happen to agree.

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
