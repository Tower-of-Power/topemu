<!-- SPDX-License-Identifier: MPL-2.0 -->
# VDP diagnostic for recording on hardware

An original 128 KiB Mega Drive ROM in 68000 assembly, with no commercial
material. It uses the project's shared authored font, enlargement and synthetic
patterns. The binary is not versioned. This experiment **does not declare pass
or fail**: the console's image is the missing evidence.

```sh
testroms/hwdiag/build.sh "$HOME/.cache/top-hwdiag"
sha256sum "$HOME/.cache/top-hwdiag/vdp-diagnostic.md"
```

Requires Python 3 and GNU Binutils **2.44** from `tools/build-x32-binutils.sh`.
Default prefix: `$HOME/.local/opt/top-x32-binutils-2.44`; override with
`TOP_X32_SDK`. The script deletes intermediates, fixes the checksum, checks
`SHA256SUMS` and produces a symbol map next to the ROM. The hardware build also
rejects `VALIDATION` / `PENDING` text in the binary, even in data that would
not be drawn. Those strings exist only in the validation variant built with
`HEADLESS_SKIP_PLANE`.

## Instructions for the person recording

1. Copy **vdp-diagnostic.md** to the flashcart. Turn on the console with the
   camera ready. Do not use `validation-without-plane.md`: that incomplete
   build is only for checking the emulator.
2. Record the whole screen, including all four edges. Lock focus and exposure
   if the phone allows it. The opening screen lasts about eight seconds;
   it shows region, PAL/NTSC, system version and the raw byte from `$A10001`.
3. No button presses are needed. Each variant lasts about 12 seconds; each
   group ends with `TEST N` and `COMPLETED` for two seconds.
   A new press of **controller 1 Start** skips a variant, including a completion
   screen. Holding Start does not skip repeatedly. Avoid skipping during the
   main recording.
4. The last screen stays forever: `TESTS FINISHED`, `YOU CAN STOP RECORDING.`
   and `THANK YOU`, followed by the list of four groups.
5. Send the original video, ROM SHA-256 and available console identification
   (model, region, board/VDP revision if known, flashcart, video cable/output
   and TV). The version byte **does not identify the VDP chip**.

The full sequence takes about **4 min 4 s**, plus screen preparation time.
PAL uses a nominal 50 vertical interrupts per second; NTSC uses 60. The image
remains progressive with 224 lines in both. `FRAME` is a 32-bit hexadecimal
counter of software updates for correlating images; it is neither a wall clock
nor a count of all fields during brief preparation with interrupts masked.

## What each test shows

### 1 — Mid-line display (U-0292 / HACK-0004)

Two variants: `OFF - ON` and `ON - OFF`. The body has white/yellow stripes,
white bands every 32 pixels and a magenta checker column at X=16. The fixed
ruler above marks X=0,32,...,288 in H40 image coordinates. The body between
external V values 64 and 191 contains 16 steps of eight lines each. Display
remains normal on the other lines.

The horizontal interrupt counter (VDP register `$0A`) is zero. The IRQ at V=56
starts a sweep; the handler masks HINT during the 128 lines and waits for V=64.
On each line it waits for H>=A0, prepares the initial state near the preceding
right edge, and waits for H-counter bit 7 to become zero after wrapping.
This prevents 128 IRQ prologues from consuming the horizontal anchor.
HINT is rearmed at the next vertical update; VINT remains enabled. It then
executes a delay of N+1 iterations, N=0..15: two NOPs and DBRA per iteration.
This is `18*(N+1)+4` 68000 clocks, excluding polling exit and the final write.
The difference between consecutive steps is **18 nominal 68000 clocks**.
No DMA or VRAM data write occurs in the timed section.

This is HINT synchronization plus HV polling, **without pixel phase locking**.
Polling has software quantization, fetch/DTACK may affect it, and we do not
claim a write arrives at an exact X. Steps may jitter by a few pixels. The
initial transition occurs near the preceding edge; it may appear in the
recording and is also part of the experiment. The lower boundary restores
normal mode. Read the **observed** position using the ruler and column;
record halos, garbage, delay until the first useful tile and differences
between enabling and disabling. Do not convert the ruler directly to internal
VDP cycles.

