<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Saturn compatibility

The desktop can start the Saturn with an empty drive or a single-session
CD. Headless tests boot a synthetic disc into its own program through
the stock BIOS. No retail game has been tested.

## Start the console

1. In **Settings → Saturn**, choose **Console region**. The default is
   North America. Japan uses a different boot ROM. Europe uses the same
   ROM as North America and selects PAL video.
2. In **Settings → BIOS**, select the 512 KiB boot ROM for that region
   or put it in the BIOS folder. Selection checks the entire file by SHA-1.
   A manual choice takes precedence. Folder discovery prefers the newest
   verified revision in the group.
3. Open a Saturn CD image or choose it in the library. A per-game region
   overrides the console region. To use the player with an empty drive,
   choose **Game → Start console without a game → Sega Saturn (no disc)**.
   A cold start can take minutes at interpreter speed.

The controls page lists two digital pads and the console reset button.
The console keeps 32 KiB of internal backup RAM per region. Its files in
**Saves** have the stem `saturn-backup-us`, `saturn-backup-jp` or
`saturn-backup-eu-pal`. The `.sav` file holds RAM. The `.rtc` file holds the
clock and SMPC settings. Fixed clock mode starts on 2000-01-01 and leaves
the clock file alone. It still saves backup RAM.

## Observations

| Console | BIOS | SHA-1 | No-disc result |
| --- | --- | --- | --- |
| North America | 1.01a | `faa8ea183a6d7bbe5d4e03bb1332519800d3fbc3` | Logo, stereo output and CD player with rotating stars |
| Japan | 1.01 | `df94c5b4d47eb3cc404d88b33a8fda237eaf4720` | Logo, stereo output and CD player with rotating stars |

These are headless observations. On the North American console, pressing
Right moved the selection from Play / Pause to Skip Forwards. Restoring
the same save and repeating the input reproduced the same picture.
Europe and older revisions have no equivalent validation.

## Synthetic disc boot

Both BIOS revisions above booted a single-session Mode 1 disc through
`Saturn::power_on_with_disc`. The [test](../../crates/top-machine-saturn/src/machine_tests.rs)
builds the system area in memory from the supplied firmware's boot and area
objects and an original SH-2 program. One disc carries the program inside
the system area. On the other, the initial program jumps to high work RAM
at `0604_0000h`. Only the separate first-read file contains the code at
that address. The drive reads this second disc through a frame provider.
Both tests check the program's marker in RAM and 35,840 pixels each of
yellow and blue in a native VDP2 field.

The tests accept the firmware paths in `TOP_SATURN_US_101A` and
`TOP_SATURN_JP_101`. They skip each missing input. The disc model supports
contiguous files in the ISO root. Subdirectories, interleaved file reads,
tray changes and CD audio playback remain open. The image model uses the
system identifier for the [disc type](../unknowns/U-4863-saturn-cd-block-authentication-result.md).
It cannot observe a physical security ring.

## Empty-drive display

The North American boot had a long black interval before the logo and
showed a blank track display where the Japanese player showed zeroes.
[U-4872](../unknowns/U-4872-saturn-empty-drive-display.md) records the
comparison still needed with hardware. Some VDP2 modes, including line
colour and extended colour calculation, can still leave a field incomplete.
