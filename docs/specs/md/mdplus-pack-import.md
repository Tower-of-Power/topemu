<!-- SPDX-License-Identifier: MPL-2.0 -->
# MD+ P1 pack import contract

Implementation of the documented input subset in
[megasd-mdplus.md §3](megasd-mdplus.md#3-audio-source-track-lookup-and-soundpack-layout).
This describes host import policy, not additional hardware evidence.

`top_content::import_mdplus_cue(path, &ImportOptions)` returns an immutable
`MdPlusPack`. It uses C1's CUE grammar, bounded member resolution, declaration
checks, source-change checks, canonical PCM storage and admission budget.
`import_cue` remains the MSU-MD/Mega CD entry point; its REM tags remain inert.
No device selection, playback, session attachment or UI is implemented here.

The supported subset is plain AUDIO tracks with INDEX 01 only: WAV members
at 44,100 Hz, signed 16-bit stereo, or one monolithic BINARY CDDA member.
BINARY remains raw as declared, including a WAVE-looking header, following
C1's AUDIO-only declaration rule. WAV must actually be PCM; native FLAC
masquerading as WAVE is refused. MP3, FLAC and OGG are refused, with no silent
transcoding. C1 final-sector zero padding remains part of canonical PCM.

The accepted MD+ extensions are uppercase `REM LOOP`, `REM LOOP n` with a
nonnegative decimal sector offset, and `REM NOLOOP`, after TRACK. They may
precede or follow INDEX 01. `MdPlusLoop::resolve_sectors` gives the CUE setting
precedence over a track-play command. Absence of a directive is `Inherit`;
`REM LOOP` forces offset zero. This method does not define sector-range `$1B`
interaction. Firmware selection and command timing belong to later phases.

Fail-closed boundaries:

- U-0532: repeated directives (even identical), alternate case/internal spacing,
  quoted directives, missing TRACK, malformed/out-of-range offsets, additional
  indices, explicit gaps, flags and data tracks are refused. Ordinary C1
  indentation, trailing whitespace and line endings are still accepted.
- U-0533 / spec §3: per-track BIN and mixed BIN/WAV sets are refused because
  their acceptance by MegaSD is unconfirmed. Multiple WAV members are supported.
- The C1 initial virtual 150-sector gap is a storage coordinate convention,
  excluded from every track's program extent; this does not assert MegaSD
  pregap playback behavior. Explicit pregap/index interactions remain refused.

`MdPlusPack::toc()` exposes the shared immutable `CdToc` allocation. Each
sector's `raw` field is interleaved signed 16-bit little-endian stereo PCM;
MD+ does not consume its synthesized CD subcode. `tracks()` returns
`MdPlusTrack` metadata: CUE number, absolute start in sectors and stereo sample
pairs, padded program length in both units, loop mode/offset, CUE provenance
and SHA-256 of program PCM bytes. `manifest()` exposes source hashes and C1
provenance for the host. No codec or open descriptor survives import.

`fingerprint()` is SHA-256 of `mdplus-pack-v1\0`, the 32-byte C1 canonical disc
fingerprint, then each track's one-byte number, one-byte loop tag (0 inherit,
1 loop, 2 no-loop), and little-endian u32 offset (zero unless loop). Thus loop
changes affect identity; paths and irrelevant comments do not. Per-track PCM
hashes exclude subcode and metadata. `into_parts()` transfers `CdToc`, boxed
track metadata and the MD+ fingerprint for P2/P3 composition. `top-core` must
receive/project the immutable metadata through its own API in that later work;
it must not depend on `top-content`. The `CdToc` fingerprint remains C1's;
MD+ session identity must bind the separately returned MD+ fingerprint.

The same 256 MiB admission ceiling, 16 MiB staging allowance and 4 MiB metadata
ceiling apply as MSU-MD. There is one resident soundtrack allocation, with no
second PCM copy. Additional MD+ metadata fits inside the conservative C1
256-byte per-track allowance (manifest plus MD+ track records); indices and
text have their separate existing allowances. Cap errors explicitly refuse the
pack. Oversized files can be rejected from metadata before reading PCM.

Tests use generated asymmetric stereo square tones, plus sparse files for
admission refusal. The C1 regression golden binds canonical fingerprint,
media digest, all sector bytes and all subcode bytes for WAV and raw-as-declared
BINARY, including ignored conflicting loop comments. It is run against the
pre-P1 source and this importer. No commercial content or corpus was inspected.

## P2 cartridge boundary

P2 explicitly selects `top_cart::Board::megasd = Some(megasd::Config)` on a
linear board; the older `md_plus` transport flag is separate and cannot be
combined with this profile. It is never inferred from a ROM/header or routed
through Mode 1/MSU-MD. Project `MdPlusTrack` into a CUE-number-indexed slice of
`megasd::Track` (holes are zero-length entries), bind that immutable projection
with `Config::with_tracks`, and call `install_megasd_tracks` before running.
`Track::start_sector` is copied without rebasing from `MdPlusTrack::start_sector`:
sector zero is the beginning of C1's resident timeline, including the initial
virtual 150-sector pregap. Track 1 normally starts at 150. `$1B` range and loop
sectors use that same origin when compared with track extents.
The configuration binds the pack fingerprint and projection digest; the existing
machine identity binds ROM bytes. There is no host import dependency in core.

`Cartridge::megasd_state` (also exposed on `System<Md>`) reports command intent
and sticky unsupported-capability/invalid-request/busy-write diagnostics.
`tracks_not_installed` explicitly reports a bound but absent track projection;
failed play requests increment `invalid_requests` alongside this status. It is
recomputed from the actual immutable attachment on construction, reset, install
and savestate load; a saved false value cannot hide an absent attachment in a
fresh machine. Reinstall the matching projection to clear it.
`advance_to` and `next_output_change` use emulated reference ticks. State
includes pending command parameters and its completion edge, shared data,
selection, absolute sector range/loop, CUE provenance, playing/paused/ended tag,
volume and requested fade duration (implicit zero destination), starting volume
and emulated start edge. P3 adds a PCM cursor/fraction and
progresses end/loop/fade state; P2 performs no audio progression or mixing.

CART File chunk v3 appends this state. CART v2's frozen layout and reset-payload
fixture are retained; its migration preserves all prior fields with MD+ absent.
The enclosing MD/CD/32X File chunks remain separate and retain their versions.
Positional images still require an exact matching schema. Provisional behavior
is HACK-0020, not additional hardware evidence.

## P3 resident playback boundary

`System<Md>::install_megasd_audio(toc, tracks)` consumes the resident `CdToc`
from P1 and its projected immutable metadata without copying the sector storage.
It checks the canonical MD+ pack fingerprint against the explicit board and
checks extents against resident audio. No codec or file object enters the core.
A matching attachment must be installed before loading a PCM savestate; a
command-only P2 state may still be inspected without it.

CART v4 appends the clocked cursor to the MD+ state and retains frozen v3/v2
layouts and migrations. Cursor position is an absolute stereo sample-pair index
in the same resident timeline; sector and within-sector sample are derived
without loss. Phase is a remainder over the exact MD reference tick frequency.
End, loop and fade transitions are device deadlines, independent of the host
mix grid. The source is projected onto `MdMixer` as expansion PCM under the
HACK-0020 gain/hold policy. No native FM/PSG timing is changed.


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
