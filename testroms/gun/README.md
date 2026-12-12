<!-- SPDX-License-Identifier: MPL-2.0 -->
# Light gun test

A 32 KiB homebrew ROM we authored in 68000 assembly. The code, 5×7 font,
16×16 enlargement and sprites are ours. It contains no commercial code or data.
The binary stays outside the repository, like the other test ROMs.

```sh
testroms/gun/build.sh "$HOME/.cache/top-gun-rom"
```

Requires Python 3 and GNU Binutils **2.44**, installed by
`tools/build-x32-binutils.sh`. The default prefix is
`$HOME/.local/opt/top-x32-binutils-2.44`; `TOP_X32_SDK` selects another location.
The script removes its intermediates, prints the ROM's SHA-256 (after fixing
its header checksum), and checks `SHA256SUMS`. The declared region is JUE;
it uses H40, 320×224 progressive, synchronized to VBlank in both NTSC and PAL.
The output is `light-gun-test.md`.

## Usage

- Connect/configure the gun on **port 2**, and a regular controller on port 1.
- **Controller 1 Start**: Menacer → blue Justifier → pink Justifier → raw.
  The Justifier signature can select blue at boot (`AUTO`); otherwise it
  starts in Menacer mode (`MAN`, initial selection, without claiming detection).
  Start lets you correct the selection, including when a button was held at boot.
- **Controller 1 A**: toggles M3 between latch (`1`, default) and live counter (`0`).
- Fire inside the image: **SHOTS** increases and **SHOT AT X,Y** appears.
  Fire outside: **RELOADS** increases and **OFF SCREEN** appears.
  The gun's Start button shows **START**. A held trigger counts once; release
  it before firing again. If Start and trigger rise together, both are
  processed and the event line ends by showing the shot/reload.
- All numbers are **hexadecimal**. The large counters and frame/event numbers
  are 32-bit. `EVENT` is the frame of the last button event.

`TH1` and `TH0` are raw readings with TH driven high and low during the
identification phase; `/HL` is disabled during both phases. `DATA` and the pin
line show the button-phase reading (a passive reading in raw mode).
These are per-frame software samples, not a continuous electrical TH capture.
`TRG A B C START` shows normalized states; `-` means not applicable.
On Menacer, A is the trigger itself. Raw mode does not invent button states
or shots from an unknown device's pins.

`PULSE` records whether the external level-2 interrupt occurred in the previous
raster. There is no latch status bit for the ROM to query: the pulse is
**IRQ evidence**, rather than an inference from HV differing from the previous
frame. `HV1` and `HV2` are consecutive readings in the most recent IRQ. `H`/`V`
split `HV1`. Without a new pulse these values remain visible, but do not
validate a new shot. `NOW` is a later HV-port read during the screen update;
with M3 enabled, it also follows the latch rule.

The red crosshair is a sprite at the last shot with a pulse; the dots retain
the last eight shots. X is estimated as `2*H-$1A`, and Y as V, without latency
compensation. H has two-pixel resolution. In live mode the coordinates include
IRQ latency. The position is diagnostic, **without physical calibration**.

## Implementation basis and limits

Implemented from the local specifications, without opening other emulators'
source or commercial ROM/firmware:

