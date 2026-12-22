---
system: md
component: "MegaSD MD+ audio timing, transitions and mixing"
question: "What are the measured command/busy latency and audio onset boundaries? Is fade completion also command completion? What happen to cursor and gain on pause, fade/resume, same-track replay and replacement play? What are volume defaults, gain law, clipping/filtering, DAC rate and FM/PSG-relative levels? Are independent CDDA and direct-WAV streams possible? What are precise loop/end sample boundaries, CUE parsing/conflicting-directive rules, pregap handling and `$1B` overrides?"
impact: high
impact_note: determinism, music synchronization, fades and effects mix
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0532 — MegaSD MD+ audio timing, transitions and mixing

- System: `md`
- Component: MegaSD MD+ audio and command timing
- Impact: **high** — determinism, music synchronization, fades and effects mix

## Question

What are the measured command/busy latency and audio onset boundaries? Is fade
completion also command completion? What happen to cursor and gain on pause,
fade/resume, same-track replay and replacement play? What are volume defaults,
gain law, clipping/filtering, DAC rate and FM/PSG-relative levels? Are independent
CDDA and direct-WAV streams possible? What are precise loop/end sample boundaries,
CUE parsing/conflicting-directive rules, pregap handling and `$1B` overrides?

## Why it matters

Instant command completion, host-timed playback or guessed gain/loop rules can
pass a game smoke test while breaking synchronization, replay and savestates.

## What the references say

See `crates/top-cart/src/megasd.rs` keys D/U/S/C/A.
D pp. 3–7 (`official`) defines fade duration in 75 audio sectors per second,
playback status 0/1, busy high-byte polling, sector loop units, direct-WAV
sample loop units and 44.1 kHz/16-bit/stereo input. It gives no cycle counts,
fade curve or analog mix transfer function. U's volume options (`official`)
default CDDA/PCM to 80% and warn higher values may distort; this does not set
an MD+ command-register reset value. C/S (`single-source`) use pause as stop;
S uses a 150-sector fade. A (`single-source`) is an unverified WAV/SFX experiment
whose author lacked hardware, not evidence for simultaneous streams. The
questions above remain `unknown`.

## How it could be settled

Use original tones/impulses and a self-written command ROM on named firmware;
capture guest timestamps alongside cartridge/console audio and bus traces.
Measure onset, end/loop, status/busy, gain steps, fade envelopes and resume
cursor. Repeat for PAL/NTSC, CUE directives and direct WAV. Preserve captures
outside the repo, identifying them by hash.

## Current implementation choice

P1 introduced no playback implementation or timing default. P2 registered its
provisional command/reset model below. P3 now extends it with the PCM and mixer
hypotheses listed at the end of this entry.

P1 host import now supports the documented loop directives, while refusing
repeated or noncanonical directives, invalid offsets, explicit gaps, extra
indices and flags. These refusals do not resolve the hardware questions above;
see [MD+ pack import policy](../../crates/top-content/src/disc/mdplus.rs). No timing,
mixing or playback hypothesis is introduced.

P2 uses [HACK-0020](../hacks/HACK-0020-megasd-command-model.md) for a finite
384-master-cycle command interval, reset and parameter/error policy. Fade is
only saved playback intent in this milestone; P3 must add PCM progress. The
API `MdPlusLoop::resolve_sectors` explicitly takes/returns sector offsets.
Whether CUE overrides apply to sample-offset `$1F` is **unspecified**, just as
for `$1B`; `$1F` remains an unsupported capability. No sample-to-sector
conversion or override is inferred. No hardware timing gap is resolved here.

HACK-0020 provisionally makes `$14` resume cancel any in-progress fade, even
when already playing. It separately makes `$15` volume cancel any in-progress
fade and apply the requested volume. Neither cancellation rule is verified
firmware behavior. Fade-out has an implicit zero-volume destination; state
stores duration, starting volume and start edge rather than a constant target.

P3 implements the HACK-0020 provisional PCM policies: linear register/255 gain,
linear N/75-second fade to cursor-preserving pause, retained register gain on
resume, zero extra onset delay, zero-gap loops and a zero-order hold onto the
48 kHz mix grid. The mix gain is 80/100 linear amplitude relative to signed-16
expansion full scale. These choices do not measure or resolve any hardware
uncertainty above; their constants, rounding, migration policy and replacement
measurements are recorded in HACK-0020. PCM position and phase advance only
against exact emulated NTSC/PAL tick rates, independently of host audio buffers.
