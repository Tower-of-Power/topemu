# Shared Audio Decoders Census (#3450)

Census of compressed audio decoders on `main` (`8f726a33b`), written for step 1 of issue #3450.

This document records:

1. The status of each item in issue #3450 against current `main`.
2. Every place in `crates/` that decodes compressed audio (plus look-alike or non-decoder crates checked during the sweep).
3. Which implementations are truly the same algorithm written twice and can be unified.
4. Which implementations only look alike and must stay apart.
5. The proposed home and shape for the shared code in step 2.

Dreamcast (`top-aica`), PlayStation (`top-psx-cdc`, `top-psx-spu`), and Saturn (`top-scsp`) are paused by the owner. Their code was read for this census and is not modified by this work.

## 1. Status of issue #3450 items on `main`

Most of the shared crates asked for when #3450 was filed (at `b4124c4ff`) have already landed:

| Item in #3450 | Status on `main` (`8f726a33b`) | Location | Consumers today |
|---|---|---|---|
| MPEG-1 audio layers I and II (CD32, CD-i) | **Done** (#3678) | `crates/top-mpeg1-audio` (`layer = "library"`, `#![no_std]`, `#![forbid(unsafe_code)]`, integer-only) | None wired yet |
| MPEG-1/2 layer III / MP3 (Zeebo) | **Done** | `crates/top-mpeg1-audio/src/layer3.rs` | None wired yet |
| IMA / DVI ADPCM (Zeebo) | **Done** | `crates/top-ima-adpcm` (`layer = "library"`, `#![no_std]`, `#![forbid(unsafe_code)]`) | None wired yet |
| CD-ROM XA ADPCM (CD-i, PSX) | **Done** | `crates/top-xa-adpcm` (`layer = "library"`, `#![no_std]`, `#![forbid(unsafe_code)]`) | `top-cdic`, `top-machine-cdi` (`resample`), `top-psx-cdc` |
| SP0256 speech processor (Intellivision, Odyssey²) | **Exists** | `crates/top-sp0256` (chip crate) | Shared per #3450 decision |
| General MIDI class synthesiser (Zeebo) | **Out of #3450** | `crates/top-smf` (SMF format 0/1 parser and clock, `layer = "library"`); synthesiser and free wavetable are owed by the Zeebo plan | None wired yet |
| QCELP speech (Zeebo) | **Out of #3450** | Named only in `crates/top-zeebo/src/hardware.rs:78` and `crates/top-brew/src/limits.rs:28`; owed by the Zeebo plan | — |

Note: `crates/top-xa-adpcm/src/lib.rs:8-9` still reads "No machine uses it yet." even though `top-cdic`, `top-machine-cdi`, and `top-psx-cdc` already depend on it.

## 2. Tree census of compressed audio decoders

### 2.1 Emulation and tracker/tool decoders

| Format / chip | System(s) | File and lines | Variant details | Nibble / sample order | Step / filter table | State & clamping / wrap | Paused? |
|---|---|---|---|---|---|---|---|
| CD-ROM XA ADPCM (levels A, B, C) | CD-i, PlayStation (via shared library) | `crates/top-xa-adpcm/src/lib.rs:135,301-333` (`FILTERS`, `Predictor::step`, `decode_unit`) | 4-bit or 8-bit coded samples; 28 samples/unit in 128-byte sound group; 2nd-order linear prediction; reserved range 13–15 selectable (`ReservedRange::Nine` or `Twelve`) | 4-bit: low nibble first (even unit low, odd unit high); 8-bit: byte per unit | `FILTERS = [(0,0), (60,0), (115,-52), (98,-55)]` / 64 | `previous: [i16; 2]`; `(k0*y1 + k1*y2 + 32).div_euclid(64)`; clamped to `i16::MIN..=i16::MAX` | Shared lib |
| CD-ROM XA caller (levels A, B, C) | CD-i | `crates/top-cdic/src/lib.rs:151-152,859-888` (`Cdic::decode`) | Calls `top_xa_adpcm::decode_unit` with `ReservedRange::Twelve`; predictors reset on audio-map start, kept across direct sectors | Delegated to `top-xa-adpcm` | Delegated to `top-xa-adpcm` | `[Predictor; 2]` | No |
| CD-ROM XA caller | PlayStation | `crates/top-psx-cdc/src/sound.rs:8-10,145-195` (`DiscSound::decode`) | Calls `top_xa_adpcm::decode_unit` with `ReservedRange::Nine`; coding byte masked with `0x15` | Delegated to `top-xa-adpcm` | Delegated to `top-xa-adpcm` | `[Predictor; 2]` | **Yes** |
| PSX SPU ADPCM | PlayStation | `crates/top-psx-spu/src/voice.rs:130-183` (`Voice::decode`, `Voice::expand`) | 4-bit only; 16-byte block (2-byte header+flags, 14 data bytes = 28 samples); shift 0–12 (13–15 → 9); 5 filters | Low nibble first within each 16-bit halfword | `(0,0), (60,0), (115,-52), (98,-55), (122,-60)` / 64 | `last: [i16; 2]`; `((y1*k0) >> 6) + ((y2*k1) >> 6)`; saturates to `i16`; cleared on key-on | **Yes** |
| SNES S-DSP BRR | SNES / Super Famicom | `crates/top-sdsp/src/voice.rs:125-135,304-335` (`Voice::decode`, `decode_brr_block`, `decode_nibble`) | 4-bit only; 9-byte block (1 header + 8 data = 16 samples); shift 0–12 (13–15 → `(signed >> 31) << 11`); 4 filters | High nibble first | Filter 0: `0`; 1: `y1 + (-y1 >> 4)`; 2: `2*y1 + (-3*y1 >> 5) - y2 + (y2 >> 4)`; 3: `2*y1 + (-13*y1 >> 6) - y2 + (3*y2 >> 4)` | History shifted `>> 1`, `clip16(residual + prediction).wrapping_shl(1)` | No |
| YM2610 ADPCM-A | Neo Geo AES/MVS, Neo Geo CD | `crates/top-opnb/src/adpcm.rs:7-12,55-84` (`Voice::clock`) | 4-bit delta-step; 6 fixed-rate channels; 12-bit signed predictor; 256-byte page boundaries | High nibble first | `STEPS[49]` (`16..=1552`); `INDEX_CHANGE = [-1,-1,-1,-1,2,5,7,9]` | `predictor: i16` **wraps** mod 4096 (`-2048..=2047`); `step: i8` clamped `0..=48`; reset `(0, 0)` on key-on | No |
| YM2610 ADPCM-A (duplicate) | TopSound tracker / compiler | `crates/top-music/src/adpcm_a.rs:51-58,105-141` (`wrap_i12`, `decode_nibble`, `decode`) | Same 4-bit delta-step algorithm as `top-opnb/src/adpcm.rs`; `decode_nibble` clamps incoming `step` to `0..=48` | High nibble first | Identical `STEPS[49]` (`16..=1552`); identical `INDEX_CHANGE = [-1,-1,-1,-1,2,5,7,9]` | `wrap_i12` mod 4096 (`-2048..=2047`); `step` clamped `0..=48`; reset `(0, 0)` | No |
| YM2610 ADPCM-B (Delta-T) | Neo Geo AES/MVS (cartridge only) | `crates/top-opnb/src/adpcm_b.rs:11-14,182-208` (`AdpcmB::nibble`) | 4-bit variable-rate; 16-bit signed accumulator; step range `127..=24_576`; linear interpolation via `prev`/`phase`; drops final low nibble of `end` block | High nibble first | `STEP_SCALE = [57,57,57,57,77,102,128,153]` / 64 | `accum: i16` **saturates** `-32_768..=32_767`; `step: i32` clamped `127..=24_576`; reset `(0, 127)` | No |
| YM2610 ADPCM-B (duplicate) | TopSound tracker / compiler | `crates/top-music/src/adpcm_b.rs:38-44,96-119` (`decode_nibble`, `decode`) | Same 4-bit nibble step as `top-opnb/src/adpcm_b.rs`; `decode_nibble` clamps incoming `step` to `127..=24_576` | High nibble first | Identical `STEP_SCALE = [57,57,57,57,77,102,128,153]` / 64 | `accum: i16` **saturates** `-32_768..=32_767`; `step: i32` clamped `127..=24_576`; reset `(0, 127)` | No |
| Dreamcast AICA ADPCM | Dreamcast | `crates/top-aica/src/play.rs:75-120` (`Adpcm::decode`) | Yamaha 4-bit ADPCM (normal and long-stream); step range `127..=24_576` | Low nibble first | `WIDTH_FACTOR = [230,230,230,230,307,409,512,614]` / 256 | `value: i32` **saturates** `-32_768..=32_767`; `width: i32` clamped `127..=24_576`; reset `(0, 127)`; loop saves/restores state for normal mode only | **Yes** |
| PCE CD MSM5205 | PC Engine CD-ROM² / LD-ROM² | `crates/top-msm5205/src/lib.rs` (`Decoder::decode`, `Overflow::Wrap`), used by `crates/top-pce/src/cd/adpcm.rs` | 4-bit OKI MSM5205; 12-bit signed predictor (output offset by `+2048` → `0..=4095`); per-term truncated delta | High nibble first | `STEPS[49]` (`16..=1552`); `INDEX_DELTA = [-1,-1,-1,-1,2,4,6,8]` | `predictor: i16` **wraps** mod 4096 (`-2048..=2047`); `step_index: u8` clamped `0..=48`; reset `(0, 0)` | No |
| `HuC6230` SoundBox ADPCM | NEC PC-FX | `crates/top-core/src/pcfx/soundbox.rs:327-335,469-504` (`Channel::decode`, `Channel::step`) | 4-bit; 15-bit predictor in eighths of a 12-bit code; optional linear interpolation across `divider` (1/2/4/8) base ticks; KING word fed | Low byte first, low nibble first (`0x3210` → 0,1,2,3) | `STEPS[49]` (`16..=1552`); `INDEX_ADJUST = [-1,-1,-1,-1,2,4,6,8]` | `predictor: i16` **saturates** `-16_384..=16_383`; `index: u8` clamped `0..=48`; warm reset retains pending increment/count | No |
| IMA / DVI ADPCM | Planned: Zeebo | `crates/top-ima-adpcm/src/lib.rs:65-134,166-190` (`Decoder::decode`, `decode_block`) | 4-bit IMA/DVI; per-term truncated delta; optional WAVE type `0x0011` block framing | Low nibble first (WAVE framing) | `STEPS[89]` (`7..=32_767`); `INDEX_CHANGE = [-1,-1,-1,-1,2,4,6,8]` | `sample: i16` **saturates** `i16::MIN..=i16::MAX`; `index: u8` clamped `0..=88`; default `(0, 0)` | No |
| NES APU DMC | NES / Famicom | `crates/top-apu/src/dmc.rs:202-225` (`Dmc::clock_output`) | 1-bit delta modulation; 7-bit level (`0..=127`), step ±2, saturates at `0`/`127` | LSB first | None | `level: u8` clamped `0..=127` | No |
| MPEG-1 audio layers I and II | Planned: CD-i DVC, CD32 FMV | `crates/top-mpeg1-audio/src/lib.rs:1-250` (`Audio`) | ISO/IEC 11172-3 layers I & II; integer-only; `Pod` state | Big-endian bitstream | Sub-band allocation, scale factors, 512-tap synthesis window | Resumable `Audio` state | No |
| MPEG-1/2 audio layer III (MP3) | Planned: Zeebo | `crates/top-mpeg1-audio/src/layer3.rs:1-469` (`Layer3`) | ISO/IEC 11172-3 & 13818-3 layer III; integer-only; shares frame/synthesis with layers I/II; `Pod` state | Big-endian bitstream | Huffman, requant, IMDCT, shared synthesis | Resumable `Layer3` state | No |
| GI SP0256 speech | Intellivision, Odyssey² | `crates/top-sp0256/src/lib.rs:1-128` (`Sp0256`) | 12-pole LPC vocal-tract filter driven by serial command/parameter ROM stream | Bits LSB first (branch addresses MSB first) | 4-piece linear coefficient expansion | 16-bit wrapping filter adders (U-4306) | No |

### 2.2 Host-side import decoders (not emulation)

| Format | Purpose | File and lines | Backend |
|---|---|---|---|
| FLAC, MP3, Ogg Vorbis, WAV/PCM | Host-side import for CUE discs and MSU-MD packs (into `pcm-triangle-v1`) | `crates/top-content/src/disc/decode.rs:1-120`, `crates/top-content/src/disc/decode/vorbis.rs:1-100`, `crates/top-content/src/disc/mpeg.rs:1-100` | `symphonia = "=0.6.1"` (scalar float for MP3/Vorbis; not deterministic `no_std` core code) |
| CHD CD hunks (`cdlz`, `cdzl`, `cdfl`) | Host-side disc image decompression | `crates/top-content/src/disc/chd.rs:20-56,212-223` | Disc compression, not compressed guest audio |

### 2.3 Checked and confirmed NOT compressed audio decoders

| Crate / file | What it actually is | Paused? |
|---|---|---|
| `crates/top-scsp/src/slot.rs:167-198` | Saturn SCSP: uncompressed PCM8 and PCM16 only (no ADPCM) | **Yes** |
| `crates/top-audio/src/rf5c68.rs:1-100` | FM Towns Marty RF5C68: uncompressed 8-bit sign-magnitude PCM with `$FF` loop marker | No |
| `crates/top-core/src/mcd/pcm.rs:1-200` | Mega CD RF5C164: uncompressed 8-bit sign-magnitude PCM with `$FF` loop marker | No |
| `crates/top-mpeg1/src/lib.rs:1-30` | MPEG-1 video and system stream demux only (no audio) | No |
| `crates/top-core/src/ngcd/decoder.rs:1-80` | LC89515 / LC89513 CD sector decoder (not audio) | No |
| `crates/top-s3511a/src/lib.rs:1-80` | Seiko S-3511A real-time clock (not audio) | No |
| `crates/top-smf/src/lib.rs:1-20` | Standard MIDI File parser and sequencer clock (no audio synthesis) | No |

### 2.4 Related resamplers (not decoders)

| Resampler | File and lines | Details |
|---|---|---|
| CD-i XA → 44.1 kHz | `crates/top-xa-adpcm/src/resample.rs:1-135` | 64-tap Kaiser-windowed sinc FIR, Q14, 7/6 and 7/3 exact ratios (ideal filter; U-4644) |
| PSX XA → 44.1 kHz | `crates/top-psx-cdc/src/sound.rs:29-46,229-248` | 25-tap zigzag FIR from psx-spx, 0x8000 = 1, 7/6 and 7/3 exact ratios (intentionally distinct from `top-xa-adpcm::resample`, as noted at `resample.rs:30-33`) |
| 44.1 kHz → 48 kHz | `crates/top-audio/src/cd_resampler.rs:1-35` | 48-tap Blackman-Harris sinc FIR, Q14, 160/147 exact ratio |

## 3. Truly the same algorithm (can be unified)

Two pairs are bit-for-bit the same nibble decode algorithm written twice:

### Pair 1: YM2610 ADPCM-A

- `crates/top-opnb/src/adpcm.rs:7-12,76-83`
- `crates/top-music/src/adpcm_a.rs:51-58,105-126`

Comparison:

| Property | `top-opnb/src/adpcm.rs` | `top-music/src/adpcm_a.rs` |
|---|---|---|
| `STEPS` table | 49 entries, `16..=1552` | Identical |
| `INDEX_CHANGE` | `[-1, -1, -1, -1, 2, 5, 7, 9]` | Identical |
| Nibble order | High nibble first | High nibble first |
| Delta | `(2 * (nibble & 7) + 1) * step / 8` (max `2910`, positive truncation) | Identical |
| Predictor range / overflow | `i16` wrapped mod 4096 via `(predictor << 4) >> 4` (no `i16` overflow: `|predictor ± delta| ≤ 4958`) | `wrap_i12` mod 4096 into `-2048..=2047` |
| Step clamp | `0..=48` after update; invariant enforced by `pod_struct!` | `0..=48` before and after update |
| Reset state | `(predictor = 0, step = 0)` | `(predictor = 0, step = 0)` |

The single minor edge difference is that `top-music::adpcm_a::decode_nibble` is a public helper that clamps out-of-range caller-supplied `step` values on entry. The unified helper should clamp `step` on entry (or expose an internal/checked path), keeping both callers bit-identical for all valid states and preserving `top-music`'s existing clamp test (`crates/top-music/tests/adpcm_a.rs:433`).

### Pair 2: YM2610 ADPCM-B

- `crates/top-opnb/src/adpcm_b.rs:11-14,201-206`
- `crates/top-music/src/adpcm_b.rs:38-44,96-104`

Comparison:

| Property | `top-opnb/src/adpcm_b.rs` | `top-music/src/adpcm_b.rs` |
|---|---|---|
| `STEP_MIN` / `STEP_MAX` | `127` / `24_576` | Identical |
| `STEP_SCALE` | `[57, 57, 57, 57, 77, 102, 128, 153]` (64ths) | Identical |
| Nibble order | High nibble first | High nibble first |
| Delta | `(2 * (nibble & 7) + 1) * step / 8` | Identical |
| Accumulator overflow | Saturating clamp `-32_768..=32_767` (`i16`) | Identical |
| Step update | `(step * STEP_SCALE[mag] / 64).clamp(127, 24_576)` | Identical |
| Reset state | `(accum = 0, step = 127)` | `(accum = 0, step = 127)` |

Again, `top-music::adpcm_b::decode_nibble` clamps incoming `step` to `127..=24_576` on entry. `top-opnb::AdpcmB` keeps its own framing (`prev`, `phase`, `delta`, end-block low-nibble drop); only the nibble decode step and constants are shared.

## 4. Look-alikes that MUST stay apart

| Pair | What looks similar | Why they are DIFFERENT algorithms |
|---|---|---|
| **YM2610 ADPCM-B** (`top-opnb/src/adpcm_b.rs`) vs **Dreamcast AICA** (`top-aica/src/play.rs`) | Both start at `(0, 127)`, clamp step to `127..=24_576`, saturate sample to `i16`, and compute `(2 * mag + 1) * step / 8` | **Different step factors:** YM2610 ADPCM-B uses `[57, 57, 57, 57, 77, 102, 128, 153] / 64` (= `[228, 228, 228, 228, 308, 408, 512, 612] / 256`), while AICA uses `[230, 230, 230, 230, 307, 409, 512, 614] / 256`. **Different nibble order:** ADPCM-B is high nibble first; AICA is low nibble first. |
| **YM2610 ADPCM-A** (`top-opnb/src/adpcm.rs`) vs **PCE CD MSM5205** (`top-pce/src/cd/adpcm.rs`) | Identical 49-entry `STEPS` table (`16..=1552`); both wrap 12-bit signed predictor mod 4096; both high nibble first | **Different index table:** ADPCM-A uses `[-1, -1, -1, -1, 2, 5, 7, 9]`; MSM5205 uses `[-1, -1, -1, -1, 2, 4, 6, 8]`. **Different delta rounding:** ADPCM-A multiplies `(2 * mag + 1) * step` then divides by `8`; MSM5205 truncates each term separately (`step/8 + step*b2 + (step/2)*b1 + (step/4)*b0`). |
| **PCE CD MSM5205** (`top-pce/src/cd/adpcm.rs`) vs **PC-FX `HuC6230` SoundBox** (`top-core/src/pcfx/soundbox.rs`) | Identical 49-entry `STEPS` table (`16..=1552`); identical index delta `[-1, -1, -1, -1, 2, 4, 6, 8]` | **Different scaling & rounding:** MSM5205 computes truncated shift-and-add; SoundBox computes `step * (mag + 1)` in eighths of a 12-bit code divided by interpolation divider `1/2/4/8`. **Different range & overflow:** MSM5205 wraps 12-bit (`-2048..=2047`); SoundBox saturates 15-bit (`-16_384..=16_383`). **Different nibble order:** MSM5205 is high nibble first; SoundBox is low byte first, low nibble first. **Different reset:** SoundBox warm reset retains pending increment/count. |
| **PCE CD MSM5205** (`top-pce/src/cd/adpcm.rs`) vs **IMA / DVI ADPCM** (`top-ima-adpcm/src/lib.rs`) | Identical index delta `[-1, -1, -1, -1, 2, 4, 6, 8]` and per-term truncated shift-and-add delta formula | **Different step table:** 49 entries (`16..=1552`) vs 89 entries (`7..=32_767`). **Different width & overflow:** 12-bit wrapping vs 16-bit saturating. **Different nibble order:** high first vs low first. |
| **CD-ROM XA ADPCM** (`top-xa-adpcm`) vs **PSX SPU ADPCM** (`top-psx-spu/src/voice.rs`) | Same first four Q6 filter pairs `(0,0), (60,0), (115,-52), (98,-55)`; 28 samples per block/unit; reserved shift 13–15 → 9 in PSX | **Extra filter:** SPU adds filter 4 `(122, -60)`. **Different prediction rounding:** XA adds `+32` and uses `div_euclid(64)` on the combined sum; SPU computes `((y1*k0) >> 6) + ((y2*k1) >> 6)` with separate arithmetic shifts and no rounding bias. **Different framing:** 128-byte sound group (4-bit or 8-bit) vs 16-byte block (4-bit only, low nibble first). |
| **CD-ROM XA / PSX SPU** vs **SNES S-DSP BRR** (`top-sdsp/src/voice.rs`) | 4-bit block-based ADPCM with shift 0–12 and 2nd-order linear prediction | **Different filter order and shift arithmetic:** BRR filters 2/3 swap order relative to XA/SPU and compute multi-term shifts on `history >> 1`, clipping then `wrapping_shl(1)`. **Different invalid shift:** 13–15 yields `(signed >> 31) << 11` (0 or -2048), not shift 9. **Different framing:** 9-byte block, 16 samples, high nibble first. |
| **CD-i XA resampler** (`top-xa-adpcm/src/resample.rs`) vs **PSX XA resampler** (`top-psx-cdc/src/sound.rs`) | Both convert 37.8 kHz / 18.9 kHz to 44.1 kHz at exact 7/6 and 7/3 ratios | **Different filters:** 64-tap Kaiser sinc (ideal filter, U-4644) vs 25-tap zigzag FIR from psx-spx (intentional ringing). |

Note on the shared 49-entry step table `[16, 17, ..., 1552]`: after pairs 1 and 2 are unified, this table will still appear in 3 distinct algorithms (`ADPCM-A`/`top-opnb`, `MSM5205`/`top-pce`, `HuC6230 SoundBox`/`top-core/src/pcfx`). Sharing a plain 49-element constant across unrelated chip/family crates would add cross-crate edges without sharing any algorithm, so it should remain local to each algorithm.

## 5. Proposed home and shape for step 2

Only YM2610 ADPCM-A and ADPCM-B (pairs 1 and 2) are duplicated today. Neither unification requires any savestate layout change (`top-opnb` keeps its exact `Voice` and `AdpcmB` `pod_struct!` layouts, and `top-music` is not stateful).

Two options for where the shared YM2610 ADPCM-A and ADPCM-B nibble helpers live:

### Option A (recommended if more OPN/ADPCM chips are planned): new `library` crate `crates/top-ym-adpcm`

- `[package.metadata.top-arch]` with `layer = "library"`, **zero dependencies** (`#![no_std]`, `#![forbid(unsafe_code)]`).
- Plain pure constants and functions, no state types, no savestate chunks:
  - `pub mod a`: `STEPS: [i16; 49]`, `INDEX_CHANGE: [i8; 8]`, `pub const fn wrap_i12(value: i32) -> i16`, `pub fn decode_nibble(predictor: i16, step: i8, nibble: u8) -> (i16, i8)`.
  - `pub mod b`: `STEP_MIN: i32`, `STEP_MAX: i32`, `STEP_SCALE: [i32; 8]`, `pub fn decode_nibble(accum: i16, step: i32, nibble: u8) -> (i16, i32)`.
- Edges added: `top-opnb` (`deps = ["top-ym-adpcm"]`), `top-music` (`deps = [..., "top-ym-adpcm"]`).
- Pros: strictly follows the `library` layer rule (`CONTRIBUTING.md`). Reusable if YM2608/YM2610B/YM2610 chips are ever split out.
- Cons: adds one small crate to the workspace and `Cargo.lock`.

### Option B (smallest diff): expose pure helpers from `crates/top-opnb`

- Expose `adpcm_a_step` / `adpcm_b_step` (and constants) directly from `top-opnb`, which is already a `chip` crate with `#![no_std]` and `#![forbid(unsafe_code)]`.
- `top-music` already depends on `top-sound-rig`, which already depends on `top-opnb`, so `top-music` adds a direct dependency on `top-opnb` (in `crates/top-music/Cargo.toml` and `tools/arch_lint.d/top-music.toml`).
- Pros: zero new crates, zero new workspace members, minimal diff.
- Cons: couples the tracker/encoder crate directly to the YM2610 chip crate rather than a pure codec library.

### Guardian ruling (2026-12-25)

**Option B is accepted.** `top-music` is registered in `tools/arch_lint.d/top-music.toml` (not as a `library` or `chip` crate) and already depends on `top-gb-apu` (`chip`), `top-ngp` (`family`), and `top-sound-rig` (which depends on `top-opnb`). Adding `top-opnb` to `[crates.top-music].deps` requires no lint exception.

- `top-opnb` exposes public, state-free ADPCM-A and ADPCM-B nibble decode functions and their tables, adding nothing to the per-sample hot path (Neo Geo speed is tracked in #964).
- `top-music` calls them; no savestate layout changes and bit-identical output proven by parity tests before removing the duplicates.
- General MIDI class synthesiser and QCELP are **not** part of #3450; they remain owed by the Zeebo plan.
- Fix the stale "No machine uses it yet." line in `crates/top-xa-adpcm/src/lib.rs:8-9`.

### Step 2 migration plan

One pull request per pair, no savestate layout changes:

1. **PR for Pair 1 (YM2610 ADPCM-A):** expose the state-free ADPCM-A step helper and tables from `top-opnb`, add a parity test feeding a synthetic stream covering all 16 nibble values, all 49 step indices, positive/negative predictor wraps, and out-of-range step clamps to both the old and new paths asserting bit-identical `(predictor, step)` output before removing the duplicate logic in `top-music/src/adpcm_a.rs`. Existing `top-opnb` and `top-music` tests pass unedited. Add `"top-opnb"` to `tools/arch_lint.d/top-music.toml` and `crates/top-music/Cargo.toml`. (`Refs #3450`.)
2. **PR for Pair 2 (YM2610 ADPCM-B):** same pattern for `top-opnb/src/adpcm_b.rs` and `top-music/src/adpcm_b.rs`, covering all 16 nibble values, step min/max rails, and accumulator saturation. Also update the stale doc line at `crates/top-xa-adpcm/src/lib.rs:8-9` ("No machine uses it yet."). Existing `top-opnb` and `top-music` tests pass unedited. (`Closes #3450`.)

Out of scope for #3450:

- Wiring `top-mpeg1-audio` into CD-i DVC, CD32 FMV, and Zeebo.
- Wiring `top-ima-adpcm` and `top-smf` into Zeebo.
- General MIDI class synthesiser and free wavetable (owed by the Zeebo plan).
- QCELP speech decoder (owed by the Zeebo plan).