| Behavior | Basis / inherited confidence |
|---|---|
| Menacer B/A/C/Start active high; TR/TL commands | [io.md, Light guns](../../docs/specs/md/io.md#light-guns), GUN pp. 3–5: `single-source`; PAT: `official` for the described design, retail behavior unresolved |
| Justifier trigger/Start active low, blue/pink selection and TL high→low arming | [io.md, Light guns](../../docs/specs/md/io.md#light-guns), GUN pp. 8–10 and GG: `single-source` |
| Falling-edge TH/HL and external IRQ | [io.md, VDP coordination](../../docs/specs/md/io.md#light-guns), MD p. 17: `official` |
| M3, capture on enabling and recapture on HL | [vdp.md, register $00](../../docs/specs/md/vdp.md#00--mode-set-1): Exodus tests, `hw-measured` for the VDP rule |
| H40, H/2 and image origin $1A | [vdp.md](../../docs/specs/md/vdp.md), Horizontal counter / Pixel coordinates: `hw-measured` in the documented model |
| Optical timing, pulse width, tolerances and Menacer reset interpretation | [U-0014](../../docs/unknowns/U-0014-md-light-gun-latch-timing.md): `unknown` |

Menacer receives a long command with TL high/TR low (32 NOPs), a button read
after TR rises, and a short command with TL low/TR low (4 NOPs), followed by
TR high for acquisition. These durations are choices of this diagnostic,
not measurements or guaranteed hardware tolerances. The ROM does not try to
reproduce a commercial game's sequence that remains unexplained in the
investigation report.
An absent pulse stays visible; there is no forced latch or per-game adjustment.

## Headless test

```sh
TOP_GUN_CAPTURE_DIR="$HOME/.cache/top-gun-rom" \
  cargo test -p top-core --test gun_testrom -- --nocapture
```

The normal test assembles our ROM in a temporary directory and removes it on
completion, including on failure. The assembler dependency matches `top-core`'s
own build (open TMSS firmware). No private corpus is required. It checks Menacer
and Justifier in NTSC/PAL: aiming without firing, held trigger, off-screen
reload without reusing stale HV, a one-frame tap, Start, M3 on/off, pink/raw
selection and wrapping the eight-shot trail. It queries RAM through `debug_byte`,
including the mirror of tiles sent to the VDP. This checks the on-screen HV
values and large counters as well as RAM counters.

With `TOP_GUN_CAPTURE_DIR`, it captures the active pixels produced by the VDP
after a shot at `(128,112)` and writes `shot.png` (320×224 RGB, simple linear
3-bit scaling, no shader). The intermediate PPM is removed. `screenshot.py`
uses only Python's standard library. This validates this emulator's software
path, not physical input hardware or photodiode/CRT timing. It produced no new
physical timing conclusions. Remove the output directory when finished.

## Probe RAM (GUN1 ABI)

Addresses are based at `$FF0000`, with big-endian multibyte values. `GUN1` is
published after initialization. The software frame increments at the start of
VBlank; read after the screen update to obtain a completed report.

| Offset | Size | Field |
|---|---|---|
| `$00` | 4 | ASCII magic `GUN1` |
| `$04` | 4 | Software frames |
| `$08`, `$0C` | 4 each | SHOTS, RELOADS |
| `$10` | 4 | Frame of the last event |
| `$14`, `$16` | 2 each | Last IRQ HV1, HV2 |
| `$18`, `$1A` | 2 each | Estimated X (signed), Y |
| `$1C` | 1 | Mode: 0 Menacer, 1 blue, 2 pink, 3 raw |
| `$1D`, `$1E` | 1 each | M3, pulse in the last raster |
| `$1F`, `$20`, `$21` | 1 each | Native buttons, previous buttons, previous pad A/Start |
| `$22`, `$23`, `$24` | 1 each | Raw TH1, TH0, DATA |
| `$25` | 1 | Event: 0 none, 1 shot, 2 reload, 3 Start |
| `$26`, `$27` | 1 each | Dot count (0–8), next circular position (0–7) |
| `$28`, `$2A`, `$2C` | 1, 2, 2 | Unconsumed IRQ flag and HV1/HV2 |
| `$2E` | 1 | 0 automatic Justifier signature, 1 manual/default selection |
| `$40` | 8 × 4 | Eight trail X/Y pairs, u16/u16 |
| `$60`, `$62` | 2 each | X/Y of the last shot with a pulse |
| `$64`, `$66` | 2 each | X/Y of the last shot event |
| `$68` | 2 | Last NOW reading from the HV port |
| `$6C` | 4 | Frame of the event whose line was drawn (internal use) |
| `$1000` | 4096 | Text tile mirror, 64 columns × 32 rows, u16 |

The mirror records the same tiles written to the DATA port; sprites reside in
the VDP SAT at `$F000`. The values are test observations, not an interface for
changing ROM behavior.