Current hypothesis: HACK-0004 applies the new enable immediately through the
next H slot and omits transition leakage/corruption. The emulator's clean
staircase does not prove the console behaves the same; repeatable video
artifacts are the data.

### 2 — Mid-line width (U-0292)

The same staircase, in two variants: R0C `$00` (H32) → `$81` (H40), then the
reverse. Both width bits change together: the fast modes `$01`/`$80` are not
selected. The top and ruler remain H40; within the body the ruler is a fixed
visual reference, not a uniform scale in H32 pixels. The handler returns to
H40 at the lower boundary. Record shifts, clipping, tile misalignment, edges
and any loss of TV synchronization. Transient timing remains `unknown`;
the emulator uses HACK-0004.

### 3 — All ten illegal sizes (U-0105)

R10 order (size register `$10`, not IRQ counter `$0A`):
`02 12 13 20 21 22 23 31 32 33`. Each value lasts 12 seconds. Unused high bits
stay zero. The title/counter/origin ruler use the window, whose layout is
independent of R10. The full A table occupies `$C000..$DFFF`, with 4096 two-byte
entries; B uses a separate cleared area at `$8000..$9FFF`.

Each physical 8x8 cell shows **two hexadecimal digits of its own entry index**,
from 0000 to 0FFF. To fit in the tile, the full index is split into two pages,
labeled at the top: `LOW INDEX` shows bits 7..0; `HIGH INDEX` shows 15..8.
They alternate once per second without changing the origin at that alternation.
Combine `HIGH=0A` and `LOW=3C` at the same cell/origin to obtain index `0A3C`,
address `$C000 + 2*$0A3C = $D478`. Enlarge the small numbers in the original
video; titles are 16x16. Page preparation may briefly produce black. Do not
interpret that as the configuration's result. Without a HIGH reading, LOW
alone repeats every 256 entries and **does not identify** the high address bits.

Four three-second views use origins (X,Y) in **cells**:
(24,16), (56,48), (120,80), (24,112). The screen shows X and Y in hexadecimal.
Horizontal scroll A = `-8*X`; vertical scroll A = `8*Y`. Since the window covers
the first eight tile rows, the plane's first visible row has coordinate Y+8;
this exposes boundaries 31/32, 63/64, 95/96 and 127/128. The X origins expose
31/32, 63/64 and 127/128. Plane B stays at scroll 0.

To calculate the current specification's expectation for each visible cell,
use `x=X+screen_column`, `y=Y+screen_row`; index =
`((y & maskY) << stride) | (x & maskX)`:

| R10 | stride | maskX | maskY | Adopted hypothesis |
|---|---:|---|---|---|
| 02,12,22,32 | 5 | 1F | 00 | First row repeated |
| 13,23,33 | 7 | 7F | 1F | 128x32, truncated to 8 KiB |
| 20 | 5 | 1F | 5F | Rows 0..31,0..31,64..95,64..95 |
| 21 | 6 | 3F | 1F | 64x32 |
| 31 | 6 | 3F | 3F | 64x64 |

