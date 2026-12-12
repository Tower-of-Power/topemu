<!-- SPDX-License-Identifier: MPL-2.0 -->
# C2 disc audio qualification

Implementation policy: [disc-content.md](disc-content.md), `mp3-gapless-v1` and
`pcm-triangle-v1`. Local qualification: 2026-12-07, Linux x86-64, rustc 1.98.1
(48a229cea 2026-09-01), scalar Symphonia 0.6.1. **ARM64 parity is unproven until
a qualification run.** No same-ISA OS, mobile or WebAssembly decoding claim is
made by a Cargo metadata audit.

## Decoder and license audit

The direct dependency is exactly `symphonia = "=0.6.1"`, defaults disabled,
features `flac,mp3,pcm,wav`. The locked Symphonia family is all 0.6.1. Resolved
family features: `symphonia-core: default` (empty default feature),
`symphonia-bundle-mp3: mp3`, `symphonia-format-riff: wav`,
`symphonia-metadata: flac,riff-info,vorbis`; FLAC/common/PCM have no enabled
optional features. No `opt-simd*` or `rustfft` occurs in the resolved closure.
The API's `AudioDecoderOptions::gapless` is left at its default true; FLAC
verification is enabled and finalized, MP3 verification stays at its default.
The backend receives a forward-only source of unknown byte length to prevent
bitrate-derived duration estimates. Audio metadata never applies gain or loops.

The complete 25-package dependency closure, including unified workspace feature edges and
proc-macro/build dependencies, was inspected with `cargo metadata --locked`
for default and all workspace features on every target in
`tools/check-targets.txt`. Each license expression satisfies the code allowlist
in frontend.md §2.6. No exception was needed.
`NOTICE` adds the twelve newly resolved packages; pre-existing packages retain
their inventory entries.

| Packages (locked version) | Declared SPDX expression |
| --- | --- |
| symphonia, symphonia-bundle-flac, symphonia-bundle-mp3, symphonia-codec-pcm, symphonia-common, symphonia-core, symphonia-format-riff, symphonia-metadata (all 0.6.1) | MPL-2.0 |
| extended 0.1.0 | MIT |
| lazy_static 1.5.1; num-complex 0.4.6; num-traits 0.2.19; log 0.4.35; smallvec 1.16.6; regex-lite 0.1.9; bitflags 2.13.2; proc-macro2 1.0.107; quote 1.0.47; syn 3.0.10; serde_core 1.0.229 | MIT OR Apache-2.0 |
| autocfg 1.5.1 | Apache-2.0 OR MIT |
| bytemuck 1.25.2; bytemuck_derive 1.12.1 | Zlib OR Apache-2.0 OR MIT |
| unicode-ident 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| libm 0.2.16 | MIT |

MP3 uses scalar floating-point decoder math; `num-complex` and `num-traits`
are in the decoder closure. Workspace feature unification enables `num-traits`
`std`, `i128` and `libm`, resolving `libm 0.2.16`. The normalizer itself uses
integer/IEEE-bit arithmetic and calls no libm or host floating-point arithmetic.
Provenance records the pin, configured features/options, math closure, rustc,
architecture/OS, original encoded SHA-256 and exact sample counts. The canonical
fingerprint covers normalized sectors/subcode, never just encoded source hashes.
The metadata audit also verifies that Symphonia is absent from the normal
transitive dependencies of `top-core` and `top-session`.

## Authored acceptance cases

The [recipe and expectations](../../../crates/top-content/tests/fixtures/README.md#synthetic-disc-audio-fixtures-c2)
contain no media. Ordinary tests generate PCM and verbatim FLAC frames directly.
MP3 qualification uses a hash-pinned LAME 4.0 binary only at fixture-generation
time, then imports those files without an encoder dependency.

- A separately written dense integer FIR oracle covers impulses, ramps,
  asymmetric stereo, held endpoints and short inputs at 8000, 22050, 44100,
  48000, 96000 and 192000 Hz. Packet/chunk splits preserve one continuous phase.
- Generated FLAC and WAV normalize byte-identically at 22050/44100/48000/96000,
  mono/stereo, 16/24/32 bits. FLAC declared as WAVE gives the same fingerprint.
- IEEE floats cover non-finite rejection, subnormals, negative zero, clipping,
  huge finite values, and ties-to-even. WAVE covers unsigned 8-bit, valid-bit
  alignment, saturation, multichannel rejection and malformed extents.
- Six pinned MP3 cases cover CBR/VBR, tagged/untagged, mono/stereo and alternate
  rates. Retained tagged counts equal the independently authored `rate + 137`;
  each MP3 has its own byte/fingerprint expectation. Lossy output is not equated
  with WAV. The table records raw, effective removed, retained, resampled and
  padded counts. An additional recognized CRC-zero tag spans several packets;
  its PCM equals the corresponding slice of the ordinary pinned decode.
- Bad LAME CRC/declarations, changed counts, partial MPEG frames, truncated or
  corrupted FLAC (including unknown STREAMINFO length), declaration mismatch,
  opaque metadata/artwork, source mutation, cap rejection and cancellation fail
  closed. Whole valid final frames removed from an undeclared-length stream
  cannot be distinguished from an intentionally shorter input.
- Import twice yields the same complete canonical fingerprint. Mixed compressed,
  WAV and virtual extents exercise the backwards, single-buffer placement.

Local validation commands:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p top-content
TOP_CONTENT_AUDIO_FIXTURES="$scratch" cargo test -p top-content --lib mp3_ -- --ignored
```

The MP3 qualification tests are explicitly ignored in ordinary runs because their
generated external fixtures are not committed. They must be run separately as
shown above. No other emulator's source or game/BIOS/disc data was used. No new
hardware knowledge was found; this work inspected the repository's C1 importer,
its host policy spec, file-format documentation and the pinned audio library's
API/behavior. It requires no archived project notes hardware submission.


The debug qualification run timed individual imports of the six approximately
one-second authored MP3 clips at 122–469 ms while the archive suite ran on the
same host. These are smoke observations, not release throughput benchmarks.
A separate serial run of both MP3 qualification tests took 2.993 s and reached
14,424 KiB process peak RSS (`resource.getrusage(RUSAGE_CHILDREN).ru_maxrss`,
executing the built test binary without Cargo/compiler processes). This small
fixture result measures the test process and does not qualify near-cap RSS or
turn the 256 MiB admission formula into a whole-process guarantee.
