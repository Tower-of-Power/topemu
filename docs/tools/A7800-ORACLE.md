<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari 7800 oracle qualification (I-A78-ORACLE0)

A7800 v5.2 is qualified on the gate host for collecting presented frames and
mixed PCM in both regions. The empty PAL slot reaches the built-in Asteroids
title. Cartridge hand-off, fallback latch, DMA event order, POKEY behavior and
light sensing each need the narrower witnesses below. These are Stage 1
observations under the [clean-room policy](../process/CLEAN-ROOM.md). The author
of this report is excluded from implementing MARIA2, BOOT, POKEY1 and IO1.

## Executables and media

| Role | Executable identity | Source |
|---|---|---|
| Reference | Official Linux x86-64 [A7800 v5.2 release](https://github.com/7800-devtools/a7800/releases/tag/v5.2), `a7800-linux-v5.2.tgz` SHA-256 `32fbdb0b033b73e4f203a0a26d60b420fa3bfc5b8f6fa70552b623f017f5047d`, extracted `a7800` SHA-256 `2efc3a6f6eb5ae222226fb57788c7829abb34fa7ea405057bcc7ba06fba74d9e` | [`4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2`](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2) |
| Comparison | Arch `mame 0.289-1`, reports `0.289 (mame0289-dirty)`, `/usr/lib/mame/mame` SHA-256 `fcb54790e1837ed653020dc25a4e51d9ba7288d789cf556299d5d4d2cf2f3bc1` | [`mame0289` upstream tag](https://github.com/mamedev/mame/tree/mame0289). Separate [`492ba87b59b1c76884736f05c209c36cf4d59270`](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270) source-only pin for driver inspection. |

The MAME-for-ai checkout at `38d342ae00aeed50494d00697b8ca14d56c7bdc1` wraps an
external MAME and supplies no independent Atari 7800 executable. The host
search found no installed ProSystem libretro core. Agreement between A7800
and MAME is one lineage. A7800-only claims, or claims supported only by
that lineage, carry `single-source (A7800)` when the contract follows A7800.
A ProSystem source cross-check can corroborate an individual behavior only
after comparing that behavior at its own pin. [A7800 lineage](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2#readme)

| Machine and BIOS | SHA-1 | File under the stated ROM root |
|---|---|---|
| `a7800`, stock NTSC 4 KiB | `d9d134bb6b36907c615a594cc7688f7bfcef5b43` | `a7800/7800.u7` |
| `a7800p`, stock PAL 16 KiB | `5a140136a16d1d83e4ff32a19409ca376a8df874` | `a7800p/7800pal.rom` for A7800, `a7800p/c300558-001b.u7` for MAME |

Resolve the BIOS by hash from the owner's corpus before launching. A7800
marks the files optional, so a successful launch alone cannot validate BIOS
presence. [A7800 `src/mame/drivers/a7800.cpp:1363–1398`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/drivers/a7800.cpp#L1363-L1398), [MAME `src/mame/atari/a7800.cpp:1465–1477`](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/a7800.cpp#L1465-L1477)

## Headless capture

Use a fresh scratch directory outside the checkout. The release executable
links Qt 5 even without the debugger. On this host the libraries came from
the Arch `qt5-base` package extracted into scratch. A7800 still probes OpenGL
with `-video none`, so SDL's `dummy` video driver fails. SDL `offscreen`
works with both display variables unset. For MAME use `dummy` video and invoke
the executable directly to avoid the distribution wrapper's home config.

```bash
# From an empty scratch directory, after staging the BIOS paths under roms/.
# A7800:
exe="$PWD/a7800-linux/a7800" driver=offscreen machine=a7800
export LD_LIBRARY_PATH="$PWD/qt/usr/lib" # If using Qt 5 extracted into scratch.
# For MAME instead: exe=/usr/lib/mame/mame driver=dummy machine=a7800
# Set machine=a7800p for PAL.
mkdir -p cfg nvram snap
env -u DISPLAY -u WAYLAND_DISPLAY SDL_VIDEODRIVER="$driver" SDL_AUDIODRIVER=dummy \
  "$exe" "$machine" -noreadconfig -noplugins -rompath "$PWD/roms" \
  -cfg_directory "$PWD/cfg" -nvram_directory "$PWD/nvram" \
  -snapshot_directory "$PWD/snap" -video none -videodriver "$driver" \
  -sound sdl -samplerate 48000 -nothrottle -skip_gameinfo -seconds_to_run 2 \
  -aviwrite capture.avi -wavwrite "$PWD/capture.wav"
ffprobe -v error -show_streams snap/capture.avi
ffprobe -v error -show_streams capture.wav
```

Record binary identity, machine, firmware and cartridge hashes, slot and
controller assignments, initial inputs, capture interval, and pixel crop
and palette for any digest. Use stock machine variants. Keep overall frame
indices and the original WAV channels. The PAL AVI files have different capture
cadences. A7800 records at 60 fps and MAME records at about 49.92 fps.
Use emulated timing for scanline or frame cadence. The developer variants'
DMA bars are a per-line visual summary. [MAME command-line options](https://docs.mamedev.org/commandline/commandline-all.html),
[A7800 `src/mame/video/maria.cpp:295–326`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/video/maria.cpp#L295-L326)

| Empty-slot run, two emulated seconds | Decoded video | WAV PCM |
|---|---|---|
| A7800 NTSC | 121 frames, 320 × 240, 35 distinct frame digests. The sampled frames showed horizontal bands. | 96,000 stereo sample frames, signed 16-bit, 48 kHz, all zero |
| A7800 PAL | 121 frames, 320 × 292, 55 distinct frame digests. Built-in Asteroids title visible. | 96,000 stereo sample frames, signed 16-bit, 48 kHz, all zero |
| MAME PAL | 101 frames, 320 × 260, 52 distinct frame digests. | 96,001 mono samples, signed 16-bit, 48 kHz, all zero |
| MAME NTSC | The installed build requires a cartridge. | No samples |

These are single-source emulator observations. The scratch captures lived
under `~/code/.cache/topemu-scratch/m-a78/606/` during preflight. The installed
host had no local cartridge for the run, and the configured corpus remote
was unreachable. No cartridge results or golden values came from this run.

## Gate witnesses and acceptance limits

Project fixture names below describe work owned by the linked gates.

| Gate and observable | Witness and acceptance limit |
|---|---|
| [MARIA2 #650](https://github.com/Tower-of-Power/topemu/issues/650), frame output | Use A7800 AVI for project ROMs that isolate the incoming-zone DLI, direct and indirect holey DMA above `$8000`, object cutoff, and mid-line palette, background and CTRL writes. Compare the affected rows in a specified crop and palette. A matching frame qualifies presented pixels for those cases. |
| MARIA2, bus events and interrupted execution | The Atari Software Guide's MARIA and DMA Timing sections plus A7800's MARIA source describe the DMA sequence. Use purpose-built ROMs that mark the DLI handler entry, count CPU progress through DMA/WSYNC and distinguish both holey-DMA modes. Their markers constrain observable ordering and elapsed time. The A7800 source batches DMA and charges a rounded CPU stall, so its AVI and DMA bars give no per-access trace. TopEmu's slow-path versus batched-path test must compare bus events, joined pixels, PCM, effects and final state after stops during DMA and pixel emission. That establishes internal equivalence. Hardware-level edge timing still needs a hardware bus capture. |
| [BOOT #659](https://github.com/Tower-of-Power/topemu/issues/659), NTSC logo and hand-off | Capture the logo in AVI and require a unique entry marker from a valid stock-BIOS test cartridge. The empty-slot NTSC video only qualifies capture. Use the same hash-verified stock BIOS and the same cartridge across runs. A logo alone cannot establish hand-off. |
| BOOT, NTSC fallback, PAL classification and missing BIOS | Use the project negative cartridge and capture TopEmu's INPTCTRL write, latch and backing-map selection. A7800's driver source supplies the modeled control latch and BIOS/cart selection. Acceptance ends at the observed 2600-mode latch and makes no assertion about playable 2600 mode. PAL empty-slot video witnesses the built-in game for the pinned BIOS. The PAL cartridge-classification fixture must separately log its path and mark cartridge entry. A project content-loading test must verify the typed missing-BIOS result, since A7800 permits omitted BIOS files. |
| [POKEY1 #679](https://github.com/Tower-of-Power/topemu/issues/679), decode, IRQ and clock | The cartridge source witnesses the modeled `$0450`, `$0800`, `$4000` and dual-device layouts. Use the POKEY1 board fixtures and the cartridge and POKEY specs for `$0440`, each address and dual selection, connector IRQ, and phi2 during slow cycles and HALT. Assert address selection, interrupt edges and clock/stem events directly. A7800's fixed-clock cartridge configs give no board phi2 or IRQ trace. |
| POKEY1, PCM | Capture a deterministic tone sequence in each region and compare audible tone changes and relative cadence. Use the project NTSC and PAL 48 kHz fixtures for exact integer-mixer phase, filter output and save/restore continuity. Reference WAV contains a frontend mix. Silent empty-slot WAV confirms the PCM capture path only. Ballblazer and Commando gameplay with sound remain cartridge milestones. |
| [IO1 #685](https://github.com/Tower-of-Power/topemu/issues/685), switches and controllers | Use the Atari Hardware Interfacing Guide and A7800 input source for port mapping. A project register-read ROM should exercise both ProLine ports through DDR, active-low enables, `INPT0–3` and one-button `INPT4/5`, plus VCS joystick, paddle timing and SWCHB. Assert the console Pause line separately from frontend pause and reset. The fallback covers only the programmed input schedule and measured register reads. |
| IO1, XG-1 and replay | A7800's gun input is based on beam proximity to aim coordinates and does not consult pixel luminance. Use a project ROM that polls `INPT4/5` at known dots with bright and dark targets at the same coordinate, blanking and offscreen aim. Drive a timestamped aim/trigger schedule through a mid-field restore and compare readback and replay. This checks the specified optical model and determinism. Physical luminance threshold, pulse window and sensor timing require a named console, XG-1 and display capture before they can be called hardware measurements. |

### Fallback source readings

- **MARIA** — [Atari 7800 Software Guide, MARIA and DMA Timing](https://atarihq.com/danb/files/7800%20Software%20Guide.pdf) (`official` for documented behavior), [A7800 `src/mame/video/maria.cpp:184–326`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/video/maria.cpp#L184-L326), [zone rollover `:400–444`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/video/maria.cpp#L400-L444), and [mid-line scheduling in `src/mame/drivers/a7800.cpp:461–486`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/drivers/a7800.cpp#L461-L486) (`single-source (A7800)` for the detailed model).
- **BOOT** — A7800 [control latch `src/mame/drivers/a7800.cpp:427–440`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/drivers/a7800.cpp#L427-L440) and [mapping `:490–497`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/drivers/a7800.cpp#L490-L497) (`single-source (A7800)`).
- **POKEY** — A7800 [cartridge code `src/devices/bus/a7800/rom.cpp:267–299`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800/rom.cpp#L267-L299), [additional windows and dual routing `:544–621`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800/rom.cpp#L544-L621) (`single-source (A7800)` for the modeled boards).
- **I/O** — [Atari 7800 Hardware Interfacing Guide for Programmers, joystick ports](https://7800.8bitdev.org/index.php/Atari_7800_Hardware_Interfacing_Guide_For_Programmers) (`official` for documented wiring), A7800 [`src/mame/drivers/a7800.cpp:255–397`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/drivers/a7800.cpp#L255-L397) and [Pause `:530–540`](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/mame/drivers/a7800.cpp#L530-L540) (`single-source (A7800)` for the input model).