This table is `single-source` (TmEE's report), not our measurement. The emulator
used for initial validation (main c0041b1f) stopped at `PlaneSize`; the reference 364
implementation was separate in prior discussion. We did not change the ROM to hide
that gap. It does not test plane B, 128 KiB, unused bits, interlace, size changes
mid-fetch or alternative base composition. Those cases remain in the ledger.

### 4 — Isolated layer selection (U-0003 / HACK-0009)

The selector at `$C00018` is explicitly zero. Debug register 0 values at
`$C0001C`, 12 seconds each:

| Value | Content expected by the MD1 hypothesis |
|---|---|
| 0000 | Normal: red A over green B and blue objects |
| 0040 | Border/backdrop stage only |
| 00C0 | Blue objects only |
| 0140 | Red plane A only |
| 01C0 | Green plane B only |

The center band, bounded by IRQs at external V=64 and 192, receives the value;
zero is written outside it. Thus the title, value and counter remain readable
when the text layer would be hidden. A/B contain synthetic A/B letters;
blue objects form a row in the middle. Each table row is a visual reference
to compare, not an electrical signature or a test of free slots. The exact
phase of both band edges depends on IRQ latency.

**Only bits 6..8** are used. Nonzero selections always include bit 6. This does
not exercise layer AND with bit 6 off (the specification reports metastability
and CRAM corruption on some early VDPs), freeze bits 12..14, PSG, other selectors
or DMA/address/boot bits. Debug writes may still have bus-dependent transients;
this subset does not promise glitch-free behavior on every revision.
The palette is restored between variants and on the final screen.

## Basis and confidence

Implemented only from our files, without opening other emulators' source,
commercial ROM or firmware. No console measurement was made in the original PR.

| Behavior | Source / inherited confidence |
|---|---|
| JUE header, conditional TMSS, version/Start IO | Authored conventions from [gun](../gun/README.md), [MD I/O spec](../../crates/top-io/src/lib.rs), [tmss.md](../../docs/specs/md/tmss-boot-rom.md) |
| M5, H32/H40, enable, tables, window, IRQ and HV | [vdp.md](../../docs/specs/md/vdp.md): manual map `official`; cited HV/timings `hw-measured` with local caveats |
| Enable/width transitions | [U-0292](../../docs/unknowns/U-0292-md-vdp-mid-line-display-transition.md), [HACK-0004](../../docs/hacks/HACK-0004-mid-line-display-transition.md): `unknown` |
| Illegal aliases | [vdp.md, plane size](../../docs/specs/md/vdp.md#10--plane-size), [U-0105](../../docs/unknowns/U-0105-md-vdp-illegal-plane-size.md), prior discussion: `single-source`, TmEE 2017-04-28 |
| Bits 6..8 and debug risks | [vdp.md, Debug register](../../docs/specs/md/vdp.md#debug-register), [U-0003](../../docs/unknowns/U-0003-md-vdp-debug-register-per-revision.md): `hw-measured` on the cited MD1 class; other revisions `unknown` |

It initializes VRAM/VSRAM/CRAM, parks the Z80 without an audio program,
silences PSG, uses work RAM and no save. The header checksum is calculated
at build time. The TMSS path writes `SEGA` when the low version nibble from
`$A10001` is nonzero. This follows the documented protocol; physical support
on each model can only be confirmed by running the exact hash on that model.

## Headless validation

`headless.py` generates scripts for the existing `topemu --headless --script`
path. It opens no window or audio device and does not change the emulator.

```sh
TOP_HWDIAG_SKIP_PLANE=1 testroms/hwdiag/build.sh "$HOME/.cache/top-hwdiag"
python3 testroms/hwdiag/headless.py "$HOME/.cache/top-hwdiag"
/path/to/topemu --headless --script "$HOME/.cache/top-hwdiag/validation.json" \
  > "$HOME/.cache/top-hwdiag/validation.log"
/path/to/topemu --headless --script "$HOME/.cache/top-hwdiag/validation-pal.json" \
  > "$HOME/.cache/top-hwdiag/validation-pal.log"
for ppm in "$HOME/.cache/top-hwdiag/"*.ppm; do
  python3 testroms/gun/screenshot.py "$ppm"
done
```

The `validation-without-plane.md` build omits **only** test 3's states, shows
`3 PENDING IN EMULATOR` / `VALIDATION WITHOUT TEST 3` at the end, and has its own
hash. The short script uses new Start presses to visit every variant of tests
1, 2 and 4, captures PPMs of the title/staircases/widths/all debug values/end,
and lets the last completion advance automatically. A breakpoint confirms
arrival at `final_screen` before the last capture. The generator produces
`validation.json` (NTSC) and `validation-pal.json` (PAL). The first capture is
an 800x600 headless-presenter image, including the application border; it is
neither a CRT capture nor an open graphical UI test. The hardware ROM always
contains all ten illegal states. In the initial validation, illegal-size
capture and full traversal of that binary in the emulator were pending reference 364.
The update below records the later full-ROM run against branch reference 483.
Width captures depend on HACK-0004; they are not a silicon transient reference.
An additional long run confirmed automatic advancement of the opening and
display/width variants; it did not finish within the predicted emulator field
limit during width changes. The short script avoids using that case's field
prediction to measure real durations. The complete automatic console sequence
still needs confirmation in the operator's video.

To check the **hardware binary**, once reference 364's implementation is available in
the emulator, generate the full script:

```sh
testroms/hwdiag/build.sh "$HOME/.cache/top-hwdiag"
python3 testroms/hwdiag/headless.py "$HOME/.cache/top-hwdiag" --shipped
/path/to/topemu --headless --script "$HOME/.cache/top-hwdiag/complete.json"
```

This script opens `vdp-diagnostic.md` and visits all ten R10 values before test
4 and the final screen. It still uses Start for the short check, without
changing the ROM or omitting states. `plane.png` captures R10=20;
`end.png` from this run must list `3 ILLEGAL PLANE SIZES`, without any text
from the validation variant. Remove generated outputs when finished.

## Probe RAM (HWD1 ABI)

Big-endian, base `$FF0000`:

| Offset | Size | Field |
|---|---|---|
| 00 | 4 | ASCII magic HWD1 |
| 04 | 4 | FRAME counter |
| 08 | 2 | State index (includes variants/completions) |
| 0A,0C | 2 each | Test number, zero-based variant |
| 0E | 2 | State age in updates |
| 10,12 | 2 each | Zero-extended version byte, nominal FPS |
| 14 | 2 | DONE = 1 after assembling the final screen |
| 16 | 2 | Mode: 0 static, 1..4 staircases, 5 sizes, 6 debug, 7 final |
| 18 | 2 | Variant's debug value |
| 1A,1C | 2 each | Origin 0..3, index page 0 low / 1 high |
| 1E | 1 | Vertical IRQ flag |
| 20 | 1 | Previous Start |
| 22 | 2 | Nominal state duration in frames |

The ABI is for observation. Do not inject state into a capture presented as
an automatic run of the ROM delivered to the operator.

Initial local results of the original PR (main c0041b1f, existing headless
path, non-strict profile): assembly/checksum/header PASS; short NTSC script
PASS (379 fields, one stop at the final breakpoint); PAL PASS (359 fields,
same stop). Both reported zero window/audio-device attempts and no warnings.
The full ROM also reached its title through the project's open TMSS firmware
(360 fields, version A1), as well as direct boot version A0 and PAL E0.
Retained final captures show the counter advancing without leaving the final
screen. No Rust files changed in that PR; fmt/clippy did not apply.

Update: **validated against the reference 483 branch**, commit
`8096626e29c938d1151aee55bd8a104a40c64383`, in a temporary merge aborted after
building the emulator. The diagnostic PR did not incorporate that branch.
The full hardware ROM ran with Start to visit every state, including all ten
illegal sizes. The script also captures the low/high index bytes and the
origin change at R10=20 before reaching the final breakpoint and capturing
the retained screen. We fixed zero-extension of the age before DIVU; the
previous division's remainder must not become part of the next page/origin's
dividend. The `end.png` / `end-pal.png` captures now come from the delivered
ROM, with all four tests in the summary and no validation text.
`plane.png` / `plane-high.png` / `plane-origin.png` show the R10=20 views.
The hardware build was checked with `strings`: no `VALIDATION` or `PENDING`,
and all four summary lines present literally. The full script passed in NTSC
(779 fields) and PAL (729 fields), each with one stop at the final breakpoint,
17 captures, zero window/audio-device attempts and no warnings. These are
program checks against that branch, with Start accelerating the sequence;
they are neither silicon measurements nor a complete four-minute automatic run.
These historical results precede the English translation and its new ROM hash.
