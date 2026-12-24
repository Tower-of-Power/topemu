<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0030 — Pixel codes and source identity

- Status: Accepted as implemented, 2026-12-24, by [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md)
- Date: 2026-12-20
- Deciders: Project owner or delegated orchestrator
- Scope: Native pixel codes and source identity. Amends ADR-0005 §3.1 and ADR-0026.

## Decision

Keep a four-byte native sample. CLIO already supplies all 24 RGB bits
at the digital tap. Red bit 2 occupies the legacy blank position and
red bits 3–6 overlap source-specific attributes. The field or line
source selects the layout before a consumer reads any attributes.

| Bits | Legacy sources | RGB888 |
| --- | --- | --- |
| 0–23 | Native code, gain, bit 18 blank and source-specific flags | R in 23–16, G in 15–8, B in 7–0 |
| 24–30 | Source tag where present | Required source tag |
| 31 | Zero | Blank |

The tag expands from four bits to seven. This leaves 113 values from
15 through 127. Keep the shared `repr(u8)` namespace, including audio
IDs 8, 11 and 13. Compacting around those holes would renumber recorded
video sources. VID2 writes each line source and select pass as a byte.
New sources must classify their format in `SourceId::uses_rgb888`.
Seven tag bits leave the one attribute required at this RGB tap.
A six-bit tag would halve capacity for a second flag with no current use.
A source requiring more than 24 data bits or additional RGB attributes
needs a new layout decision before implementation.

Use `pixel_tag` to pack and `source_tag` to read an embedded tag.
The 32X mux carries MD and MARS tags on mixed dots. On SMS, GG and TI
the tag can be zero and the field supplies identity. A palette attribution
word is auxiliary data. Neither case permits guessing a format from a tag.
Use `is_blank(source)` on valid samples. RGB extraction checks the format
and exact tag and rejects nonzero payloads on blank. A zeroed arena slot
is invalid for CLIO. Its driven black is `0x0e000000` and both NULL and
raster blank are `0x8e000000`. Presentation maps both to black.
When wiring 3DO into the session, dispatch on the field source before
entering the legacy video or sealed paths. Their bit 18 checks would
mistake red data for blanking. Use CLIO's `pixel_to_rgb8` instead.

## Storage and integrity

A 64-byte cache line holds 16 words. A u64 or an eight-byte structured
sample would halve this to eight and double a 220,000-dot arena from
880,000 to 1,760,000 bytes. Each full copy would read and write twice
as many bytes. These are storage costs, not timing measurements.
A separate tag plane would add a second borrowed buffer and require
matching bounds, split and merge handling in every sink and layer tap.
`FieldWriter` keeps its contiguous copy, coalescing and short-arena
behaviour. ADR-0005 §7 still compares full words on recomposition.

ADR-0005 §6 still hashes each complete code as a big-endian u32.
The VID2 writer, composition streams and existing 8/16-bit codes are
unchanged. The proposed CLIO zero-high-byte fixture changes before
session recording support. Its digest now distinguishes blank from
driven black. No projection or VID3 is required. The CLIO continuation
stores pipeline state, not these output words. GB's saved last pixel,
SNES staging, NESV v1 and released state identities retain their layouts.

## Consumer audit and gates

| Path | Contract |
| --- | --- |
| Session MARS presentation and 32X winners | Read all seven tag bits. Check the mixed stream and both layer rasters for clear high nibbles and preserve select runs. |
| VDP render, MD PBC, SMS adapter, 32X scanout and its support tests | Legacy bit 18 and source-local flags remain valid. |
| Session video, sealed, MARS, GB pair, A2600 presentation and core GB SGB | Source-specific legacy blank checks stay local. |
| GB PPU, TIA, Lynx, NES and SNES | Check emitted high nibbles and match independent SNES constants to the bus. |
| Host API, graphics and layer taps | Borrowed words, resolved surfaces and host u32 identities need no conversion. |
| top-run, top-bench, md-bench and compat-sweep | Arena sizes, raw 32X hashes and SMS-only payload masks remain valid. |
| CLIO VDLP and presenter | Check every red byte in the bus codec, tagged VID2 bytes, wrong tags, merged spans, blanking and restore. |
