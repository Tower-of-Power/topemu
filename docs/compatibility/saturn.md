<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Saturn compatibility

The Sega Saturn can start its own CD player with an empty drive. Disc images
are recognized but cannot start yet. No retail game has been tested.

## Start the console

1. In **Settings → Saturn**, choose **Console region**. The default is
   North America. Japan uses a different boot ROM. Europe uses the same
   ROM as North America and selects PAL video.
2. In **Settings → BIOS**, select the 512 KiB boot ROM for that region
   or put it in the BIOS folder. Selection checks the entire file by SHA-1.
   A manual choice takes precedence. Folder discovery prefers the newest
   verified revision in the group.
3. Choose **Game → Start console without a game → Sega Saturn (no disc)**.
   The BIOS runs on the emulated processors. A cold start can take minutes
   at interpreter speed. Use the directional pad to move between controls.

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

The North American boot had a long black interval before the logo and
showed a blank track display where the Japanese player showed zeroes.
[U-4872](../unknowns/U-4872-saturn-empty-drive-display.md) records the
comparison still needed with hardware. Some VDP2 modes, including line
colour and extended colour calculation, can still leave a field incomplete.
