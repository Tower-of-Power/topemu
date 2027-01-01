<!-- SPDX-License-Identifier: MPL-2.0 -->
# Plan: Irem M52 family

Issue [#5294](https://github.com/Tower-of-Power/topemu/issues/5294). Facts and sources are in the
[research note](README.md). Unknowns use U-6580..U-6599.

## Crates

| Crate | Content |
|---|---|
| `top-msm5205` (new, shared chip) | Step table, nibble decode with the accumulator rule as a parameter, clock divider, VCK and capture |
| `top-m6801` (extended) | The MC6803: no internal ROM, 128 bytes of RAM at 0080, port 4 always address. The existing parts keep their behaviour and saved layout |
| `top-arcade-irem-m52` (new, family) | Sound board, common main board and one video module for each of the four boards |
| `top-machine-arcade` | One driver file per board with its sets, DIP banks and controls |

The PC Engine keeps its own ADPCM playback state and its saved layout. It calls the shared nibble
decode with the wrapping rule.

## Execution model

One T-state of the Z80 is two pixels, and nothing on the main board changes the picture between two
CPU writes. So the board never steps by pixel:

- The Z80 runs to the next event: a line boundary, VBlank entry or exit, or the end of the slice.
- A line is composed once, when the beam reaches its end, from the registers and memory of that
  moment. Writes inside a line take effect on that line. That is the granularity the raster splits of
  these games need.
- The sound board has its own crystal. It is brought forward when the main CPU writes a command and
  at each line boundary. The MSM5205 and the AY chips advance between CPU accesses, not by clock.
- Time is counted in integers: 18 432 000 and 3 579 545 Hz against one shared master, with the
  remainder in the saved state.

Target: full speed on an Intel N100 in the Balanced preset. The two CPUs together run about four
million cycles per second.

## Steps

1. This note, the plan and the unknowns.
2. `top-msm5205`, the MC6803 and the sound board, tested with synthetic programs only.
3. Main board and Moon Patrol (`mpatrol`, `mpatrolw`, `mranger`), playable from the desktop.
4. 10-Yard Fight and its clones.
5. Traverse USA and Shot Rider and their clones.
6. Tropical Angel (`troangel`, `newtangl`).
7. Alpha One (`alpha1v`).

Steps 4 to 7 only depend on step 3. Each step that adds a game is complete when the game starts from
the desktop, a script plays it past its first stage, and picture, sound, controls, DIP switches,
savestates and input recordings work.

## Checks

- Unit tests with synthetic ROMs for each rule in the note: scroll splits, sprite order and
  transparency, palette networks, command handshake, VCK to NMI, ADPCM vectors.
- A synthetic diagnostic set that goes through the normal loader, as Frogger has.
- Saved state taken in the middle of a frame and resumed, with equal frames and samples after it.
- Runs with the real sets happen outside the repository, with executables built by CI. Pull requests
  report hashes and measurements, never images taken from the media.
