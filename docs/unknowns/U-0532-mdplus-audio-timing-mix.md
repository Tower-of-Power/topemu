---
system: md
component: "MegaSD MD+ audio timing, transitions and mixing"
question: "How long do commands take, and do onset, loops, fades and mix level match the emulator-derived contract?"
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

See the references in `crates/top-cart/src/megasd.rs`: D is [1], U [2], S [3],
C [4] and A [6].
D pp. 3–7 (`official`) defines fade duration in 75 audio sectors per second,
playback status 0/1, busy high-byte polling, sector loop units, direct-WAV
sample loop units and 44.1 kHz/16-bit/stereo input. It gives no cycle counts,
fade curve or analog mix transfer function. U's volume options (`official`)
default CDDA/PCM to 80% and warn higher values may distort; this does not set
an MD+ command-register reset value. C/S (`single-source`) use pause as stop;
S uses a 150-sector fade. A (`single-source`) is an unverified WAV/SFX experiment
whose author lacked hardware, not evidence for simultaneous streams.

Genesis Plus GX [7] (`single-source`) models the transitions: a linear fade that
ends in a pause and restores the volume, `$15` rescaling a running fade, `$14`
acting only while paused, gapless loops, and CUE loop comments that also apply
to `$1B`. It states that it does not emulate command processing time. PicoDrive
[8] has no volume or fades, applies no CUE comment to `$1B`, and keeps a play
command busy until its next 1/75-second update. Real latency, the DAC, the
analog level and simultaneous streams remain `unknown`.

## How it could be settled

Use original tones and impulses and a self-written command ROM on a named
MegaSD with firmware 1.03 and 1.04. Capture the console audio output, and pulse
a controller-port pin at each command write so the recording and the guest
share a time base. Repeat for PAL and NTSC.

1. Latency: from RAM, write each command, then sample the command port and the
   H/V counter in a loop until its high byte is zero. Log every distinct port
   value and the elapsed time. Repeat at least 32 times per command, with the
   track on the first and last file of a pack.
2. Onset: play a track that starts with an impulse and measure from the write
   pulse to the impulse. Compare it with the ready edge.
3. Loops: use a ramp whose end and loop samples are known, and count missing or
   repeated samples for `$12`, `$1A`, `$1B` and both CUE comments.
4. Fades: on a constant tone, send `$1396`, then `$15`, `$14`, `$1300`, `$1320`
   or a play command halfway through. Record the envelope, the state after the
   fade, and the level and position after `$14`.
5. Levels: step `$15` through 0, 1, 64, 128, 192 and 255 on a full-scale tone at
   menu volumes 80% and 100%, next to an FM and a PSG tone of known level.
6. Ranges: run `$1B` with the end before the start, an end past the disc, a loop
   sector before the start and in a later track, and a CUE comment on the start
   track.

Preserve captures outside the repo, identifying them by hash.

## Current implementation choice

The device follows the contract in `crates/top-cart/src/megasd.rs`, behaviour
notes 3, 4, 7 and 8, which replaced
[HACK-0020](../hacks/HACK-0020-megasd-command-model.md). A command takes effect
at the next reference tick, so software never sees a busy port; a driver that
fails to poll works here and may fail on a cartridge. Playback starts with the
command's effect and loops have no gap. The mix level is the vendor's 80%
default as linear amplitude, not a measured analog ratio. PCM position advances
only against the exact emulated NTSC and PAL tick rates, independently of host
audio buffers.

The host importer supports the documented loop comments and refuses repeated or
noncanonical ones, invalid offsets, explicit gaps, extra indices and flags; see
[MD+ pack import policy](../../crates/top-content/src/disc/mdplus.rs). Whether
CUE comments apply to the sample-based `$1F` is unspecified, and `$1F` stays
unsupported.
