<!-- SPDX-License-Identifier: MPL-2.0 -->
# MegaSD MD+ command diagnostic

Our original 68000 assembly, written from
[the project spec](../../crates/top-cart/src/megasd.rs), behaviour notes 1–6. Uses our existing
font and video initialization pattern from `testroms/gun`; no emulator/driver
reference code. All messages are English. No soundtrack or commercial content.

Build using pinned m68k-elf GNU Binutils 2.44:

```sh
bash testroms/megasd/build.sh /tmp/megasd-diagnostic
```

`TOP_X32_SDK` can override `~/.local/opt/top-x32-binutils-2.44`. The build removes
intermediates and verifies `SHA256SUMS`. The generated 256 KiB `megasd-test.md`
is private output, never committed. Remove the output directory after use.

Select the explicit MegaSD MD+ profile, firmware 1.04 R00, with track 1 covering
sectors 150–249. PCM is unnecessary for P2; these are command-state tests.
Rows show closed ROM passthrough, failed byte unlock, word unlock, both numeric
IDs, close/reopen, version, play/pause/status, readiness distinct from playing,
all shared bytes outside the first 16 version/parameter bytes, and range play.
The command log additionally covers loop, resume, volume, fade, offset-loop and
range-loop commands. Screen text alone cannot verify internal volume or loop
selection; the integration test checks the exposed intent and the command log.

Expectations follow the vendor manual's `official` contract plus the
reference-emulator contract in the spec (including range endpoint
interpretation). They are **not hardware measurements**. No real MegaSD run is
claimed. It polls only the documented busy high byte, with no cycle-count or
exact busy-value assertion.
Physical testing needs a matching CUE with authored audio and named firmware.

RAM ABI:

- `$FF0000`: `MDP2` when complete; `FAIL` on CPU exception.
- `$FF0004`: word mismatch count (zero expected).
- `$FF0008`: word command count; command words begin at `$FF0100`.
- `$FF1000`: plane A mirror, 64 words per row, tile = ASCII minus 31.

`crates/top-core/tests/megasd_testrom.rs` assembles privately, runs NTSC/PAL,
checks all result rows and actual rendered glyph pixels, command log/device
intent, and pack-bound savestate loading, then deletes the binary. Cartridge
unit tests separately exercise 1.03, pending edges, unsupported commands,
full-buffer preservation, byte lanes, CUE precedence, and reset hypotheses.

## P3 PCM playback script

The same build also produces private `megasd-playback.md` from `playback.s`.
It expects four synthetic three-sector tracks starting at 150, 153, 156 and
159. Track 3 forces looping from offset 1; track 4 forces once. The guest
checks one-shot end, looping, `$1A` offset, `$1B` range, both CUE overrides,
pause/resume, half volume, mute, fade to pause and post-fade resume. Each row
prints PASS/FAIL. `$FF0006` is the current stage; `MDP3` at `$FF0000` marks
completion, with mismatch count at `$FF0004`.

`crates/top-core/tests/megasd_pcm.rs` builds its own asymmetric square tones in
resident PCM, verifies sample SHA-256 against an independent rational oracle,
then replays with different output batching and a PCM-discarding fast-forward.
Native sources are host-muted for this source-isolation oracle while their
clock/history still advances. `top-audio` separately tests addition to native
FM and the single final saturation; native audio/ROM tests cover plain boards.
File snapshots cover fading, paused and near-loop playback. Cartridge unit
tests additionally cover pending commands, assert exact native
sample/end/loop/fade timestamps and save one tick before end/loop. Run the
longer machine test optimized:

```sh
CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$HOME/.cache/top-pcm-tests" \
  cargo test --release -p top-core --test megasd_pcm
```

Remove that private build directory afterward. The tests delete generated ROMs.
All playback/analog choices follow the vendor manual plus the reference-emulator
contract in the spec, not hardware measurements or real-game acceptance results.
