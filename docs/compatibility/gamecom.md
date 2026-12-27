<!-- SPDX-License-Identifier: MPL-2.0 -->
# Tiger Game.com compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop opens Game.com cartridges. No retail game has been run: the
console's two ROM images were not available to this project, so the launch is
proven with programs written for it and with the refusal below.

## What starts

- **Library and File → Open.** Cartridges appear under the **Game.com**
  (`GCOM`) sidebar row. The `.tgc` extension identifies the family. For a
  `.bin` file, the scanner looks for the header at the start of a small or
  1.75 MiB image, and at offset `0x40000` in 512 KiB, 1 MiB and 2 MiB images.
  For an unmarked `.bin` file, choose **Game.com** as its system.
  The SHA-256 covers the entire cartridge image, including bytes outside the
  header. Renaming a file or extracting it from an archive keeps its identity.
- **Console.** **Game.com** or **Game.com Pocket Pro**, read when the game
  starts.
- **Controls.** The D-pad, `A` to `D`, `Menu`, `Pause`, `Sound` and `Power`.
- **Stylus.** The left mouse button touches the screen where the pointer is.
  Hold it to draw. Leaving the picture lifts the stylus, and coming back with
  the button held touches again.

## ROM images

Both are required and there is no replacement. Choose them in
**Settings → BIOS**, or put them in the BIOS folder under any name. A launch
without them is refused and names each missing image.

| Slot | Bytes | SHA-1 |
| --- | --- | --- |
| `gamecom-internal` | 4,096 | `03368237e8fed4a8724f3b4a1596cf4b17c96d33` |
| `gamecom-system` | 262,144 | `97f782e72d738f4d7b861363266bf46b438d9b50` |

## Known limits

- The stylus was not tried with a real touch screen or a pen, only with a
  mouse.
- Each model keeps its own 8 KiB of console memory across cartridge changes.
  How much the cell retains on hardware is unverified
  ([U-4451](../unknowns/U-4451-gamecom-battery-ram.md)).
- There is no debugger, cheat engine or link cable for this console.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the console, the build and the cartridge by SHA-1. Never attach a
cartridge or console ROM.
