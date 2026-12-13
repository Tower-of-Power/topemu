<!-- SPDX-License-Identifier: MPL-2.0 -->
# Offline render and WAV

[ADR-0018 D5 and D6](../../adr/0018-music-editor.md)

## SMS-family stems

All targets use their board's power-on chip state and clock and deliver
48 kHz stereo. SMS and SG-1000 duplicate the mono result. GG renders the
headphone pair and retains the left and right routing masks in each stem.

PSG stems select one of the four board inputs. FM stems select the
multiplexed YM2413 pin contributions by producing voice before native
sample accumulation and PCM integration. This preserves the timing and
shared chip state of the complete trace, including the repeated rhythm
slots and shared custom patch. Use six melody and five percussion taps
for the rhythm layout. Each stem rounds independently at the PCM tap.

## Canonical PCM

Compile the selected zero-based subsong with the engine and MD VA3 NTSC
or PAL profile in the song. SoundRig starts at power-on and plays the
typed strobes into the shared audio front end. The output is signed
16-bit stereo at 48,000 Hz, before device gain or device resampling.
A frame at index `i` lies at reference tick
`floor(i * profile_tick_hz / 48000)`. A cut at tick `T` emits frames
strictly before `T`.

A loop count of one plays the compiled schedule once. A larger count
plays the intro once and repeats the half-open loop body for the requested
total number of passes. Replay keeps chip state, clock phase, filter
history and the original PCM grid. A one-shot subsong always plays once.
The tail adds exactly the requested number of 48 kHz frames. The chips
continue with their last programmed state and receive no more writes.

Apply the fade to the end of the canonical buffer, including the tail,
and cap its length at the buffer length. For a fade of `N >= 2` frames,
multiply each signed sample at fade index `j` by
`(N - 1 - j) / (N - 1)` using a signed integer product followed by
division toward zero. A one-frame fade zeros the last frame. A zero-frame
fade leaves the output at full gain.

## Stems

Render each stem from the same power-on state and complete strobe
schedule with one mixer source enabled. The FM1–FM6 and DAC taps are the
source contributions at the reference OPN2 reconstruction sum. DAC
replaces FM6 on the chip and appears in its own stem. The three PSG tone
and noise taps are the per-source FIR and interpolation contributions
to the PSG level. Channel clocks and shared register effects continue
during solo rendering, including tone 3 clocking noise.

Each isolated source gets the normal VA3 gain, projection rounding and
final i16 clamp, followed by the same fade and optional rate conversion
as the mix. The sum of the exported stems is not guaranteed to equal
the mix. [Shared audio front end](../../../crates/top-audio/src/md.rs)

## 44.1 kHz PCM

For `N` canonical frames produce `ceil(N * 147 / 160)` frames, with
zero frames for empty input. Extend the finite input at each end with
its nearest endpoint. Filter each channel with a centered symmetric
59-tap FIR. For positive offsets `n = 1..29`, sample the 20 kHz sinc
`sin(2πn * 20000 / 48000) / (πn)` at 48 kHz. Multiply by the Blackman
window `0.42 + 0.5 cos(πn / 31) + 0.08 cos(2πn / 31)` and round to Q16.
The window has a 31-sample half-width and the retained taps have a
29-sample half-width. Set the center tap so the full symmetric kernel
sums to 65,536. The [coefficient table](../../../crates/top-music/src/render/resample.rs)
defines the exact filter.

For output index `i`, write `160*i = 147*k + p`, with `0 <= p < 147`.
Blend the unrounded filter accumulators at `k` and `k+1` with integer
weights `147-p` and `p`. When `k+1` passes the end, reuse the final
filtered frame. Divide the weighted sum by `147 * 65536` toward zero
and clamp to signed 16-bit. No floating-point arithmetic participates
in rendering or conversion.

## WAV and CLI

WAV uses ordinary little-endian RIFF/WAVE PCM format 1, stereo and
16 bits per sample. The `LIST/INFO` chunk holds an `ICMT` string with
two newline-separated fields, `render_profile=<profile-id>` and
`engine=<version>`, followed by a NUL and RIFF padding as needed.

```text
top-music check song.topsong
top-music render song.topsong -o mix.wav [--subsong N] [--loops N]
                 [--fade-ms N] [--rate 48000|44100] [--stems DIR]
```

The defaults are subsong zero, one loop pass, zero fade and 48 kHz.
A CLI millisecond is 48 canonical frames. The render API also accepts
a tail in frames. With `--stems`, the CLI writes `fm1.wav` through
`fm6.wav`, `dac.wav`, `psg1.wav` through `psg3.wav` and `noise.wav`
at the mix's output rate. Each output file is replaced by a
same-directory rename after a successful write.

L0 golden tests hash little-endian stereo PCM for the authored fixtures
at both rates. Worker-to-WAV comparison belongs to the editor audio
worker cut (M14-5).

The CLI replaces the mix and each stem atomically per output file. If a
later stem fails, the mix and any earlier successful stems stay on disk.
